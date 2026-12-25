//! CPU-only scene runtime.
//!
//! A scene owns entities, transforms, bone/origin attachments, animation state,
//! environment settings, diagnostics, and its clock. It never owns a `wgpu`
//! resource and can be constructed or advanced without a renderer.

mod actor;
pub use actor::ActorCapsule;
mod effects;
pub(crate) mod motion;

mod action;
mod action_surfaces;

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;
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
use super::world_environment::{WeatherLighting, WorldEnvironment};
use super::error::SceneError;
use super::protocol::{EntityMotionSpec, MotionClockMode, SceneEnvironment};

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
    pub optics: crate::render::InstanceOptics,
    pub motion: EntityMotionSpec,
    pub name: Option<String>,
    pub model: AssetId,
    pub parent: Option<InstanceId>,
    pub summon_id: Option<u8>,
    /// Half-open interval in seconds on the owning action timeline.
    pub window: Option<[f64; 2]>,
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
            optics: Default::default(),
            motion: EntityMotionSpec::default(),
            name: None,
            model: AssetId::from_key("invalid-default-model"),
            parent: None,
            summon_id: None,
            window: None,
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
    pub optics: crate::render::InstanceOptics,
    pub id: InstanceId,
    pub name: Option<String>,
    pub model: AssetId,
    pub parent: Option<InstanceId>,
    pub summon_id: Option<u8>,
    /// Half-open interval in seconds on the owning action timeline.
    pub window: Option<[f64; 2]>,
    pub anchor_bone: Option<String>,
    pub rigid_anchor: bool,
    pub local_transform: Mat4,
    pub world_transform: Mat4,
    /// Inherited C117/C177 translation, excluded from automatic camera fitting.
    pub(crate) action_offset: glam::Vec3,
    pub terrain_plate_edges: crate::assets::model::TerrainPlateEdges,
    pub(crate) center_on_target_ring: bool,
    pub(crate) assembly_piece: bool,
    pub(crate) action_pose_mode: super::ActionPoseMode,
    /// Effective visibility after applying ancestor and action-window state.
    pub visible: bool,
    pub clock: f64,
    motion: EntityMotionSpec,
    motion_input: f64,
    clip_origin: f64,
    duration: Option<f64>,
    enabled: bool,
    action_placement: Option<Mat4>,
    pub prepared_options: PreparedModelOptions,
    hidden_attributes: BTreeSet<String>,
    pub skeleton: Option<AssetId>,
    pub animation: Option<AnimationState>,
    pub pose: Option<SkeletonPose>,
    pub pose_revision: u64,
    bind_points: Arc<[crate::assets::VfxBindPoint]>,
    damage_bounds: Option<Arc<super::damage_circle::DamageCircleRig>>,
    collision: Option<crate::assets::furniture::collision::CollisionMesh>,
    actor: Option<actor::ActorRig>,
    visor: Option<super::visor::Visor>,
    pub equipment_material_ranges: Vec<crate::assets::EquipmentMaterialRange>,
    /// Bounded history of in-place material-buffer updates (`old_asset -> new_asset`)
    /// so [`Renderer`](crate::render::Renderer) can update uniform/ColorTable buffers
    /// via `queue.write_buffer` without rebuilding GPU meshes or bind groups.
    pub(crate) in_place_stain_chain: VecDeque<(AssetId, AssetId, Vec<std::ops::Range<usize>>)>,
}

enum SceneWeather {
    Fixed(WeatherLighting),
    Clocked { environment: Arc<WorldEnvironment>, et_at_zero: f64 },
}

/// CPU scene state. The renderer borrows this value and resolves asset IDs into
/// cached GPU resources; scene construction never depends on a renderer.
pub struct Scene {
    motion_origin: f64,
    actor_samplers: HashMap<InstanceId, motion::PoseSampler>,
    pending_loops: HashMap<InstanceId, motion::PendingLoop>,
    transitioned_entities: Vec<InstanceId>,
    residents: HashMap<InstanceId, effects::Resident>,
    particles: super::particles::ParticleEnvironment,
    camera_view: crate::assets::VfxCameraViewSnapshot,
    id: SceneId,
    clock: SceneClock,
    paused: bool,
    environment: SceneEnvironment,
    pub(crate) probes: super::world_environment::reflection::ProbeState,
    territory: Option<u32>,
    weather: Option<SceneWeather>,
    entities: Vec<Entity>,
    indices: HashMap<InstanceId, usize>,
    names: HashMap<String, InstanceId>,
    diagnostics: Vec<DiagnosticEvent>,
    actions: HashMap<InstanceId, action::SceneAction>,
    ground: Arc<super::timeline::ground::SceneGround>,
    /// Explicit discontinuities, independent of ordinary per-frame scene revisions.
    history_epoch: u64,
    surface_revision: u64,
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
            motion_origin: 0.,
            actor_samplers: HashMap::new(),
            pending_loops: HashMap::new(),
            transitioned_entities: Vec::new(),
            residents: HashMap::new(),
            particles: Default::default(),
            camera_view: crate::assets::VfxCameraViewSnapshot::from_view_matrices(
                Mat4::IDENTITY.to_cols_array(), Mat4::IDENTITY.to_cols_array(), 1,
            ),
            clock: SceneClock::default(),
            paused: false,
            environment: SceneEnvironment::default(),
            probes: Default::default(),
            territory: None,
            weather: None,
            entities: Vec::new(),
            indices: HashMap::new(),
            names: HashMap::new(),
            diagnostics: Vec::new(),
            actions: HashMap::new(),
            ground: Arc::default(),
            history_epoch: 0,
            surface_revision: 0,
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

    pub(crate) fn history_clock(&self) -> (u64, u64) {
        (self.history_epoch, self.clock.host_tick)
    }

    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// Rewind all scene Documents and local clip clocks in entity order. Pose
    /// overrides and attachment state survive replay.
    pub fn reset(&mut self) {
        self.particles.reset();
        self.history_epoch += 1;
        self.clock.reset();
        self.motion_origin = 0.;
        self.reset_residents();
        for entity in &mut self.entities {
            entity.clip_origin = 0.;
            if let Some(rig) = &mut entity.actor { rig.rewind(); }
            if let Some(action) = self.actions.get_mut(&entity.id) {
                action.player.environment = self.particles.borrowed();
                action.player.reset();
                action.origin = 0;
            }
        }
        self.revision += 1;
    }

    pub fn replay_with_random_seed(&mut self, words: [u32; 4]) {
        self.particles = super::particles::ParticleEnvironment::seeded(words);
        self.reset();
    }

    pub fn random_state(&self) -> [u32; 4] {
        self.particles.streams.rng.snapshot().words()
    }

    pub fn play(&mut self) {
        if self.paused { self.history_epoch += 1; }
        self.paused = false;
    }

    pub fn pause(&mut self) {
        if !self.paused { self.history_epoch += 1; }
        self.paused = true;
    }

    pub fn environment(&self) -> &SceneEnvironment {
        &self.environment
    }

    /// Resolve the active reflection maps. Reuse the current pair for calibration-only edits.
    pub async fn set_environment_async(&mut self, environment: SceneEnvironment, source: &impl crate::assets::AsyncResource) {
        // A native host may play LVB/ENVB weather without loading territory collision.
        let weather_lvb = match &self.weather {
            Some(SceneWeather::Clocked { environment, .. }) if self.territory.is_none() => environment.lvb.as_deref(),
            _ => None,
        };
        self.probes.resolve(&environment.probe, self.territory, weather_lvb, source).await;
        self.environment = environment;
        self.revision += 1;
    }

    /// Change lighting and calibration without I/O. Use set_environment_async to load new maps.
    pub fn set_environment(&mut self, environment: SceneEnvironment) {
        if !environment.probe.same_route(&self.environment.probe) {
            self.probes = Default::default();
        }
        self.environment = environment;
        self.revision += 1;
    }

    /// Apply a sampled weather state. Pass None to restore studio lighting.
    pub fn set_weather(&mut self, weather: Option<WeatherLighting>) {
        self.weather = weather.map(SceneWeather::Fixed);
        self.revision += 1;
    }

    /// Start a map's daily lighting cycle at the given Eorzea time (seconds).
    /// One day elapses per 4,200 seconds of scene playback. Pause and seek use the scene clock.
    pub fn play_weather(&mut self, environment: Arc<WorldEnvironment>, et_seconds: f32) -> anyhow::Result<()> {
        anyhow::ensure!(et_seconds.is_finite(), "nonfinite environment time");
        let et_at_zero = f64::from(et_seconds) - self.clock.material_seconds * (86400. / 4200.);
        self.weather = Some(SceneWeather::Clocked { environment, et_at_zero });
        self.revision += 1;
        Ok(())
    }

    pub fn weather(&self) -> Option<WeatherLighting> {
        match self.weather.as_ref()? {
            SceneWeather::Fixed(sample) => Some(*sample),
            SceneWeather::Clocked { environment, et_at_zero } => {
                let seconds = (et_at_zero + self.clock.material_seconds * (86400. / 4200.)).rem_euclid(86400.);
                Some(environment.sample(seconds as f32).expect("validated weather and finite scene clock"))
            }
        }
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
        self.surface_revision += 1;
        self.entities.get_mut(index)
    }

    /// Give a staged, anonymous instance its final unique scene name.
    #[cfg(any(target_arch = "wasm32", test))]
    pub(in crate::scene) fn name_entity(&mut self, id: InstanceId, name: String) -> Result<(), SceneError> {
        if name.is_empty() || self.names.contains_key(&name) {
            return Err(SceneError::InvalidEntityId { id: name });
        }
        let index = *self.indices.get(&id).ok_or_else(|| SceneError::UnknownEntity { id: id.0.to_string() })?;
        let entity = &mut self.entities[index];
        if entity.name.is_some() {
            return Err(SceneError::InvalidEntityId { id: name });
        }
        entity.name = Some(name.clone());
        self.names.insert(name, id);
        self.revision += 1;
        self.surface_revision += 1;
        Ok(())
    }

    pub(in crate::scene) fn validate_entity_spec(&self, spec: &EntitySpec) -> Result<(), SceneError> {
        if !motion::valid_transform(spec.transform) {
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

        if spec.motion.time.is_some_and(|t| !t.is_finite() || t < 0.)
            || (spec.parent.is_none() && spec.motion.clock == Some(MotionClockMode::Parent))
            || spec.window.is_some_and(|[start, end]| !start.is_finite() || end.is_nan() || end <= start || spec.parent.is_none())
        {
            return Err(SceneError::InvalidMotion {
                entity: spec.name.clone().unwrap_or_default(),
                reason: "invalid entity clock or action window".to_owned(),
            });
        }
        Ok(())
    }

    pub fn add_entity(&mut self, spec: EntitySpec) -> Result<InstanceId, SceneError> {
        self.validate_entity_spec(&spec)?;
        let visible = spec.window.is_none() && spec.parent.is_none_or(|id| self.entity(id).unwrap().visible);
        let id = InstanceId(self.next_instance);
        self.next_instance += 1;
        self.indices.insert(id, self.entities.len());
        if let Some(name) = &spec.name {
            self.names.insert(name.clone(), id);
        }
        self.entities.push(Entity {
            optics: spec.optics,
            id,
            name: spec.name,
            model: spec.model,
            parent: spec.parent,
            summon_id: spec.summon_id,
            window: spec.window,
            anchor_bone: spec.anchor_bone,
            rigid_anchor: spec.rigid_anchor,
            local_transform: spec.transform,
            world_transform: spec.transform,
            action_offset: glam::Vec3::ZERO,
            center_on_target_ring: false,
            terrain_plate_edges: Default::default(),
            assembly_piece: false,
            action_pose_mode: super::ActionPoseMode::RootTransform,
            visible,
            clock: spec.motion.time.unwrap_or_default(),
            motion: spec.motion,
            motion_input: 0.,
            clip_origin: 0.,
            duration: None,
            enabled: true,
            action_placement: None,
            prepared_options: spec.prepared_options,
            hidden_attributes: BTreeSet::new(),
            skeleton: spec.skeleton,
            animation: spec
                .animation
                .map(|binding| AnimationState { binding, time: 0. }),
            pose: None,
            pose_revision: 0,
            bind_points: Arc::default(),
            damage_bounds: None,
            collision: None,
            actor: None,
            visor: None,
            equipment_material_ranges: Vec::new(),
            in_place_stain_chain: VecDeque::new(),
        });
        self.surface_revision += 1;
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
        self.residents.retain(|id, _| !removed.contains(id));
        self.actor_samplers.retain(|id, _| !removed.contains(id));
        self.pending_loops.retain(|id, _| !removed.contains(id));
        self.transitioned_entities
            .retain(|id| !removed.contains(id));
        self.actions.retain(|owner, action| {
            action.remove_endpoints(&removed);
            !removed.contains(owner)
        });
        self.refresh_collision();
        self.surface_revision += 1;
        self.rebuild_indices();
        self.revision += 1;
        Ok(())
    }

    /// Change a live entity's company crest, leaving other instances of its asset independent.
    pub fn set_company_crest(
        &mut self,
        assets: &mut Assets,
        id: InstanceId,
        texture: Option<crate::assets::model::ModelTexture>,
        equipment_material_slots: &[usize],
    ) -> Result<(), SceneError> {
        let entity = self.entity_mut(id).ok_or_else(|| SceneError::UnknownEntity { id: id.0.to_string() })?;
        let mut model = assets.model(entity.model)?.clone();
        model.set_company_crest(texture, equipment_material_slots);
        entity.model = assets.insert_model(model);
        entity.in_place_stain_chain.clear();
        Ok(())
    }

    /// Update dye stains on a live entity in place without rebuilding its scene,
    /// skeleton, meshes, or textures.
    ///
    /// - When `slot` is `Some(equip_slot_category)`, updates only the materials
    ///   owned by that equipment slot on `id`.
    /// - When `slot` is `None`, updates all materials on `id` (and any owned
    ///   `assembly_piece` sub-entities), supporting standalone equipment and
    ///   weapon entities directly.
    ///
    /// Returns `Ok(true)` if at least one material was updated, or `Ok(false)`
    /// if the requested slot is not equipped or has no materials.
    pub fn set_equipment_stain(
        &mut self,
        assets: &mut Assets,
        id: InstanceId,
        slot: Option<u32>,
        stain_ids: [u8; 2],
        staining: &crate::assets::StainingTemplates,
    ) -> Result<bool, SceneError> {
        let targets: Vec<(InstanceId, Vec<std::ops::Range<usize>>)> = {
            let entity = self
                .entity(id)
                .ok_or_else(|| SceneError::UnknownEntity {
                    id: id.0.to_string(),
                })?;
            match slot {
                Some(slot_cat) => {
                    let ranges: Vec<_> = entity
                        .equipment_material_ranges
                        .iter()
                        .filter(|r| r.equip_slot_category == slot_cat && r.material_start < r.material_end)
                        .map(|r| r.material_start..r.material_end)
                        .collect();
                    if ranges.is_empty() {
                        return Ok(false);
                    }
                    vec![(id, ranges)]
                }
                None => {
                    let mut list = Vec::new();
                    let root_len = assets.model(entity.model)?.materials.len();
                    if root_len > 0 {
                        list.push((id, vec![0..root_len]));
                    }
                    for child in self
                        .entities
                        .iter()
                        .filter(|e| e.parent == Some(id) && e.assembly_piece)
                    {
                        let len = assets.model(child.model)?.materials.len();
                        if len > 0 {
                            list.push((child.id, vec![0..len]));
                        }
                    }
                    if list.is_empty() {
                        return Ok(false);
                    }
                    list
                }
            }
        };

        let mut updated_any = false;
        for (target_id, ranges) in targets {
            let old_model = self.entity(target_id).unwrap().model;
            let shared = self
                .entities
                .iter()
                .filter(|e| e.model == old_model)
                .count()
                > 1;
            let new_model = if !shared {
                assets.mutate_model_materials_in_place(old_model, |materials| {
                    for range in &ranges {
                        if range.end <= materials.len() {
                            crate::assets::restain_materials_with_templates(
                                &mut materials[range.clone()],
                                stain_ids,
                                staining,
                            );
                        }
                    }
                })?
            } else {
                let mut cloned = assets.model(old_model)?.clone();
                let precomputed = assets.model_texture_ids(old_model).map(|ids| ids.to_vec());
                for range in &ranges {
                    if range.end <= cloned.materials.len() {
                        crate::assets::restain_materials_with_templates(
                            &mut cloned.materials[range.clone()],
                            stain_ids,
                            staining,
                        );
                    }
                }
                if let Some(ids) = precomputed {
                    assets.insert_model_with_precomputed_texture_ids(cloned, ids)
                } else {
                    assets.insert_model(cloned)
                }
            };
            let entity = self.entities.get_mut(self.indices[&target_id]).unwrap();
            entity.model = new_model;
            if !shared {
                if new_model != old_model {
                    if entity.in_place_stain_chain.len() >= 64 {
                        entity.in_place_stain_chain.pop_front();
                    }
                    entity
                        .in_place_stain_chain
                        .push_back((old_model, new_model, ranges));
                }
            } else {
                entity.in_place_stain_chain.clear();
            }
            updated_any = true;
        }
        if updated_any {
            self.history_epoch += 1;
            self.revision += 1;
        }
        Ok(updated_any)
    }

    pub fn set_transform(&mut self, id: InstanceId, transform: Mat4) -> Result<(), SceneError> {
        if !motion::valid_transform(transform) {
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
        entity.enabled = visible;
        self.update_visibility();
        Ok(())
    }

    /// Show or hide all submeshes carrying `attribute` on `id`, preserving any
    /// unrelated `hidden_mesh_indices` (e.g. from IMC/EQP or other attributes).
    /// Missing attributes are a clean no-op; repeated calls are idempotent.
    pub fn set_attribute_visible(
        &mut self,
        assets: &Assets,
        id: InstanceId,
        attribute: &str,
        visible: bool,
    ) -> Result<(), SceneError> {
        let entity = self.entity(id).ok_or_else(|| SceneError::UnknownEntity {
            id: id.0.to_string(),
        })?;
        let model = assets.model(entity.model)?;
        let matching: Vec<usize> = model
            .meshes
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                m.submesh
                    .as_ref()
                    .is_some_and(|s| s.attribute_names.iter().any(|a| a == attribute))
                    .then_some(i)
            })
            .collect();
        if matching.is_empty() {
            return Ok(());
        }
        let mut next_hidden_attrs = entity.hidden_attributes.clone();
        if visible {
            next_hidden_attrs.remove(attribute);
        } else {
            next_hidden_attrs.insert(attribute.to_owned());
        }
        let mut hidden = entity
            .prepared_options
            .hidden_mesh_indices
            .clone()
            .unwrap_or_default();
        for i in matching {
            if visible {
                let covered_by_other = model.meshes[i]
                    .submesh
                    .as_ref()
                    .is_some_and(|s| {
                        s.attribute_names
                            .iter()
                            .any(|a| next_hidden_attrs.contains(a))
                    });
                if !covered_by_other {
                    hidden.retain(|&v| v != i);
                }
            } else if !hidden.contains(&i) {
                hidden.push(i);
            }
        }
        hidden.sort_unstable();
        hidden.dedup();
        let next_indices = (!hidden.is_empty()).then_some(hidden);
        if next_indices == entity.prepared_options.hidden_mesh_indices
            && next_hidden_attrs == entity.hidden_attributes
        {
            return Ok(());
        }
        let entity = self.entity_mut(id).unwrap();
        entity.hidden_attributes = next_hidden_attrs;
        entity.prepared_options.hidden_mesh_indices = next_indices;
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
        if let Some(actor) = &mut entity.actor {
            actor.physics.reset();
            actor.pose_override = None;
        }
        entity.animation = animation.map(|binding| AnimationState { binding, time: 0. });
        self.pending_loops.remove(&id);
        self.transitioned_entities.retain(|&e| e != id);
        Ok(())
    }

    /// Advance the fixed-step CPU runtime, sample animations, and evaluate world transforms
    /// (including bone attachments). No GPU object is touched here.
    pub fn advance(&mut self, assets: &Assets, delta: f64) -> Result<(), SceneError> {
        self.advance_with_effects(assets, delta, true)
    }

    /// Material and host animation keep running when the host disables VFX.
    pub fn advance_with_effects(&mut self, assets: &Assets, delta: f64, effects: bool) -> Result<(), SceneError> {
        self.advance_with_view(assets, delta, effects, |scene| scene.camera_view)
    }

    pub(crate) fn advance_with_view(
        &mut self, assets: &Assets, delta: f64, effects: bool,
        mut camera: impl FnMut(&Scene) -> crate::assets::VfxCameraViewSnapshot,
    ) -> Result<(), SceneError> {
        if !delta.is_finite() {
            return Err(SceneError::InvalidDelta);
        }
        self.evaluate_tick(assets, effects, &mut camera)?;
        if !self.paused {
            self.clock.advance_material(delta);
            self.clock.push_delta(delta);
            while self.clock.has_step() {
                self.clock.next_step(effects);
                self.evaluate_tick(assets, effects, &mut camera)?;
            }
        }
        self.revision += 1;
        Ok(())
    }

    /// Step the fixed 60 Hz simulation clock by an exact tick count even when paused.
    pub fn step_ticks(&mut self, assets: &Assets, ticks: u32) -> Result<(), SceneError> {
        self.evaluate_tick(assets, true, |scene| scene.camera_view)?;
        let step_seconds = 1.0 / 60.0;
        for _ in 0..ticks {
            self.clock.advance_material(step_seconds);
            self.clock.push_delta(step_seconds);
            self.clock.next_step(true);
            self.evaluate_tick(assets, true, |scene| scene.camera_view)?;
        }
        self.revision += 1;
        Ok(())
    }

    fn evaluate_tick(&mut self, assets: &Assets, effects: bool, mut camera: impl FnMut(&Scene) -> crate::assets::VfxCameraViewSnapshot) -> Result<(), SceneError> {
        self.evaluate_motion(assets)?;
        if !effects {
            self.refresh_collision();
            return Ok(());
        }
        self.camera_view = camera(self);
        self.advance_residents(assets)?;
        self.advance_actions(assets)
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
                    let entity = &self.entities[index];
                    let anchor_matrix = self.entities[parent_index].bone_frame(
                        assets, entity.anchor_bone.as_deref(), entity.rigid_anchor,
                    )?;
                    parent_world * anchor_matrix * self.entities[index].local_transform
                }
                None => self.entities[index].local_transform,
            };
            let entity = &self.entities[index];
            let distance = self.actions.get(&entity.id)
                .filter(|action| !action.stopping)
                .map_or(0., |action| {
                    let age = action.tick(self.clock.host_tick) as f64 / 60.;
                    action.player.visual_displacement(age)
                });
            let parent_offset = entity.parent.map_or(glam::Vec3::ZERO, |id| self.entities[self.indices[&id]].action_offset);
            let offset = world.transform_vector3(glam::Vec3::Z * distance);
            let mut world = world;
            world.w_axis += offset.extend(0.);
            let entity = &mut self.entities[index];
            entity.action_offset = parent_offset + offset;
            entity.world_transform = entity.action_placement.map_or(world, |placement| world * placement);
            if let Some(actor) = &mut entity.actor
                && actor.simulate(self.clock.host_tick, entity.world_transform)
            {
                entity.pose_revision += 1;
            }
        }
        Ok(())
    }

    fn sample_animations(&mut self, assets: &Assets) -> Result<(), SceneError> {
        for index in 0..self.entities.len() {
            self.entities[index].update_visor(assets, self.clock.host_tick, false)?;
            let id = self.entities[index].id;
            let action_time = self.action_age(id);
            let action_pose = self.actions.get_mut(&id)
                .and_then(|action| action.sampler.as_mut())
                .zip(action_time)
                .map(|(sample, t)| sample(t))
                .transpose()?;
            let entity = &mut self.entities[index];
            entity.action_placement = None;
            let action_locals = if entity.action_pose_mode == super::ActionPoseMode::SkeletonLocals {
                action_pose
            } else {
                if let Some(values) = action_pose {
                    let matrix: [f32; 16] = values.try_into().map_err(|_| SceneError::InvalidTransform)?;
                    let matrix = Mat4::from_cols_array(&matrix);
                    if !motion::valid_transform(matrix) {
                        return Err(SceneError::InvalidTransform);
                    }
                    entity.action_placement = Some(matrix);
                }
                None
            };
            let Some(skeleton_id) = entity.skeleton else { continue };
            if let Some(state) = &mut entity.animation {
                state.time = entity.clock;
            }
            let skeleton: &ModelSkeleton = assets.skeleton(skeleton_id)?;
            let base_locals = if action_locals.is_none() {
                self.actor_samplers.get_mut(&id).map(|sample| sample(entity.clock)).transpose()?
            } else { None };
            let sampled_pose = action_locals.or(base_locals).map(|locals|
                super::actor::decode_actor_locals(skeleton, &locals)
                    .map_err(|err| SceneError::Actor { reason: err.to_string() })
            ).transpose()?;
            let pose_override = sampled_pose.as_ref().or_else(||
                entity.actor.as_ref().and_then(|rig| rig.pose_override.as_ref())
            );
            let pose = if let Some(pose) = pose_override {
                pose.clone()
            } else if let Some(state) = self.entities[index].animation.as_ref() {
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
                // A seek to the clip duration samples its final keyframe.
                let time = state.time + state.binding.offset;
                let local = if state.binding.looping && !(0.0..=duration).contains(&time) {
                    time.rem_euclid(duration)
                } else {
                    time.clamp(0., duration)
                };
                sample_animation_pose(
                    animations,
                    state.binding.record,
                    (local * 1000.) as f32,
                    skeleton,
                )
            } else {
                skeleton.scaled_rest_pose()
            };
            let entity = &mut self.entities[index];
            let base_changed = entity.pose.as_ref() != Some(&pose);
            let partials_changed = if let Some(actor) = &mut entity.actor {
                let face = self.actions.get(&id).map(|a| &a.face_layer).zip(action_time);
                actor.sample(skeleton, &pose, self.clock.host_tick, base_changed, face)?
            } else {
                false
            };
            if base_changed || partials_changed {
                entity.pose = Some(pose);
                entity.pose_revision += 1;
            }
        }
        Ok(())
    }
}

impl std::fmt::Debug for Scene {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scene")
            .field("id", &self.id)
            .field("clock", &self.clock)
            .field("entities", &self.entities)
            .field("resident_entities", &self.residents.len())
            .finish_non_exhaustive()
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
    fn staged_action_props_acquire_unique_names_after_replacement() {
        let mut scene = Scene::new();
        let owner = scene.add_entity(EntitySpec::default()).unwrap();
        let name = "@timeline/owner/c198-0".to_string();
        let old = scene.add_entity(EntitySpec {
            parent: Some(owner), name: Some(name.clone()), ..Default::default()
        }).unwrap();
        let new = scene.add_entity(EntitySpec { parent: Some(owner), ..Default::default() }).unwrap();
        assert!(scene.name_entity(new, name.clone()).is_err());
        assert_eq!(scene.entity_by_name(&name).unwrap().id, old);
        scene.stop_action(owner);
        scene.name_entity(new, name.clone()).unwrap();
        assert_eq!(scene.entity_by_name(&name).unwrap().id, new);
        assert!(scene.entity(old).is_none());
        assert!(scene.name_entity(new, "second".into()).is_err());
        assert!(scene.entity_by_name("second").is_none());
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

    #[test]
    fn set_attribute_visible_preserves_unrelated_hidden_indices_and_is_idempotent() {
        let make_mesh = |names: &[&str]| crate::assets::ModelMesh {
            lod: Default::default(),
            path: "bow.mdl".into(),
            part_index: 0,
            mesh_category: Some("normal".into()),
            submesh: (!names.is_empty()).then(|| crate::assets::ModelSubmeshInfo {
                index: 0,
                table_index: 0,
                imc_attribute_mask: None,
                attribute_index_mask: 0,
                attribute_index_mask_hex: "0x00000000".into(),
                attribute_names: names.iter().map(|n| (*n).into()).collect(),
                bone_start_index: 0,
                bone_count: 0,
            }),
            shape_influences: Vec::new(),
            shape_targets: Vec::new(),
            material_index: 0,
            material_slot: 0,
            material_name: "/mt_bow.mtrl".into(),
            color: [1.0; 3],
            bone_table: None,
            vertices: Vec::new(),
            indices: Vec::new(),
        };

        let mut loaded = crate::scene::empty_model_data();
        loaded.meshes = vec![
            make_mesh(&[]),
            make_mesh(&["atr_arrow"]),
            make_mesh(&["atr_arrow", "atr_extra"]),
            make_mesh(&["atr_other"]),
        ];
        let mut assets = Assets::new();
        let (model_id, _) = assets.insert_loaded_model(loaded);

        let mut scene = Scene::new();
        // Mesh 0 is already hidden by an unrelated IMC/EQP rule.
        let bow = scene
            .add_entity(EntitySpec {
                name: Some("bow".into()),
                model: model_id,
                prepared_options: PreparedModelOptions::default()
                    .with_hidden_mesh_indices(vec![0]),
                ..Default::default()
            })
            .unwrap();

        let rev0 = scene.revision();
        // Unknown attribute is an idempotent no-op.
        scene
            .set_attribute_visible(&assets, bow, "atr_nonexistent", false)
            .unwrap();
        assert_eq!(scene.revision(), rev0);
        assert_eq!(
            scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
            Some(vec![0])
        );

        // Hide atr_arrow -> adds 1 and 2 while preserving 0.
        scene
            .set_attribute_visible(&assets, bow, "atr_arrow", false)
            .unwrap();
        assert_eq!(
            scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
            Some(vec![0, 1, 2])
        );
        let rev1 = scene.revision();

        // Repeated hide is idempotent (no duplicates, no revision bump).
        scene
            .set_attribute_visible(&assets, bow, "atr_arrow", false)
            .unwrap();
        assert_eq!(scene.revision(), rev1);
        assert_eq!(
            scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
            Some(vec![0, 1, 2])
        );

        // Also hide atr_extra (covers mesh 2).
        scene
            .set_attribute_visible(&assets, bow, "atr_extra", false)
            .unwrap();
        assert_eq!(
            scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
            Some(vec![0, 1, 2])
        );

        // Showing atr_arrow reveals 1, keeps 2 hidden (still covered by atr_extra) and keeps 0 hidden!
        scene
            .set_attribute_visible(&assets, bow, "atr_arrow", true)
            .unwrap();
        assert_eq!(
            scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
            Some(vec![0, 2])
        );

        // Showing atr_extra reveals 2 while preserving IMC/EQP hidden mesh 0.
        scene
            .set_attribute_visible(&assets, bow, "atr_extra", true)
            .unwrap();
        assert_eq!(
            scene.entity(bow).unwrap().prepared_options.hidden_mesh_indices,
            Some(vec![0])
        );

        // Separate entity with no baseline hidden indices normalizes back to None.
        let clean_bow = scene
            .add_entity(EntitySpec {
                name: Some("clean_bow".into()),
                model: model_id,
                ..Default::default()
            })
            .unwrap();
        scene
            .set_attribute_visible(&assets, clean_bow, "atr_arrow", false)
            .unwrap();
        assert_eq!(
            scene
                .entity(clean_bow)
                .unwrap()
                .prepared_options
                .hidden_mesh_indices,
            Some(vec![1, 2])
        );
        scene
            .set_attribute_visible(&assets, clean_bow, "atr_arrow", true)
            .unwrap();
        assert_eq!(
            scene
                .entity(clean_bow)
                .unwrap()
                .prepared_options
                .hidden_mesh_indices,
            None
        );

        // Unknown entity reports an error.
        assert!(matches!(
            scene.set_attribute_visible(&assets, InstanceId(9999), "atr_arrow", true),
            Err(SceneError::UnknownEntity { .. })
        ));
    }

    #[test]
    fn history_clock_marks_pause_resume_reset_and_seek() {
        let mut scene = Scene::new();
        let assets = Assets::new();
        let epoch = scene.history_clock().0;
        scene.pause();
        scene.pause();
        assert_eq!(scene.history_clock().0, epoch + 1);
        scene.play();
        scene.reset();
        scene.seek_motion(&assets, 1.).unwrap();
        assert_eq!(scene.history_clock().0, epoch + 4);
    }
}
