use super::{
    AvfxFile, AvfxTimeline, CurveAges, EmitterAnimation, EmitterBase, EmitterComponents,
    EmitterParentFrame, InstanceClock, ParentColor, ParentComponents, RootTransformHistory,
    RootTransformSample, ShapeBinding, SpawnContext, SplitMix64, VfxBinderLifecycle,
    VfxBinderListener, VfxBinderMatrix, VfxBinderTarget, VfxBinderTargetSnapshot,
    VfxLinearBinderFrame, VfxLinearBinderInstance, VfxMeshInstance, VfxPointBinderFrame,
    VfxPointBinderInstance, VfxPointBinderState, VfxQuad, VfxRuntime, VfxTimelineLifecycle,
    basis_mul, basis_transform,
    clock::FrameworkClock,
    color_curve_seeded_at, cone, cone_model, curve_value_seeded_at, cylinder_model,
    inheritance::{Components, coordinate_mode},
    local_point_binder_curves,
    motion::{InjectionDirection, InjectionMotion},
    particle_coordinate_scale_at, particle_draw_transform_at, polyline, quat_rotate,
    rotation_scale_basis, sphere_model, static_linear_binder_factor, static_point_binder_position,
    timeline_root_binder_index, trace,
};
use crate::parser::{
    AvfxBinder, AvfxCurve, AvfxEmitterData, AvfxEmitterItem, AvfxParticle, AvfxParticleData,
    AvfxTimelineClipTarget, AvfxTimelineClipType, AvfxTimelineItemTarget, EmitterType,
    ParticleType, SphereModelEmitterData, signed_byte_index,
};

mod dissolve;
pub use dissolve::VfxDissolveInstance;

fn supports_staged_point_binder_transform(runtime: &VfxRuntime, binder: &AvfxBinder) -> bool {
    // These options affect target queries and independent Binder getters even
    // without PrpS.Pos. A zero/absent position must not bypass their limits.
    if matches!(binder.rotation_type as i8, 1..=3)
        || binder.vfx_scale_enabled
        || binder.vfx_scale_depth_offset
        || binder.vfx_scale_interpolation
        || binder.transform_scale_depth_offset
        || binder.transform_scale_interpolation
        || (binder.following_target_orientation
            && (static_point_binder_position(binder).is_none()
                || binder
                    .properties_start
                    .as_ref()
                    .is_some_and(|p| p.bct as u8 & 3 != 0)
                || !runtime
                    .bind_points
                    .iter()
                    .any(|point| point.id == binder.bind_point_id as u32)))
        || binder.bet
        || binder.properties_1.is_some()
        || binder.properties_2.is_some()
        || binder.properties_goal.is_some()
    {
        return false;
    }
    if let Some(properties) = &binder.properties_start {
        if properties.generate_delay != 0
            || properties.ring_enabled
            || (properties.position != Default::default()
                && static_point_binder_position(binder).is_none())
        {
            return false;
        }
    }
    if let Some(data) = &binder.data {
        if data.spring_strength_random.is_some() {
            return false;
        }
        if let Some(spring) = &data.spring_strength {
            if spring.pre_behavior != 0
                || spring.post_behavior != 0
                || spring.random_type != 0
                || spring.keys.len() != 1
                || spring.keys[0].time != 0
                || spring.keys[0].z != 1.0
            {
                return false;
            }
        }
    }
    true
}

fn point_target_after_initial_copy(outer: &AvfxBinder, inner: &AvfxBinder) -> Option<[f32; 3]> {
    if static_point_binder_position(outer) != Some([0.0; 3]) {
        return None;
    }
    let Some(inner_start) = inner.properties_start.as_ref() else {
        return None;
    };
    if inner_start.bind_point_id != inner.bind_point_id {
        return None;
    }
    let Some(data) = inner.data.as_ref() else {
        return None;
    };
    let Some(spring) = data.spring_strength.as_ref() else {
        return None;
    };
    if spring.pre_behavior != 0
        || spring.post_behavior != 0
        || spring.random_type != 0
        || spring.keys.len() != 2
        || spring.keys[0].time < 0
        || spring.keys[0].z != 1.0
        || spring.keys[1].time <= spring.keys[0].time
        || spring
            .keys
            .iter()
            .any(|key| !key.x.is_finite() || !key.y.is_finite() || !key.z.is_finite())
        || data.spring_strength_random.is_some()
        || data.carry_over_factor.is_some()
        || data.carry_over_factor_random.is_some()
        || data.distance.is_some()
        || data.distance_random.is_some()
        || !data.source.scalars.is_empty()
        || !data.source.curves.keys().all(|name| name == "SpS")
        || !data.source.curve3s.is_empty()
        || !data.source.color_curves.is_empty()
    {
        return None;
    }
    let mut without_spring = inner.clone();
    without_spring.data = outer.data.clone();
    let position = static_point_binder_position(&without_spring)?;
    without_spring.bind_point_id = outer.bind_point_id;
    let start = without_spring.properties_start.as_mut().unwrap();
    start.bind_point_id = outer.bind_point_id;
    start.position = outer.properties_start.as_ref()?.position.clone();
    (without_spring == *outer).then_some(position)
}

fn supports_dynamic_point_subtree(file: &AvfxFile, index: usize, visiting: &mut [bool]) -> bool {
    let Some(emitter) = file.emitters.get(index) else {
        return false;
    };
    if visiting[index]
        || emitter.emitter_type != Some(EmitterType::Point)
        || !matches!(emitter.data, None | Some(AvfxEmitterData::None))
    {
        return false;
    }
    visiting[index] = true;
    let current_item = |item: &AvfxEmitterItem| {
        matches!(coordinate_mode(item.parent_influence_coord), 2 | 8)
            && item.local_direction == 0
            && !item.influence_coord_binder
    };
    let particles = emitter
        .particle_items
        .iter()
        .filter(|item| item.enabled)
        .all(|item| {
            let Some(particle) = usize::try_from(item.target_index)
                .ok()
                .and_then(|index| file.particles.get(index))
            else {
                return false;
            };
            if !current_item(item) {
                return false;
            }
            if !matches!(
                particle.particle_type,
                Some(
                    ParticleType::Quad
                        | ParticleType::Model
                        | ParticleType::Windmill
                        | ParticleType::Polyline
                        | ParticleType::Powder
                )
            ) {
                return false;
            }
            if particle.particle_type == Some(ParticleType::Powder)
                && particle.simple_anim_enable
                && particle
                    .simple
                    .as_ref()
                    .is_some_and(|simple| !simple.bind_parent)
            {
                let simple = particle.simple.as_ref().unwrap();
                return particle.loop_end <= particle.loop_start
                    && !item.override_life
                    && !item.inherit_parent_life
                    && item.start_frame == 0
                    && particle.life.enabled
                    && particle.life.value.is_finite()
                    && particle.life.value > 0.0
                    && particle.life.value_random == 0.0
                    && particle.life.random_type == 0
                    && (simple.injection_vertex_bind_model_index as i8) < 0
                    && !simple.scale_by_parent;
            }
            true
        });
    let emitters = emitter
        .emitter_items
        .iter()
        .filter(|item| item.enabled)
        .all(|item| {
            current_item(item)
                && !item.override_life
                && !item.inherit_parent_life
                && item.start_frame == 0
                && usize::try_from(item.target_index)
                    .ok()
                    .is_some_and(|index| supports_dynamic_point_subtree(file, index, visiting))
        });
    visiting[index] = false;
    particles && emitters
}
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

/// Optional host data for a single input. Missing providers keep their current values.
/// Camera builders replace each other. By default equal timestamps are reads.
#[derive(Default)]
pub struct VfxFrameInputs<'a> {
    document: Option<VfxBinderMatrix>,
    targets: Option<&'a [VfxBinderTargetSnapshot]>,
    object: Option<super::VfxBinderObjectSnapshot>,
    objects: Option<&'a [super::VfxBinderTargetObjectSnapshot]>,
    camera: Option<FrameCamera>,
    refresh: Refresh,
}

enum FrameCamera {
    Orientation(super::VfxBinderCameraSnapshot),
    Snapshot(super::VfxCameraBinderSnapshot),
    View(super::VfxCameraViewSnapshot),
}

#[derive(Default, PartialEq)]
enum Refresh {
    #[default]
    OnTimeChange,
    Camera,
    Scene,
}

impl<'a> VfxFrameInputs<'a> {
    pub fn document_matrix(mut self, matrix: VfxBinderMatrix) -> Self {
        self.document = Some(matrix);
        self
    }

    pub fn targets(mut self, targets: &'a [VfxBinderTargetSnapshot]) -> Self {
        self.targets = Some(targets);
        self
    }

    pub fn sources(
        mut self,
        targets: Option<&'a [VfxBinderTargetSnapshot]>,
        object: Option<super::VfxBinderObjectSnapshot>,
    ) -> Self {
        self.targets = targets;
        self.object = object;
        self
    }

    pub fn target_objects(mut self, objects: &'a [super::VfxBinderTargetObjectSnapshot]) -> Self {
        self.objects = Some(objects);
        self
    }

    pub fn camera(mut self, camera: super::VfxBinderCameraSnapshot) -> Self {
        self.camera = Some(FrameCamera::Orientation(camera));
        self
    }

    pub fn camera_binder(mut self, snapshot: super::VfxCameraBinderSnapshot) -> Self {
        self.camera = Some(FrameCamera::Snapshot(snapshot));
        self
    }

    pub fn view(mut self, view: super::VfxCameraViewSnapshot) -> Self {
        self.camera = Some(FrameCamera::View(view));
        self
    }

    /// Re-run Prepare at a paused timestamp when the camera changes.
    pub fn preview(mut self) -> Self {
        self.refresh = Refresh::Camera;
        self
    }

    /// Also refresh when the owner pose or object changes.
    pub fn scene(mut self) -> Self {
        self.refresh = Refresh::Scene;
        self
    }
}

/// Playback retains Framework input history for the admitted Point-emitter subset.
/// Other files use the continuous preview, with the reason available to callers.
/// Absolute-time adapters run one input at their first timestamp, including
/// zero, and after seeking; subsequent unchanged timestamps remain reads.
/// This does not assert client fidelity for existing curve, Binder or GPU rules.
pub struct VfxPlayback {
    runtime: VfxRuntime,
    model_skin_targets: std::sync::Arc<HashSet<usize>>,
    state: Option<StagedPlayback>,
    fallback_reason: Option<String>,
    clock: FrameworkClock,
    seconds: f64,
    has_input: bool,
    host_input_pending: bool,
    update_error: Option<String>,
    continuous_polylines: RefCell<polyline::SubmittedHistory>,
}

impl VfxPlayback {
    /// Replace the posed equipment endpoints supplied by the Document listener.
    /// Selector -1 reads the current character and nonnegative selectors index targets.
    /// Replacing a pose does not advance the clock or shift submitted histories.
    pub fn set_weapon_trail_points(
        &mut self,
        current: super::VfxWeaponTrailPoints,
        targets: &[super::VfxWeaponTrailPoints],
    ) {
        self.runtime.weapon_trail_current = current;
        self.runtime.weapon_trail_targets.clear();
        self.runtime.weapon_trail_targets.extend_from_slice(targets);
    }

    /// Replace the named caster pose before the next input without advancing time.
    pub fn set_character_bones(
        &mut self,
        bones: HashMap<String, VfxBinderMatrix>,
    ) -> Result<(), String> {
        self.runtime.set_character_bones(bones)
    }

    /// Stage an ordered list from the host for the next preview input. Retained
    /// binders keep their target ordinals. A changed list requests one Prepare.
    pub fn set_binder_target_objects(
        &mut self,
        objects: &[super::VfxBinderTargetObjectSnapshot],
    ) -> Result<(), String> {
        VfxRuntime::validate_binder_target_objects(objects)?;
        let current = self
            .runtime
            .binder_target_objects
            .as_mut()
            .ok_or("Binder target object updates require an explicit initial provider")?;
        if current.as_slice() != objects {
            current.clear();
            current.extend_from_slice(objects);
            self.host_input_pending = true;
        }
        Ok(())
    }

    /// Replace posed BPTP=2 inputs before the next Binder query.
    pub fn set_damage_circle_sources(
        &mut self,
        caster: Option<super::VfxDamageCircleSource>,
        targets: &[Option<super::VfxDamageCircleSource>],
    ) {
        self.runtime.damage_circle_caster = caster;
        self.runtime.damage_circle_targets.clear();
        self.runtime
            .damage_circle_targets
            .extend_from_slice(targets);
    }

    /// Apply original Common fade control to the Scheduler at this live ordinal
    /// and all its currently registered descendants. Duration is in frames;
    /// mode's low two bits mean 0=unchanged alpha, 1=fade in, 2=fade out,
    /// 3=fade out and suppress ordinary factories. The flag inhibits retirement
    /// on fade completion. Numeric runs on the next explicit update, including
    /// zero delta; this call does not prepare objects or advance any clock.
    /// Pending factories inherit the owner's then-current fade on attachment.
    /// Control does not revive retired storage, and seeking discards it.
    pub fn configure_scheduler_fade(
        &mut self,
        scheduler_index: i32,
        duration: i32,
        mode: u32,
        inhibit_retirement: bool,
    ) -> Result<bool, String> {
        let Ok(ordinal) = usize::try_from(scheduler_index) else {
            return Ok(false);
        };
        if !self.runtime.has_resolved_binder_sources() {
            return Err("Scheduler fade requires resolved Binder sources".into());
        }
        let state = self
            .state
            .as_mut()
            .ok_or("Scheduler fade requires active staged playback")?;
        let Some(group) = state
            .scheduler_ordinary
            .iter()
            .enumerate()
            .filter(|(_, s)| s.linked)
            .nth(ordinal)
            .map(|(i, _)| i)
        else {
            return Ok(false);
        };
        configure_scheduler_fade_tree(
            &self.runtime.file,
            state,
            group,
            duration,
            mode,
            inhibit_retirement,
        )?;
        Ok(true)
    }

    /// External Document input between Framework updates. The Scheduler is its
    /// ordinal among currently registered Schedulers and the trigger number is
    /// one based (0x1403b1de0). A target
    /// Timeline is attached now at age zero, without an implicit Time/Prepare;
    /// the next explicit input advances it normally. Invalid mapping/unsupported
    /// targets leave playback intact. Seeking/reset does not replay inputs.
    pub fn trigger_document(
        &mut self,
        scheduler_index: i32,
        trigger_number: i32,
    ) -> Result<bool, String> {
        let groups = self
            .state
            .as_ref()
            .filter(|s| !s.scheduler_ordinary.is_empty())
            .map(|s| {
                s.scheduler_ordinary
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| v.linked)
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| (0..self.runtime.file.schedulers.len()).collect());
        let Some(mut input) = super::VfxSchedulerTrigger::from_document_input(
            groups.len(),
            scheduler_index,
            trigger_number,
        ) else {
            return Ok(false);
        };
        input.scheduler_index = groups[input.scheduler_index];
        if !self.runtime.has_resolved_binder_sources() {
            return Err("external triggers require resolved Binder sources".into());
        }
        let state = self
            .state
            .as_mut()
            .ok_or("external triggers require active staged playback")?;
        state.trigger_document(&self.runtime, input)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VfxModelSkinInstance {
    pub particle_index: usize,
    pub instance_id: u64,
    /// Actual resource-constructor order within one explicit host group.
    /// None means cross-document order is unknown, not a guessed timestamp.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aura_creation_order: Option<u64>,
    /// Character slots registered by successful Aura updates, retained for
    /// this instance. Weapon preview identities are fixed within a generation.
    /// None retains legacy routing or the special Document registration.
    /// This mask is not a live model/material registration provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aura_registered_target_slots: Option<u8>,
    /// Negative for the current character, nonnegative for its ordered target list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aura_target_selector: Option<i32>,
    pub color: [f32; 4],
    pub aura_color_begin: [f32; 4],
    pub aura_color_end: [f32; 4],
    pub aura_fresnel: [f32; 4],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aura_camera_facing: Option<VfxModelSkinCameraFacing>,
    pub aura_fresnel_selector: f32,
    pub aura_sem: f32,
    pub aura_eem: f32,
    pub aura_distortion_power: f32,
    pub aura_texture_uv: [[[f32; 4]; 2]; 3],
    pub aura_color_combine: [f32; 4],
    pub aura_material_combine: [f32; 4],
    pub aura_combine_extras: [f32; 4],
    pub aura_texture_controls: [u32; 3],
    pub aura_tc2_alpha_enabled: f32,
    pub aura_tc2_color_enabled: f32,
    pub aura_uv_point_density: [f32; 4],
    pub aura_color_mix: f32,
    pub age: f32,
    pub total_age: f32,
    pub curve_age: f32,
    pub curve_total_age: f32,
    pub render_curve_age: f32,
    pub render_curve_total_age: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VfxModelSkinCameraFacing {
    pub mode: i32,
    pub position: [f32; 3],
    pub movement_direction: [f32; 3],
    pub parent_y: [f32; 3],
    pub parent_z: [f32; 3],
    pub local_axis: [f32; 3],
    pub tree_old_linear: Option<[[f32; 3]; 3]>,
}

impl VfxModelSkinCameraFacing {
    pub fn direction_with_camera(
        self,
        camera_position: [f32; 3],
        view_dir: [f32; 3],
    ) -> Option<[f32; 3]> {
        self.direction_with_camera_basis(camera_position, view_dir, None)
    }

    pub fn direction_with_camera_up(
        self,
        camera_position: [f32; 3],
        view_dir: [f32; 3],
        camera_up: [f32; 3],
    ) -> Option<[f32; 3]> {
        self.direction_with_camera_basis(camera_position, view_dir, Some(camera_up))
    }

    fn direction_with_camera_basis(
        self,
        camera_position: [f32; 3],
        view_dir: [f32; 3],
        camera_up: Option<[f32; 3]>,
    ) -> Option<[f32; 3]> {
        if self.mode == crate::parser::rotation_direction_base::TREE_BILLBOARD {
            let old = self.tree_old_linear?;
            let ray = std::array::from_fn(|axis| self.position[axis] - camera_position[axis]);
            let basis = model_skin_tree_basis(ray, old[1])?;
            let scaled = std::array::from_fn(|axis| {
                let length = old[axis]
                    .iter()
                    .map(|value| value * value)
                    .sum::<f32>()
                    .sqrt();
                basis[axis].map(|value| value * length)
            });
            return normalize_model_skin_axis(basis_transform(scaled, self.local_axis));
        }
        let basis = match self.mode {
            crate::parser::rotation_direction_base::MOVE_DIRECTION_BILLBOARD => {
                let camera_up =
                    std::array::from_fn(|axis| camera_position[axis] - self.position[axis]);
                model_skin_direction_basis(
                    self.movement_direction,
                    [camera_up, self.parent_y, self.parent_z.map(|value| -value)],
                )
                .unwrap_or(super::VFX_IDENTITY_BASIS)
            }
            crate::parser::rotation_direction_base::BILLBOARD_AXIS_Y
            | crate::parser::rotation_direction_base::CAMERA_BILLBOARD_AXIS_Y => {
                let mut forward =
                    if self.mode == crate::parser::rotation_direction_base::BILLBOARD_AXIS_Y {
                        [-view_dir[0], 0.0, -view_dir[2]]
                    } else {
                        [
                            camera_position[0] - self.position[0],
                            0.0,
                            camera_position[2] - self.position[2],
                        ]
                    };
                if !forward.iter().all(|value| value.is_finite()) {
                    return None;
                }
                if !valid_model_skin_movement(forward) {
                    forward = [0.0, 0.0, 1.0];
                }
                model_skin_direction_basis(forward, [[0.0, 1.0, 0.0]])?
            }
            crate::parser::rotation_direction_base::SCREEN_BILLBOARD => {
                let [right, up, view] = match camera_up {
                    Some(up) => model_skin_camera_basis_from_up(view_dir, up)?,
                    None => model_skin_camera_basis(view_dir)?,
                };
                [right.map(|value| -value), up, view.map(|value| -value)]
            }
            crate::parser::rotation_direction_base::CAMERA_BILLBOARD => {
                if !camera_position.iter().all(|value| value.is_finite()) {
                    return None;
                }
                let camera_up = match camera_up {
                    Some(up) => model_skin_camera_basis_from_up(view_dir, up)?,
                    None => model_skin_camera_basis(view_dir)?,
                }[1];
                let forward =
                    std::array::from_fn(|axis| camera_position[axis] - self.position[axis]);
                model_skin_direction_basis(forward, [camera_up])
                    .or_else(|| model_skin_direction_basis([0.0, 0.0, 1.0], [camera_up]))
                    .unwrap_or(super::VFX_IDENTITY_BASIS)
            }
            _ => return None,
        };
        normalize_model_skin_axis(basis_transform(basis, self.local_axis))
    }
}

#[derive(Clone, Copy)]
enum ModelSkinDirectionBasis {
    Fixed([[f32; 3]; 3]),
    Camera {
        mode: i32,
        position: [f32; 3],
        movement_direction: [f32; 3],
        parent_y: [f32; 3],
        parent_z: [f32; 3],
        local: [[f32; 3]; 3],
        tree_old_linear: Option<[[f32; 3]; 3]>,
    },
}

fn aura_combine_mode(mode: i32) -> ([f32; 4], f32) {
    let mut coefficients = [0.0; 4];
    if (0..4).contains(&mode) {
        coefficients[mode as usize] = 1.0;
    }
    (coefficients, f32::from(mode == 4))
}

fn model_skin_uv_rows(
    runtime: &VfxRuntime,
    particle: &trace::ParticleView,
    index: i32,
    ages: CurveAges,
    seed: u64,
) -> [[f32; 4]; 2] {
    if let Some(caches) = &particle.client_model_skin_uv {
        let Some(cache) = caches.get((index & 7) as usize).copied().flatten() else {
            return [[0.0; 4]; 2];
        };
        return super::model_skin_numeric::uv_rows(
            cache.scale,
            cache.scroll,
            cache.rotation,
            runtime
                .client_binder_random
                .as_ref()
                .map(|(_, _, mode)| *mode),
        );
    }
    aura_uv_rows(
        &runtime.file.particles[particle.definition],
        index,
        ages,
        seed,
    )
}

fn aura_uv_rows(particle: &AvfxParticle, index: i32, ages: CurveAges, seed: u64) -> [[f32; 4]; 2] {
    let Some((index, set)) = usize::try_from(index & 7)
        .ok()
        .and_then(|index| particle.uv_sets.get(index).map(|set| (index, set)))
    else {
        return [[0.0; 4]; 2];
    };
    let seed = SplitMix64::seeded(seed, index as u64, 0x5556, 0).next_u64();
    let scale = super::eval2_seeded_at(&set.scale, ages, 1.0, seed ^ 0x5C1E);
    let scroll = super::eval2_seeded_at(&set.scroll, ages, 0.0, seed ^ 0x5C01);
    let angle = curve_value_seeded_at(&set.rotation, &set.rotation_random, ages, 0.0, seed ^ 0xA07);
    super::model_skin_numeric::uv_rows(scale, scroll, angle, None)
}

/// Rebuild a staged emitter from its own clock and two parent snapshots.
/// The auxiliary getter remains rooted at Binder, separate from each ancestor's
/// already composed main matrix. Memoization shares immutable birth prefixes.
pub(super) fn staged_emitter_animation<'a>(
    runtime: &'a VfxRuntime,
    root_base: EmitterBase,
    history: &[RootTransformSample],
    direction: [f32; 3],
    root_seed: u64,
    path: &[trace::EmitterSnapshot],
) -> Option<EmitterAnimation<'a>> {
    staged_emitter_animation_from_file(
        &runtime.file,
        root_base,
        history,
        direction,
        root_seed,
        path,
    )
}

pub(super) fn staged_emitter_animation_from_file<'a>(
    file: &'a AvfxFile,
    root_base: EmitterBase,
    history: &[RootTransformSample],
    direction: [f32; 3],
    root_seed: u64,
    path: &[trace::EmitterSnapshot],
) -> Option<EmitterAnimation<'a>> {
    type Key = Vec<(
        u64,
        u32,
        u32,
        u32,
        Option<[u32; 3]>,
        usize,
        bool,
        usize,
        Option<[[u32; 3]; 3]>,
    )>;
    fn walk<'a>(
        file: &'a AvfxFile,
        root_base: EmitterBase,
        history: &[RootTransformSample],
        direction: [f32; 3],
        root_seed: u64,
        path: &[trace::EmitterSnapshot],
        cache: &mut HashMap<Key, EmitterAnimation<'a>>,
    ) -> Option<EmitterAnimation<'a>> {
        let (owner, ancestors) = path.split_last()?;
        let key: Key = path
            .iter()
            .map(|snapshot| {
                (
                    snapshot.id,
                    snapshot.curve_age.to_bits(),
                    snapshot.curve_total_age.to_bits(),
                    snapshot.gravity_offset.to_bits(),
                    snapshot.displacement.map(|v| v.map(f32::to_bits)),
                    snapshot.input_update,
                    snapshot.constructor_cache,
                    snapshot
                        .detached_parent
                        .as_ref()
                        .map_or(0, |s| std::sync::Arc::as_ptr(s) as usize),
                    snapshot
                        .parameter_values
                        .map(|v| v.xyz.map(|axis| axis.map(f32::to_bits))),
                )
            })
            .collect();
        if let Some(value) = cache.get(&key) {
            return Some(value.clone());
        }
        let sampled_root = if owner.constructor_cache {
            history
                .iter()
                .find(|sample| sample.input_update == owner.input_update)?
                .base
        } else if history.is_empty() {
            root_base
        } else {
            history
                .iter()
                .rev()
                .find(|sample| sample.input_update <= owner.input_update)?
                .base
        };
        let emitter = file.emitters.get(owner.definition)?;
        let seed = if ancestors.is_empty() {
            root_seed
        } else {
            owner.id
        };
        let mut animation = EmitterAnimation {
            parameter_values: owner.parameter_values,
            shape_first: owner.shape_first,
            emitter,
            clock: owner.clock,
            base: sampled_root,
            binder_base: sampled_root,
            direction,
            parent: None,
            sampled_parent: None,
            parent_components: ParentComponents::None,
            creation_angle: [0.0; 3],
            random: SplitMix64::seeded(owner.definition as u64 ^ 0xE417, 0, seed, 0x1A2B),
        };
        if let Some(parent) = ancestors.last() {
            let item = file
                .emitters
                .get(parent.definition)?
                .emitter_items
                .get(owner.source_item_index?)?;
            let now_animation = walk(
                file, root_base, history, direction, root_seed, ancestors, cache,
            )?;
            let mut birth_path = owner.birth_path.to_vec();
            let birth_parent = birth_path.last_mut()?;
            birth_parent.curve_age = owner.parent_curve_age;
            birth_parent.curve_total_age = owner.parent_curve_total_age;
            birth_parent.gravity_offset = owner.parent_gravity_offset;
            let emitter_delta = birth_parent.world_delta;
            let birth_animation = walk(
                file,
                root_base,
                history,
                direction,
                root_seed,
                &birth_path,
                cache,
            )?;
            let birth_ages = CurveAges {
                local: owner.parent_curve_age,
                total: owner.parent_curve_total_age,
            };
            let now_ages = CurveAges {
                local: parent.curve_age,
                total: parent.curve_total_age,
            };
            let birth = birth_animation
                .at_with_gravity_at(
                    owner.parent_curve_age,
                    birth_ages,
                    Some(owner.parent_gravity_offset),
                )
                .world();
            let now = now_animation
                .at_with_gravity_at(parent.curve_age, now_ages, Some(parent.gravity_offset))
                .world();
            let now = owner
                .detached_parent
                .as_deref()
                .map_or(now, |srt| srt.apply(now));
            let mut random = SplitMix64::seeded(root_seed, owner.id, owner.shape_ordinal, 0x454D);
            let injection = VfxRuntime::sample_injection_from_file(
                file,
                &birth_animation,
                owner.parent_curve_age,
                owner.shape_ordinal,
                birth,
                owner.birth_draws,
                &mut random,
            )?;
            let motion = InjectionMotion::new(
                item,
                birth,
                injection.position,
                injection.direction,
                injection.velocity,
                emitter_delta,
            );
            let bound = injection
                .binding
                .position(&now_animation, parent.curve_age, now);
            animation.sampled_parent = Some(EmitterParentFrame {
                displacement: owner.displacement,
                birth,
                now,
                motion,
                bound,
            });
            animation.direction = motion.direction;
            animation.creation_angle = item
                .by_injection_angle
                .map(|value| value * f32::from(owner.injection_ordinal));
            let components_at =
                |value: &EmitterAnimation<'a>, index: usize, seed: u64, ages: CurveAges| {
                    EmitterComponents {
                        emitter: value.emitter,
                        emitter_index: index,
                        instance_seed: seed,
                        clock: value.clock,
                        parent: value.parent_components,
                        parameter_values: value.parameter_values,
                        creation_angle: value.creation_angle,
                    }
                    .at_ages(ages.local, ages)
                };
            let parent_seed = if ancestors.len() == 1 {
                root_seed
            } else {
                parent.id
            };
            let components = match coordinate_mode(item.parent_influence_coord) {
                0 => None,
                3 => Some(components_at(
                    &birth_animation,
                    parent.definition,
                    parent_seed,
                    birth_ages,
                )),
                2 | 8 => Some(components_at(
                    &now_animation,
                    parent.definition,
                    parent_seed,
                    now_ages,
                )),
                _ => {
                    let value =
                        components_at(&now_animation, parent.definition, parent_seed, now_ages);
                    Some(Components {
                        scale: if item.influence_coord_scale {
                            value.scale
                        } else {
                            [1.0; 3]
                        },
                        rotation: if item.influence_coord_rot {
                            value.rotation
                        } else {
                            [0.0; 3]
                        },
                    })
                }
            };
            animation.parent_components =
                components.map_or(ParentComponents::None, ParentComponents::Initial);
        }
        cache.insert(key, animation.clone());
        Some(animation)
    }
    walk(
        file,
        root_base,
        history,
        direction,
        root_seed,
        path,
        &mut HashMap::new(),
    )
}

impl VfxPlayback {
    pub fn new(runtime: VfxRuntime) -> Self {
        Self::new_with_model_surfaces(runtime, &[])
    }

    /// Supply definitions with prepared surface resources. The first active
    /// surface callback requiring an unprepared definition reports a diagnostic.
    pub fn new_with_model_surfaces(runtime: VfxRuntime, particle_indexes: &[usize]) -> Self {
        let model_skin_targets = particle_indexes
            .iter()
            .copied()
            .filter(|&index| {
                runtime.file.particles.get(index).is_some_and(|particle| {
                    matches!(
                        (&particle.particle_type, &particle.data),
                        (
                            Some(ParticleType::ModelSkin),
                            AvfxParticleData::ModelSkin(_)
                        ) | (Some(ParticleType::Dissolve), AvfxParticleData::Dissolve(_))
                    )
                })
            })
            .collect();
        let mut playback = Self {
            runtime,
            model_skin_targets: std::sync::Arc::new(model_skin_targets),
            state: None,
            fallback_reason: None,
            clock: FrameworkClock::default(),
            seconds: 0.0,
            has_input: false,
            host_input_pending: false,
            update_error: None,
            continuous_polylines: Default::default(),
        };
        playback.reset();
        playback
    }

    /// None means staged scheduling is active, not that every AVFX field is supported.
    pub fn fallback_reason(&self) -> Option<&str> {
        self.fallback_reason.as_deref()
    }

    /// True only after the Document ended and all retained particle tails retired.
    pub fn is_finished(&self) -> bool {
        self.state
            .as_ref()
            .is_some_and(|state| state.document_ended && state.instances.is_empty())
    }

    /// Current explicit TLS snapshot, including Binder and connected
    /// Polyline/model/Trigger consumers. None retains legacy preview seeding.
    pub fn client_binder_random_state(&self) -> Option<super::VfxClientRandomState> {
        self.runtime.client_binder_random_state()
    }

    /// Number of Clip-requested Document replacements in this playback.
    /// A REST request is processed at the next input, including a zero update;
    /// ordinary reads do not replace the Document. Explicit reset starts at 0.
    pub fn document_generation(&self) -> Option<u64> {
        self.state.as_ref().map(|state| state.document_generation)
    }

    pub fn reset(&mut self) {
        self.runtime.continuous_parents.clear();
        *self.continuous_polylines.get_mut() = Default::default();
        self.runtime.reset_client_binder_random_state();
        self.clock = FrameworkClock::default();
        self.seconds = 0.0;
        self.has_input = false;
        self.host_input_pending = false;
        match StagedPlayback::new(&self.runtime, &self.model_skin_targets) {
            Ok(state) => {
                self.state = Some(state);
                self.fallback_reason = None;
            }
            Err(reason) => self.fallback(reason),
        }
    }

    fn fallback(&mut self, reason: String) {
        self.state = None;
        self.fallback_reason = Some(reason);
    }

    fn validate_camera_binder_update(
        &self,
        snapshot: &super::VfxCameraBinderSnapshot,
    ) -> Result<(), String> {
        if self.runtime.camera_binder.is_none() {
            return Err("Camera updates require an explicit initial Camera snapshot".into());
        }
        self.runtime.validate_camera_binder_snapshot(snapshot)?;
        let state = self
            .state
            .as_ref()
            .ok_or("Camera updates require active staged playback")?;
        // Include pending factories and templates: a source may be needed at a
        // later birth even when no Camera instance exists yet.
        let mut required = Vec::new();
        for parent in &state.timeline_parents {
            if let Some(index) = parent.binder_index {
                required.push((index, true));
            }
            for item in parent.definition.items.iter().filter(|item| {
                item.enabled && matches!(item.target(), AvfxTimelineItemTarget::Emitter(_))
            }) {
                if let Ok(index) = usize::try_from(signed_byte_index(item.binder_index)) {
                    required.push((index, false));
                }
            }
        }
        for root in &state.roots {
            if let Some(camera) = &root.camera_binder {
                required.push((camera.binder_index, false));
            }
            if let Some(index) = root.pending_binder {
                required.push((index, false));
            }
        }
        for (index, timeline) in required {
            if self
                .runtime
                .file
                .binders
                .get(index)
                .is_some_and(|binder| binder.binder_type == 3)
                && !self
                    .runtime
                    .supports_camera_binder_input(index, timeline, snapshot)
            {
                return Err("Camera update is missing required query, distance or Timeline constructor sources".into());
            }
        }
        Ok(())
    }

    fn validate_binder_sources(
        &self,
        targets: Option<&[VfxBinderTargetSnapshot]>,
        object: Option<super::VfxBinderObjectSnapshot>,
    ) -> Result<(), String> {
        if let Some(targets) = targets {
            if self.runtime.binder_targets.is_none() {
                return Err("Binder target updates require an explicit initial provider".into());
            }
            VfxRuntime::validate_binder_target_snapshot(targets)?;
        }
        if let Some(object) = object {
            if self.runtime.binder_object.is_none() {
                return Err("Binder object updates require an explicit initial provider".into());
            }
            object.validate()?;
        }
        if (targets.is_some() || object.is_some())
            && self.state.as_ref().is_some_and(|state| {
                state.roots.iter().any(|root| {
                    !root.document_source
                        && root.linear_binder.is_none()
                        && root.spline_binder.is_none()
                        && root.point_binder.is_none()
                        && root.camera_binder.is_none()
                        && root.pending_binder.is_none()
                        && root.timeline_parent.is_none()
                })
            })
        {
            return Err(
                "dynamic Binder source updates require persistent local Binder roots".into(),
            );
        }
        Ok(())
    }

    fn install_binder_sources(
        &mut self,
        targets: Option<&[VfxBinderTargetSnapshot]>,
        object: Option<super::VfxBinderObjectSnapshot>,
    ) {
        if let Some(targets) = targets {
            self.runtime.binder_targets = Some(targets.to_vec());
        }
        if let Some(object) = object {
            self.runtime.binder_object = Some(object);
        }
    }

    /// Queue a resolved host snapshot. This does not advance, draw, or consume
    /// random values. The next valid absolute-time update prepares once even
    /// when its timestamp is unchanged; repeated identical snapshots are reads.
    /// Requires with_model_skin_target_snapshot at runtime construction.
    pub fn set_model_skin_target_input(
        &mut self,
        input: super::VfxModelSkinTargetInput,
    ) -> Result<(), String> {
        let host = self
            .runtime
            .model_skin_host
            .as_ref()
            .ok_or("ModelSkin target updates require an explicit initial host")?;
        self.host_input_pending |= host.set_input(input);
        Ok(())
    }

    /// Publish the current character and its indexed targets before the next update.
    pub fn set_model_skin_character_list(
        &mut self,
        current: super::VfxModelSkinTargetInput,
        targets: &[super::VfxModelSkinTargetInput],
    ) -> Result<(), String> {
        let host = self
            .runtime
            .model_skin_host
            .as_ref()
            .ok_or("ModelSkin target list requires an explicit initial host")?;
        self.host_input_pending |= host.set_list(current, targets)?;
        Ok(())
    }

    /// One input update, including a zero delta, runs exactly once. Invalid input
    /// leaves state unchanged. Budget exhaustion switches to continuous sampling
    /// of the entire file; a partially advanced tree is never rendered.
    pub fn advance(&mut self, seconds: f32) -> Result<(), String> {
        self.advance_with(seconds, VfxFrameInputs::default())
    }

    pub fn advance_with(&mut self, seconds: f32, inputs: VfxFrameInputs<'_>) -> Result<(), String> {
        self.step(seconds, inputs, false)
    }

    fn simulate(&mut self, seconds: f32) -> Result<(), String> {
        let frames = self.clock.advance(seconds)?;
        self.host_input_pending = false;
        self.seconds += f64::from(seconds);
        self.has_input = true;
        if let Some(state) = &mut self.state {
            if let Err(reason) = state
                .advance(&self.runtime, frames)
                .map(|_| state.resolve_particle_motion_births(&self.runtime))
                .and_then(|_| state.sync_powder_states(&self.runtime))
            {
                self.fallback(reason);
            } else if frames > 0.0 {
                state.sync_model_number_states(&self.runtime);
                state.draw_history_pending.set(true);
                state.texture_draw_pending.set(true);
            } else {
                state.sync_model_number_states(&self.runtime);
                state.texture_draw_pending.set(true);
            }
        }
        if self.state.is_none() {
            self.continuous_polylines.get_mut().pending |= frames > 0.0;
            self.runtime
                .update_continuous_parents(self.seconds as f32 * super::AVFX_FPS);
        }
        Ok(())
    }

    /// Read both geometry buffers without advancing simulation. The first read
    /// after a positive update commits Line/Polyline draw history; repeated
    /// reads reuse the submitted geometry. Texture Always callbacks also run
    /// after explicit zero-delta inputs, independently of Line draw history.
    pub fn sample(&self, quads: &mut Vec<VfxQuad>, meshes: &mut Vec<VfxMeshInstance>) {
        if let Some(state) = &self.state {
            quads.clear();
            meshes.clear();
            state.sample(&self.runtime, None, quads, meshes);
        } else {
            self.runtime.sample_with_polylines(
                self.seconds as f32,
                quads,
                &mut self.continuous_polylines.borrow_mut(),
                self.runtime
                    .client_binder_random
                    .as_ref()
                    .map(|(state, _, _)| state),
            );
            self.runtime.sample_mesh(self.seconds as f32, meshes);
        }
    }

    /// Visit scene lights, camera shake and screen filters belonging to live playback owners.
    pub fn visit_scene_effects(&self, mut visit: impl FnMut(super::VfxSceneEffect)) {
        let runtime = &self.runtime;
        if !runtime
            .file
            .effectors
            .iter()
            .any(crate::parser::AvfxEffector::has_scene_output)
        {
            return;
        }
        // FaBP=1 asks the Document listener for the caster origin, including
        // its C012 point override and command matrix. A missed query selects
        // the viewing camera when the renderer tests the slot's fade distance.
        let caster = || {
            runtime
                .resolved_point_target(&crate::AvfxBinderProperties::default(), false, -1)
                .map(|target| target.position)
        };
        let mut append = |index: i32, age, position, seed| {
            if let Some(effect) = usize::try_from(signed_byte_index(index))
                .ok()
                .and_then(|i| runtime.file.effectors.get(i))
                .and_then(|e| super::effector::sample(e, age, position, caster, seed))
            {
                visit(effect);
            }
        };
        let Some(state) = &self.state else {
            runtime.visit_ambient(
                self.seconds as f32 * super::AVFX_FPS,
                &mut append,
                &mut |_, _, _| {},
            );
            return;
        };
        for (i, root) in state.roots.iter().enumerate() {
            state.instances.visit_emitters(i, &mut |path, age| {
                let owner = path.last().unwrap();
                let index = runtime.file.emitters[owner.definition].effector_index;
                if signed_byte_index(index) < 0 {
                    return;
                }
                if let Some(animation) = staged_emitter_animation(
                    runtime,
                    root.base,
                    &root.history,
                    root.direction,
                    root.seed,
                    path,
                ) {
                    let ages = CurveAges {
                        local: owner.curve_age,
                        total: owner.curve_total_age,
                    };
                    let origin = animation
                        .at_with_gravity_at(ages.local, ages, Some(owner.gravity_offset))
                        .world();
                    append(index, age, origin, owner.id);
                }
            });
        }
        if !state.shared_events {
            runtime.visit_timelines(state.elapsed_frames, |timeline, age, seed| {
                if !runtime.has_resolved_binder_sources()
                    || signed_byte_index(timeline.binder_index) < 0
                {
                    runtime.sample_direct_effectors(timeline, age, seed, &mut append);
                }
            });
        }
        for parent in &state.timeline_parents {
            if parent.ended {
                continue;
            }
            for &(item, born, life) in &parent.effectors {
                let age = state.elapsed_frames - born;
                if life >= 0. && age > life {
                    continue;
                }
                let item = &parent.definition.items[item];
                let binder = signed_byte_index(item.binder_index);
                let origin = if binder < 0 {
                    parent.base
                } else {
                    runtime.bind_base(binder)
                };
                append(item.effector_index, age, origin, born.to_bits() as u64);
            }
        }
    }

    /// Sample Depth order using keys captured by the caller at registration.
    /// The callback receives playback instance ID and particle definition index
    /// for ordinary geometry only. Decal/DecalRing use the independent list and
    /// do not request Depth keys; their registrations still belong to the shared
    /// client registration counter owned by the caller.
    /// Missing keys or continuous fallback return an error before any output,
    /// draw history, or random state changes. Non-Depth files use normal sampling.
    /// This does not reconstruct registration matrices or the shared counter.
    pub fn sample_with_depth_keys(
        &self,
        mut key_for: impl FnMut(u64, usize) -> Option<u64>,
        quads: &mut Vec<VfxQuad>,
        meshes: &mut Vec<VfxMeshInstance>,
    ) -> Result<(), String> {
        if self.runtime.file.global.draw_order != 2 {
            self.sample(quads, meshes);
            return Ok(());
        }
        let state = self
            .state
            .as_ref()
            .ok_or("Depth registration requires staged playback")?;
        let mut keys = HashMap::new();
        for index in 0..state.roots.len() {
            for particle in state.instances.particles(index) {
                if matches!(
                    self.runtime.file.particles[particle.definition].particle_type,
                    Some(
                        ParticleType::ModelSkin
                            | ParticleType::Dissolve
                            | ParticleType::Decal
                            | ParticleType::DecalRing
                    )
                ) {
                    continue;
                }
                let key = key_for(particle.id, particle.definition).ok_or_else(|| {
                    format!("missing Depth registration for instance {}", particle.id)
                })?;
                keys.insert(particle.id, key);
            }
        }
        quads.clear();
        meshes.clear();
        state.sample(&self.runtime, Some(&keys), quads, meshes);
        Ok(())
    }

    /// Live modifier identities; continuous fallback deliberately yields none.
    pub fn model_skin_instances(&self) -> Vec<VfxModelSkinInstance> {
        let Some(state) = &self.state else {
            return Vec::new();
        };
        staged_model_skin_instances(&self.runtime, state)
    }

    /// Earliest observed instance per definition and target character, with its last
    /// observable parameters. A target can retain this resource after it dies.
    pub fn observed_model_skin_instances(&self) -> Vec<VfxModelSkinInstance> {
        let Some(state) = &self.state else {
            return Vec::new();
        };
        let mut observed = state
            .model_skin_observed
            .values()
            .copied()
            .collect::<Vec<_>>();
        observed.sort_unstable_by_key(|instance| instance.instance_id);
        observed
    }

    /// Adapter for the preview's absolute animation timestamps. The first
    /// timestamp initializes one input, including zero. Later equal timestamps
    /// are reads; a backwards timestamp resets and advances once from zero. It
    /// cannot reconstruct an earlier sequence of Framework inputs after seeking.
    pub fn update_to(&mut self, seconds: f32) -> bool {
        self.update_to_with(seconds, VfxFrameInputs::default())
    }

    /// Returns false for rejected inputs. See last_update_error for the reason.
    pub fn update_to_with(&mut self, seconds: f32, inputs: VfxFrameInputs<'_>) -> bool {
        self.update_error = self.step(seconds, inputs, true).err();
        self.update_error.is_none()
    }

    pub fn last_update_error(&self) -> Option<&str> {
        self.update_error.as_deref()
    }

    fn validate_preview_binder_inputs(
        &self,
        targets: Option<&[VfxBinderTargetSnapshot]>,
        object: Option<super::VfxBinderObjectSnapshot>,
        camera: Option<super::VfxBinderCameraSnapshot>,
        camera_binder: Option<&super::VfxCameraBinderSnapshot>,
    ) -> Result<(), String> {
        if let Some(camera) = camera {
            camera.validate()?;
        }
        self.validate_binder_sources(targets, object)?;
        if camera_binder.is_none()
            && camera.is_some_and(|camera| {
                self.runtime
                    .camera_binder
                    .as_ref()
                    .is_some_and(|input| input.camera != camera)
            })
        {
            return Err("Camera Binder updates require a complete Camera snapshot".into());
        }
        if let Some(snapshot) = camera_binder {
            if self.runtime.camera_binder.is_none() {
                return Err("Camera view updates require an explicit initial complete view".into());
            }
            self.runtime.validate_camera_binder_snapshot(snapshot)?;
            if self.state.is_some() {
                self.validate_camera_binder_update(snapshot)?;
            }
        }
        Ok(())
    }

    fn install_preview_binder_inputs(
        &mut self,
        targets: Option<&[VfxBinderTargetSnapshot]>,
        object: Option<super::VfxBinderObjectSnapshot>,
        camera: Option<super::VfxBinderCameraSnapshot>,
        camera_binder: Option<super::VfxCameraBinderSnapshot>,
    ) {
        self.install_binder_sources(targets, object);
        if let Some(camera) = camera {
            self.runtime.camera_position = Some(camera.position);
            self.runtime.binder_camera = Some(camera);
        }
        if let Some(snapshot) = camera_binder {
            self.runtime.install_camera_binder_snapshot(snapshot);
        }
    }

    /// Construct a fresh preview tree with current resolved sources, without
    /// Time/Prepare or drawing. An ordered group resets its shared stream once,
    /// constructs ALL members in order with these methods, then advances them.
    /// Input validation precedes source, clock and random mutations. Document
    /// REST is separate and continues the current stream.
    pub fn reset_preview_binder_sources(
        &mut self,
        targets: Option<&[VfxBinderTargetSnapshot]>,
        object: Option<super::VfxBinderObjectSnapshot>,
        camera: Option<super::VfxBinderCameraSnapshot>,
    ) -> Result<(), String> {
        self.validate_preview_binder_inputs(targets, object, camera, None)?;
        self.install_preview_binder_inputs(targets, object, camera, None);
        self.reset();
        Ok(())
    }

    /// Construction-only reset with complete inverse view/viewport sources.
    pub fn reset_preview_camera_view(
        &mut self,
        targets: Option<&[VfxBinderTargetSnapshot]>,
        view: super::VfxCameraViewSnapshot,
    ) -> Result<(), String> {
        view.validate()?;
        let snapshot = self.runtime.preview_camera_binder_snapshot(view);
        self.validate_preview_binder_inputs(targets, None, Some(view.camera), snapshot.as_ref())?;
        self.install_preview_binder_inputs(targets, None, Some(view.camera), snapshot);
        self.reset();
        Ok(())
    }

    fn step(
        &mut self,
        seconds: f32,
        inputs: VfxFrameInputs<'_>,
        absolute: bool,
    ) -> Result<(), String> {
        if absolute && (!seconds.is_finite() || seconds < 0.0) {
            return Err("preview timestamp must be finite and nonnegative".into());
        }
        let VfxFrameInputs {
            document,
            targets,
            object,
            objects,
            camera,
            refresh,
        } = inputs;
        let plain = document.is_none()
            && targets.is_none()
            && object.is_none()
            && objects.is_none()
            && camera.is_none();
        let document = if let Some(host) = document {
            if !self.runtime.file.binders.is_empty() {
                return Err(
                    "dynamic Document matrices with Binder providers are not implemented".into(),
                );
            }
            if !absolute && self.state.is_none() {
                return Err("dynamic Document matrices require active staged playback".into());
            }
            Some(self.runtime.document_transform_for_host(host)?)
        } else {
            None
        };
        if let Some(objects) = objects {
            if self.runtime.binder_target_objects.is_none() {
                return Err(
                    "Binder target object updates require an explicit initial provider".into(),
                );
            }
            VfxRuntime::validate_binder_target_objects(objects)?;
            if !absolute && self.state.is_none() {
                return Err("Binder target object updates require active staged playback".into());
            }
        }
        let explicit_snapshot = matches!(camera, Some(FrameCamera::Snapshot(_)));
        let (camera, snapshot) = match camera {
            Some(FrameCamera::View(view)) => {
                view.validate()?;
                (
                    Some(view.camera),
                    self.runtime.preview_camera_binder_snapshot(view),
                )
            }
            Some(FrameCamera::Orientation(camera)) => (Some(camera), None),
            Some(FrameCamera::Snapshot(snapshot)) => {
                self.validate_camera_binder_update(&snapshot)?;
                (None, Some(snapshot))
            }
            None => (None, None),
        };
        if explicit_snapshot {
            self.validate_binder_sources(targets, object)?;
        } else {
            self.validate_preview_binder_inputs(targets, object, camera, snapshot.as_ref())?;
        }
        if !absolute && (targets.is_some() || object.is_some()) && self.state.is_none() {
            return Err("Binder source updates require active staged playback".into());
        }

        // An explicit delta always runs, even at zero. Absolute reads can skip
        // Prepare, but only after validating all supplied providers.
        let target = f64::from(seconds);
        let seeking = absolute && target < self.seconds;
        if absolute && target == self.seconds && self.has_input {
            let camera_changed = camera.is_some_and(|v| self.runtime.binder_camera != Some(v))
                || snapshot
                    .as_ref()
                    .is_some_and(|v| self.runtime.camera_binder.as_ref() != Some(v));
            let pose_changed = targets
                .is_some_and(|v| self.runtime.binder_targets.as_deref() != Some(v))
                || object.is_some_and(|v| self.runtime.binder_object != Some(v))
                || document.is_some_and(|v| self.runtime.document_transform != v);
            let prepare = (self.host_input_pending && objects.is_none() && !explicit_snapshot)
                || (refresh != Refresh::OnTimeChange && camera_changed)
                || (refresh == Refresh::Scene && pose_changed);
            if !prepare {
                return Ok(());
            }
        }
        let delta = if absolute && !seeking {
            (target - self.seconds) as f32
        } else {
            seconds
        };
        if !plain {
            // Validate time before committing any provider or rebuilding birth caches.
            let mut clock = if seeking {
                FrameworkClock::default()
            } else {
                FrameworkClock {
                    remainder: self.clock.remainder,
                }
            };
            clock.advance(delta)?;
            if let Some(document) = document {
                self.runtime.document_transform = document;
            }
            if let Some(objects) = objects {
                self.runtime.binder_target_objects = Some(objects.to_vec());
            }
            self.install_preview_binder_inputs(targets, object, camera, snapshot);
        }
        if seeking {
            self.reset();
        }
        if let Err(reason) = self.simulate(delta) {
            if !absolute || !plain {
                return Err(reason);
            }
            self.fallback(reason);
        }
        if absolute {
            self.seconds = target;
        }
        Ok(())
    }

    pub fn sample_at(
        &mut self,
        seconds: f32,
        quads: &mut Vec<VfxQuad>,
        meshes: &mut Vec<VfxMeshInstance>,
    ) {
        if !self.update_to(seconds) {
            quads.clear();
            meshes.clear();
            return;
        }
        self.sample(quads, meshes);
    }
}

fn staged_model_skin_instances(
    runtime: &VfxRuntime,
    state: &StagedPlayback,
) -> Vec<VfxModelSkinInstance> {
    let mut active = Vec::new();
    let mut packets = state.model_skin_packets.borrow_mut();
    let mut revisions = HashMap::new();
    let mut live_ids = HashSet::new();
    let mut output_order = HashMap::new();
    for (root_index, root) in state.roots.iter().enumerate() {
        let Some(root_id) = state.instances.root_id(root_index) else {
            continue;
        };
        for instance in state.instances.particles(root_index) {
            if !state
                .instances
                .model_surface_definitions
                .contains(&instance.definition)
                || !matches!(
                    runtime.file.particles[instance.definition].data,
                    AvfxParticleData::ModelSkin(_)
                )
                || instance
                    .client_model_skin
                    .is_some_and(|cache| cache.sem.is_none())
            {
                continue;
            }
            if let Some(revision) = instance.model_skin_numeric_revision {
                live_ids.insert(instance.id);
                if revision == 0 {
                    continue;
                }
                output_order.insert(instance.id, output_order.len());
                if let Some(cache) = packets.get(&instance.id) {
                    if cache.revision == revision {
                        active.extend(cache.packet);
                        continue;
                    }
                }
                revisions.insert(instance.id, revision);
            }
            active.push(staged_model_skin_instance(
                runtime, root.seed, root_id, &instance,
            ));
        }
    }
    if active.iter().any(|instance| {
        (runtime.model_skin_host.is_none() || revisions.contains_key(&instance.instance_id))
            && matches!(
                &runtime.file.particles[instance.particle_index].data,
                AvfxParticleData::ModelSkin(data) if data.fresnel_type & 3 == 3
            )
    }) {
        let mut basis_by_id = HashMap::new();
        state.visit_particles(runtime, |ctx, item, definition, particle| {
            let AvfxParticleData::ModelSkin(data) = &definition.data else {
                return;
            };
            if data.fresnel_type & 3 != 3
                || (runtime.model_skin_host.is_some() && !revisions.contains_key(&particle.id))
            {
                return;
            }
            let ages = ctx.curve_ages();
            let transform = particle_draw_transform_at(ctx, item, definition, ages);
            let facing_mode = definition.rotation_direction_base;
            let scale = if matches!(
                facing_mode,
                crate::parser::rotation_direction_base::MOVE_DIRECTION
                    | crate::parser::rotation_direction_base::MOVE_DIRECTION_BILLBOARD
            ) {
                particle_coordinate_scale_at(ctx, definition, ages)
            } else {
                transform.scale
            };
            let local = rotation_scale_basis(transform.orientation, scale);
            let basis = if matches!(
                facing_mode,
                crate::parser::rotation_direction_base::MOVE_DIRECTION
                    | crate::parser::rotation_direction_base::MOVE_DIRECTION_BILLBOARD
            ) {
                let (parent, _) = super::influence_transform(item, ctx);
                let facing_parent = ctx.motion.drawing_parent(parent.linear);
                let movement = ctx.motion.drawing_direction(parent.linear);
                if !valid_model_skin_movement(movement) {
                    return;
                }
                if facing_mode == crate::parser::rotation_direction_base::MOVE_DIRECTION {
                    let Some(facing) = model_skin_movement_basis(movement, facing_parent) else {
                        return;
                    };
                    ModelSkinDirectionBasis::Fixed(basis_mul(facing, local))
                } else {
                    ModelSkinDirectionBasis::Camera {
                        mode: facing_mode,
                        position: transform.position,
                        movement_direction: movement,
                        parent_y: facing_parent[1],
                        parent_z: facing_parent[2],
                        local,
                        tree_old_linear: None,
                    }
                }
            } else if facing_mode == crate::parser::rotation_direction_base::TREE_BILLBOARD {
                ModelSkinDirectionBasis::Camera {
                    mode: facing_mode,
                    position: transform.position,
                    movement_direction: [0.0; 3],
                    parent_y: [0.0; 3],
                    parent_z: [0.0; 3],
                    local: super::VFX_IDENTITY_BASIS,
                    tree_old_linear: Some(basis_mul(transform.parent_basis, local)),
                }
            } else if matches!(
                facing_mode,
                crate::parser::rotation_direction_base::BILLBOARD_AXIS_Y
                    | crate::parser::rotation_direction_base::SCREEN_BILLBOARD
                    | crate::parser::rotation_direction_base::CAMERA_BILLBOARD
                    | crate::parser::rotation_direction_base::CAMERA_BILLBOARD_AXIS_Y
            ) {
                ModelSkinDirectionBasis::Camera {
                    mode: facing_mode,
                    position: transform.position,
                    movement_direction: [0.0; 3],
                    parent_y: [0.0; 3],
                    parent_z: [0.0; 3],
                    local: basis_mul(transform.parent_basis, local),
                    tree_old_linear: None,
                }
            } else {
                ModelSkinDirectionBasis::Fixed(basis_mul(transform.parent_basis, local))
            };
            basis_by_id.insert(particle.id, basis);
        });
        active.retain_mut(|instance| {
            let AvfxParticleData::ModelSkin(data) =
                &runtime.file.particles[instance.particle_index].data
            else {
                return false;
            };
            if data.fresnel_type & 3 != 3
                || (runtime.model_skin_host.is_some()
                    && !revisions.contains_key(&instance.instance_id))
            {
                return true;
            }
            let Some(basis) = basis_by_id.get(&instance.instance_id) else {
                return false;
            };
            match *basis {
                ModelSkinDirectionBasis::Fixed(linear) => {
                    let axis = instance.aura_fresnel;
                    let Some(direction) = normalize_model_skin_axis(basis_transform(
                        linear,
                        [axis[0], axis[1], axis[2]],
                    )) else {
                        return false;
                    };
                    instance.aura_fresnel[..3].copy_from_slice(&direction);
                }
                ModelSkinDirectionBasis::Camera {
                    mode,
                    position,
                    movement_direction,
                    parent_y,
                    parent_z,
                    local,
                    tree_old_linear,
                } => {
                    let axis = instance.aura_fresnel;
                    let local_axis = basis_transform(local, [axis[0], axis[1], axis[2]]);
                    if !local_axis.iter().all(|value| value.is_finite()) {
                        return false;
                    }
                    instance.aura_camera_facing = Some(VfxModelSkinCameraFacing {
                        mode,
                        position,
                        movement_direction,
                        parent_y,
                        parent_z,
                        local_axis,
                        tree_old_linear,
                    });
                }
            }
            true
        });
    }
    let packet_indexes = active
        .iter()
        .enumerate()
        .map(|(index, packet)| (packet.instance_id, index))
        .collect::<HashMap<_, _>>();
    for (id, revision) in revisions {
        let previous = packets.get(&id).and_then(|cache| cache.packet);
        let next = packet_indexes.get(&id).map(|&index| {
            let packet = &mut active[index];
            if let (Some(next), Some(old)) = (
                packet.aura_registered_target_slots,
                previous.and_then(|previous| previous.aura_registered_target_slots),
            ) {
                packet.aura_registered_target_slots = Some(next | old);
            }
            *packet
        });
        let packet = next.or(previous);
        if next.is_none() {
            active.extend(previous);
        }
        packets.insert(id, ModelSkinPacketCache { revision, packet });
    }
    packets.retain(|id, _| live_ids.contains(id));
    if runtime.model_skin_host.is_some() {
        active.sort_by_key(|packet| {
            output_order
                .get(&packet.instance_id)
                .copied()
                .unwrap_or(usize::MAX)
        });
    }
    active
}

// Client 0x1403cd4f0 retries the RBDT=3 direction basis with -parent Z.
fn model_skin_movement_basis(direction: [f32; 3], parent: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    model_skin_direction_basis(direction, [parent[1], parent[2].map(|value| -value)])
}

fn model_skin_camera_basis(view_dir: [f32; 3]) -> Option<[[f32; 3]; 3]> {
    if !valid_model_skin_movement(view_dir) {
        return None;
    }
    let view = normalize_model_skin_axis(view_dir)?;
    let right = super::cross([0.0, 1.0, 0.0], view);
    let right = if right.iter().map(|value| value * value).sum::<f32>() < 1.0e-8 {
        [1.0, 0.0, 0.0]
    } else {
        normalize_model_skin_axis(right)?
    };
    Some([right, super::cross(view, right), view])
}

fn model_skin_camera_basis_from_up(
    view_dir: [f32; 3],
    camera_up: [f32; 3],
) -> Option<[[f32; 3]; 3]> {
    if !valid_model_skin_movement(view_dir) {
        return None;
    }
    let view = normalize_model_skin_axis(view_dir)?;
    let right = super::cross(camera_up, view);
    let length_squared = right.iter().map(|value| value * value).sum::<f32>();
    if length_squared < 1.0e-8 || !length_squared.is_finite() {
        return None;
    }
    let right = right.map(|value| value / length_squared.sqrt());
    Some([right, super::cross(view, right), view])
}

fn model_skin_tree_basis(ray: [f32; 3], old_y: [f32; 3]) -> Option<[[f32; 3]; 3]> {
    let unit = |axis: [f32; 3]| {
        let length_squared = axis.iter().map(|value| value * value).sum::<f32>();
        (length_squared > 0.0 && length_squared.is_finite())
            .then(|| axis.map(|value| value / length_squared.sqrt()))
    };
    let y = unit(old_y)?;
    let x = unit(super::cross(ray, old_y))?;
    let z = unit(super::cross(x, old_y))?;
    Some([x, y, z])
}

fn valid_model_skin_movement(direction: [f32; 3]) -> bool {
    let length_squared = direction.iter().map(|value| value * value).sum::<f32>();
    length_squared >= 1.0e-4 && length_squared.is_finite()
}

fn normalize_model_skin_axis(mut direction: [f32; 3]) -> Option<[f32; 3]> {
    if !direction.iter().all(|value| value.is_finite()) {
        return None;
    }
    // Preserve the preview's collapsed-axis policy. The client itself writes
    // NaN for zero length; do not claim this compatibility branch is exact.
    if direction.iter().any(|value| *value != 0.0) {
        direction = super::model_skin_numeric::normalize_axis(direction);
    }
    Some(direction)
}

fn model_skin_direction_basis<const N: usize>(
    direction: [f32; 3],
    ups: [[f32; 3]; N],
) -> Option<[[f32; 3]; 3]> {
    let dot = |left: [f32; 3], right: [f32; 3]| -> f32 {
        left.into_iter().zip(right).map(|(a, b)| a * b).sum()
    };
    if !valid_model_skin_movement(direction) {
        return None;
    }
    let length_squared = dot(direction, direction);
    let forward = direction.map(|value| value / length_squared.sqrt());
    for up in ups {
        let up_length_squared = dot(up, up);
        if up_length_squared <= 0.0 || !up_length_squared.is_finite() {
            continue;
        }
        let up = up.map(|value| value / up_length_squared.sqrt());
        if dot(up, forward).abs() > 0.99 {
            continue;
        }
        let right = super::cross(up, forward);
        let right_length_squared = dot(right, right);
        if right_length_squared <= 0.0 || !right_length_squared.is_finite() {
            continue;
        }
        let right = right.map(|value| value / right_length_squared.sqrt());
        return Some([right, super::cross(forward, right), forward]);
    }
    None
}

fn staged_model_skin_instance(
    runtime: &VfxRuntime,
    root_seed: u64,
    root_id: u64,
    particle: &trace::ParticleView,
) -> VfxModelSkinInstance {
    let owner_seed = if particle.emitter_id == root_id {
        root_seed
    } else {
        particle.emitter_id
    };
    let parent_color = particle
        .parent_color
        .map_or(ParentColor::None, ParentColor::Initial);
    let seed =
        SplitMix64::seeded(owner_seed, particle.item_index as u64, particle.id, 0x5054).next_u64();
    let mut color = particle.model_skin_numeric_color.unwrap_or(particle.color);
    if particle.client_model_skin.is_none() {
        color = parent_color.apply(color, particle.curve_age);
    }
    let revised = runtime.revised_color();
    for axis in 0..3 {
        color[axis] *= revised[axis];
    }
    let AvfxParticleData::ModelSkin(data) = &runtime.file.particles[particle.definition].data
    else {
        unreachable!("admitted ModelSkin definition has ModelSkin Data")
    };
    // ColB/ColE/FrRt are cached by +f0, which +e8 prewarm does not call.
    let ages = CurveAges {
        local: particle.render_curve_age,
        total: particle.render_curve_total_age,
    };
    let combine = |data_color: [f32; 4]| {
        [
            color[0] * data_color[0],
            color[1] * data_color[1],
            color[2] * data_color[2],
            data_color[3],
        ]
    };
    let fresnel_type = data.fresnel_type & 3;
    let color_begin = if let Some(cache) = particle.client_model_skin {
        cache.begin
    } else if fresnel_type == 0 {
        [1.0; 4]
    } else {
        color_curve_seeded_at(&data.color_begin, ages, seed ^ 0xF2B0)
    };
    let color_end = if let Some(cache) = particle.client_model_skin {
        cache.end
    } else if fresnel_type == 0 {
        [1.0; 4]
    } else {
        color_curve_seeded_at(&data.color_end, ages, seed ^ 0xF2E0)
    };
    let aura_fresnel = if fresnel_type == 0 {
        particle
            .client_model_skin
            .map_or([1.0; 4], |cache| cache.begin)
    } else {
        let exponent = particle
            .client_model_skin
            .and_then(|cache| cache.fresnel)
            .unwrap_or_else(|| {
                curve_value_seeded_at(
                    &data.fresnel_curve,
                    &data.fresnel_curve_random,
                    CurveAges {
                        local: particle.age,
                        total: particle.total_age,
                    },
                    0.0,
                    seed ^ 0xF2C0,
                )
            });
        let axis = if matches!(fresnel_type, 2 | 3) {
            super::model_skin_numeric::fresnel_axis(
                fresnel_type,
                particle.client_model_skin.map_or_else(
                    || super::eval3_seeded_at(&data.fresnel_rotation, ages, 0.0, seed ^ 0xF207),
                    |cache| cache.rotation,
                ),
                runtime
                    .client_binder_random
                    .as_ref()
                    .map(|(_, _, mode)| *mode),
            )
        } else {
            [0.0; 3]
        };
        [axis[0], axis[1], axis[2], exponent]
    };
    let current_ages = CurveAges {
        local: particle.age,
        total: particle.total_age,
    };
    let uv_density = particle
        .client_model_skin
        .and_then(|cache| cache.uv_density)
        .unwrap_or_else(|| {
            super::eval3_seeded_at(&data.uv_point_density, current_ages, 0.0, seed ^ 0x55DD)
        })
        .map(|value| value.max(0.0));
    let definition = &runtime.file.particles[particle.definition];
    let textures = [
        definition.texture_color2.as_ref(),
        definition.texture_color3.as_ref(),
    ];
    let distortion = definition
        .texture_distortion
        .as_ref()
        .filter(|td| td.enabled);
    // 140271e00 initializes all three unused texture transforms to identity.
    // An enabled layer with a missing/invalid UvSt remains a separate fallback.
    let mut aura_texture_uv = [[[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0]]; 3];
    for (slot, texture) in textures.into_iter().enumerate() {
        if let Some(texture) = texture.filter(|texture| texture.enabled) {
            aura_texture_uv[slot] =
                model_skin_uv_rows(runtime, particle, texture.uv_set_index, current_ages, seed);
        }
    }
    if let Some(distortion) = distortion {
        aura_texture_uv[2] = model_skin_uv_rows(
            runtime,
            particle,
            distortion.uv_set_index,
            current_ages,
            seed,
        );
    }
    let tc2 = textures[0].filter(|texture| texture.enabled);
    let tc3 = textures[1].filter(|texture| texture.enabled);
    let (aura_color_combine, color_min) = tc3.map_or(([0.0; 4], 0.0), |texture| {
        aura_combine_mode(texture.calculate_color & 7)
    });
    let (aura_material_combine, material_min) = aura_combine_mode(definition.draw_mode & 15);
    let distortion_target = |texture: Option<&crate::parser::AvfxParticleTexture>| {
        let index = texture.map_or(0, |texture| texture.uv_set_index & 7);
        distortion.map_or(0.0, |td| {
            usize::try_from(index)
                .ok()
                .and_then(|index| td.target_uv.get(index))
                .map_or(index as f32, |enabled| f32::from(*enabled))
        })
    };
    VfxModelSkinInstance {
        aura_creation_order: particle.model_skin_creation_serial,
        aura_registered_target_slots: particle.model_skin_numeric_targets,
        aura_target_selector: particle.model_skin_selector,
        particle_index: particle.definition,
        instance_id: particle.id,
        color,
        aura_color_begin: combine(color_begin),
        aura_color_end: combine(color_end),
        aura_fresnel,
        aura_camera_facing: None,
        aura_fresnel_selector: f32::from(matches!(fresnel_type, 0 | 1)),
        aura_sem: particle
            .client_model_skin
            .and_then(|cache| cache.sem)
            .unwrap_or_else(|| {
                curve_value_seeded_at(
                    &data.sem,
                    &data.sem_random,
                    current_ages,
                    0.0,
                    seed ^ 0x5E00,
                )
            }),
        aura_eem: particle
            .client_model_skin
            .and_then(|cache| cache.eem)
            .unwrap_or_else(|| {
                curve_value_seeded_at(
                    &data.eem,
                    &data.eem_random,
                    current_ages,
                    0.0,
                    seed ^ 0xEE00,
                )
            }),
        aura_distortion_power: distortion.map_or(0.0, |td| {
            td.power
                .value_at(current_ages.local, current_ages.total, 0.0)
        }),
        aura_texture_uv,
        aura_color_combine,
        aura_material_combine,
        aura_combine_extras: [
            color_min,
            material_min,
            distortion_target(tc2),
            distortion_target(tc3),
        ],
        aura_texture_controls: [
            u32::from(tc2.is_some_and(|texture| texture.color_to_alpha)),
            u32::from(tc3.is_some_and(|texture| texture.color_to_alpha)),
            tc3.map_or(0, |texture| (texture.calculate_alpha & 3) as u32),
        ],
        aura_tc2_alpha_enabled: f32::from(
            tc2.is_some_and(|texture| texture.calculate_alpha & 3 != 3),
        ),
        aura_tc2_color_enabled: f32::from(
            tc2.is_some_and(|texture| texture.calculate_color & 7 != 5),
        ),
        aura_uv_point_density: [
            uv_density[0],
            uv_density[1],
            uv_density[2],
            f32::from(uv_density.iter().any(|value| *value > 0.0)),
        ],
        aura_color_mix: (data.cm & 1) as f32,
        age: particle.age,
        total_age: particle.total_age,
        curve_age: particle.curve_age,
        curve_total_age: particle.curve_total_age,
        render_curve_age: particle.render_curve_age,
        render_curve_total_age: particle.render_curve_total_age,
    }
}

#[derive(Clone)]
struct Root {
    prepare_order: usize,
    scheduler_index: Option<usize>,
    index: usize,
    life: f32,
    start: f32,
    child_birth_age: Option<f32>,
    base: EmitterBase,
    direction: [f32; 3],
    seed: u64,
    point_spring: Option<PointSpringState>,
    point_binder: Option<PointRootState>,
    linear_binder: Option<LinearRootState>,
    spline_binder: Option<SplineRootState>,
    camera_binder: Option<CameraRootState>,
    /// Timeline Item has not yet called its Binder factory. No target query,
    /// clock, listener cache or child exists before the authored start.
    pending_binder: Option<usize>,
    /// Selected ordinal and delay from the Timeline Item Point factory.
    point_birth: Option<super::point_factory::PointTargetBirth>,
    /// Ordered endpoints selected by the Timeline Item Linear factory.
    linear_birth: Option<super::point_factory::LinearTargetBirth>,
    /// Shared Timeline-owner Point and Item index. Each Item owns its own
    /// emitter/Binder, while the outer Point and Timeline clocks occur once.
    timeline_parent: Option<(usize, usize)>,
    timeline_dispatched: bool,
    unlinked: bool,
    document_source: bool,
    history: Vec<RootTransformSample>,
}

#[derive(Clone)]
struct LinearRootState {
    binder_index: usize,
    curves: Option<super::VfxClientDualBinderCurveState>,
    target_indices: [i32; 2],
    instance: VfxLinearBinderInstance,
    prepared_input: Option<usize>,
}

#[derive(Clone)]
struct SplineRootState {
    binder_index: usize,
    target_indices: [i32; 2],
    instance: super::VfxSplineBinderInstance,
    curves: Option<super::VfxClientDualBinderCurveState>,
    prepared_input: Option<usize>,
}

#[derive(Clone)]
struct PointRootState {
    binder_index: usize,
    target_index: i32,
    instance: VfxPointBinderInstance,
    curves: Option<super::binder_curves::VfxClientPointBinderCurveState>,
    prepared_input: Option<usize>,
}

#[derive(Clone)]
struct CameraRootState {
    binder_index: usize,
    first_distance: Option<super::VfxClientScalarCurveState>,
    instance: super::VfxCameraBinderInstance,
    prepared_input: Option<usize>,
}

#[derive(Clone)]
struct TimelineRootState {
    prepare_order: usize,
    templates: Vec<Root>,
    clip_templates: HashMap<usize, ClipAction>,
    effectors: Vec<(usize, f32, f32)>,
    clips: Vec<ClipState>,
    children: Vec<TimelineChild>,
    scheduler_identity: (i32, i32),
    parent_disables_loop: bool,
    definition: AvfxTimeline,
    scheduler_index: Option<usize>,
    binder_index: Option<usize>,
    constructed: bool,
    ended: bool,
    retired_empty_before_time: bool,
    start: f32,
    point: Option<PointRootState>,
    point_birth: Option<super::point_factory::PointTargetBirth>,
    linear: Option<LinearRootState>,
    spline: Option<SplineRootState>,
    camera: Option<CameraRootState>,
    linear_birth: Option<super::point_factory::LinearTargetBirth>,
    direction: [f32; 3],
    child: Option<VfxTimelineLifecycle>,
    base: EmitterBase,
    prepared_input: Option<usize>,
}

impl TimelineRootState {
    fn sync_child_count(&mut self) {
        if let Some(child) = &mut self.child {
            child.set_registered_children((self.children.len() + self.effectors.len()) as u16);
        }
    }

    fn binder_lifecycle(&self) -> Option<&VfxBinderLifecycle> {
        self.point
            .as_ref()
            .map(|p| &p.instance.lifecycle)
            .or_else(|| self.linear.as_ref().map(|p| &p.instance.lifecycle))
            .or_else(|| self.spline.as_ref().map(|p| &p.instance.lifecycle))
            .or_else(|| self.camera.as_ref().map(|p| &p.instance.lifecycle))
    }

    fn binder_lifecycle_mut(&mut self) -> Option<&mut VfxBinderLifecycle> {
        if let Some(p) = &mut self.point {
            Some(&mut p.instance.lifecycle)
        } else if let Some(p) = &mut self.linear {
            Some(&mut p.instance.lifecycle)
        } else if let Some(p) = &mut self.spline {
            Some(&mut p.instance.lifecycle)
        } else {
            self.camera.as_mut().map(|p| &mut p.instance.lifecycle)
        }
    }

    fn new(
        runtime: &VfxRuntime,
        definition: &AvfxTimeline,
        binder_index: Option<usize>,
        scheduler_index: Option<usize>,
        start: f32,
        prepare_order: usize,
        parent_disables_loop: bool,
    ) -> Result<Self, String> {
        let mut parent = Self::new_pending(
            runtime,
            definition,
            binder_index,
            scheduler_index,
            start,
            prepare_order,
            parent_disables_loop,
        )?;
        if start == 0.0 {
            parent.construct(runtime, 0.0)?;
        }
        Ok(parent)
    }

    fn new_pending(
        _runtime: &VfxRuntime,
        definition: &AvfxTimeline,
        binder_index: Option<usize>,
        scheduler_index: Option<usize>,
        start: f32,
        prepare_order: usize,
        parent_disables_loop: bool,
    ) -> Result<Self, String> {
        Ok(Self {
            prepare_order,
            templates: Vec::new(),
            clip_templates: HashMap::new(),
            effectors: Vec::new(),
            clips: Vec::new(),
            children: Vec::new(),
            scheduler_identity: (-1, -1),
            parent_disables_loop,
            definition: definition.clone(),
            scheduler_index,
            binder_index,
            constructed: false,
            ended: false,
            retired_empty_before_time: false,
            start,
            point: None,
            point_birth: None,
            linear: None,
            spline: None,
            camera: None,
            linear_birth: None,
            direction: [0.0; 3],
            child: None,
            base: EmitterBase::root([0.0; 3]),
            prepared_input: None,
        })
    }

    fn construct(&mut self, runtime: &VfxRuntime, age: f32) -> Result<(), String> {
        self.constructed = true;
        let Some(binder_index) = self.binder_index else {
            self.base = runtime.bind_base(-1);
            self.child = Some(
                VfxTimelineLifecycle::new(
                    &self.definition,
                    age,
                    VfxTimelineLifecycle::scheduler_child_life(&self.definition),
                    self.parent_disables_loop,
                )
                .map_err(str::to_owned)?,
            );
            if self.parent_disables_loop {
                self.child.as_mut().unwrap().unlock_loop_point();
            }
            return Ok(());
        };
        let binder = &runtime.file.binders[binder_index];
        if binder.binder_type == 3 {
            let (birth, first_distance) = runtime
                .camera_binder_construction(binder_index, age, true)
                .ok_or("staged playback: missing Camera Timeline sources")?;
            self.base = camera_base(birth.state, binder);
            self.child = Some(
                VfxTimelineLifecycle::new(
                    &self.definition,
                    birth.clock.local_age,
                    VfxTimelineLifecycle::scheduler_child_life(&self.definition),
                    self.parent_disables_loop,
                )
                .map_err(str::to_owned)?,
            );
            self.camera = Some(CameraRootState {
                first_distance,
                binder_index,
                instance: birth.into_instance(1),
                prepared_input: None,
            });
            if self.parent_disables_loop {
                self.camera
                    .as_mut()
                    .unwrap()
                    .instance
                    .lifecycle
                    .unlock_loop_point();
                self.child.as_mut().unwrap().unlock_loop_point();
            }
            return Ok(());
        }
        if matches!(binder.binder_type, 1 | 4) {
            let plan = self
                .linear_birth
                .unwrap_or(super::point_factory::LinearTargetBirth {
                    target_indices: [-1, -1],
                    delay: 0.0,
                });
            let (birth, curves) = runtime
                .linear_binder_construction_for_targets(binder, Some(binder_index), age, plan)
                .ok_or("staged playback: unsupported Timeline Linear construction")?;
            let direction = birth.initialization.and_then(|i| i.child_direction);
            if let Some(direction) = direction {
                self.direction = direction;
                self.child = Some(
                    VfxTimelineLifecycle::new(
                        &self.definition,
                        birth.clock.local_age,
                        VfxTimelineLifecycle::scheduler_child_life(&self.definition),
                        self.parent_disables_loop,
                    )
                    .map_err(str::to_owned)?,
                );
            }
            self.base = linear_base(birth.state, binder);
            self.linear = Some(LinearRootState {
                curves,
                binder_index,
                target_indices: plan.target_indices,
                instance: birth.into_instance(u16::from(direction.is_some())),
                prepared_input: None,
            });
            if self.parent_disables_loop {
                self.linear
                    .as_mut()
                    .unwrap()
                    .instance
                    .lifecycle
                    .unlock_loop_point();
                if let Some(child) = &mut self.child {
                    child.unlock_loop_point();
                }
            }
            return Ok(());
        }
        if binder.binder_type == 2 {
            let plan = self
                .linear_birth
                .unwrap_or(super::point_factory::LinearTargetBirth {
                    target_indices: [-1, -1],
                    delay: 0.0,
                });
            let (birth, curves) = runtime
                .local_spline_binder_construction_for_targets(binder_index, age, plan)
                .ok_or("staged playback: unsupported Timeline Spline construction")?;
            let direction = birth.initialization.and_then(|i| i.child_direction);
            if let Some(direction) = direction {
                self.direction = direction;
                self.child = Some(
                    VfxTimelineLifecycle::new(
                        &self.definition,
                        birth.clock.local_age,
                        VfxTimelineLifecycle::scheduler_child_life(&self.definition),
                        self.parent_disables_loop,
                    )
                    .map_err(str::to_owned)?,
                );
            }
            self.base = linear_base(birth.state.common, binder);
            self.spline = Some(SplineRootState {
                binder_index,
                curves,
                target_indices: plan.target_indices,
                instance: birth.into_instance(
                    u16::from(direction.is_some()),
                    runtime.client_binder_random.as_ref().unwrap().2,
                ),
                prepared_input: None,
            });
            if self.parent_disables_loop {
                self.spline
                    .as_mut()
                    .unwrap()
                    .instance
                    .lifecycle
                    .unlock_loop_point();
                if let Some(child) = &mut self.child {
                    child.unlock_loop_point();
                }
            }
            return Ok(());
        }
        let point_birth = self
            .point_birth
            .unwrap_or(super::point_factory::PointTargetBirth {
                target_index: -1,
                delay: binder.properties_start.as_ref().unwrap().generate_delay as i16 as f32,
            });
        let (birth, curves) = runtime
            .point_binder_construction_for_target(binder, age, point_birth, Some(binder_index))
            .ok_or("staged playback: unsupported Timeline Point construction")?;
        let ready = birth
            .initialization
            .is_some_and(|value| value.child_ready());
        if ready {
            // Scheduler supplies a derived Timeline life; authored Binder Life
            // remains the outer Point's independent clock.
            self.child = Some(
                VfxTimelineLifecycle::new(
                    &self.definition,
                    birth.clock.local_age,
                    VfxTimelineLifecycle::scheduler_child_life(&self.definition),
                    self.parent_disables_loop,
                )
                .map_err(str::to_owned)?,
            );
        }
        self.base = point_base(birth.state, &runtime.file.binders[binder_index]);
        self.point = Some(PointRootState {
            binder_index,
            target_index: point_birth.target_index,
            curves,
            instance: birth.into_instance(u16::from(ready)),
            prepared_input: None,
        });
        if self.parent_disables_loop {
            self.point
                .as_mut()
                .unwrap()
                .instance
                .lifecycle
                .unlock_loop_point();
            if let Some(child) = &mut self.child {
                child.unlock_loop_point();
            }
        }
        Ok(())
    }

    fn prepare(
        &mut self,
        runtime: &VfxRuntime,
        input_end: f32,
        input_update: usize,
    ) -> Result<Option<super::timeline::VfxTimelineDispatchCursor>, String> {
        if self.prepared_input == Some(input_update) {
            return Ok(None);
        }
        self.prepared_input = Some(input_update);
        if !self.constructed {
            if self.ended {
                // This pending Scheduler factory has no registered object.
                return Ok(None);
            }
            if input_end < self.start {
                return Ok(None);
            }
            self.construct(runtime, input_end - self.start)?;
        }
        let definition = &self.definition;
        let child = &mut self.child;
        let parent_disables_loop = self.parent_disables_loop;
        if let Some(point) = &mut self.point {
            let had_child = child.is_some();
            point.prepare_child(
                runtime,
                &mut self.base,
                input_update,
                u16::from(child.is_some()),
                |_, clock| {
                    if child.is_some() {
                        return Err("staged playback: duplicate Timeline child".into());
                    }
                    *child = Some(
                        VfxTimelineLifecycle::new(
                            definition,
                            clock.local_age,
                            VfxTimelineLifecycle::scheduler_child_life(definition),
                            parent_disables_loop,
                        )
                        .map_err(str::to_owned)?,
                    );
                    if parent_disables_loop {
                        child.as_mut().unwrap().unlock_loop_point();
                    }
                    Ok(())
                },
            )?;
            if !had_child {
                if let Some(child) = child {
                    // Original Point +f8 constructs the Timeline then calls
                    // Common Attach (3c1864). Copy only the immediate child's
                    // fade after +08, before its Item dispatch this input.
                    child.inherit_fade_after_attach(
                        point.instance.lifecycle.raw_flags(),
                        point.instance.lifecycle.numeric,
                    );
                }
            }
        } else if let Some(linear) = &mut self.linear {
            let had_child = child.is_some();
            linear.prepare_child(
                runtime,
                &mut self.base,
                input_update,
                u16::from(child.is_some()),
                |initialization, clock| {
                    if child.is_some() {
                        return Err("staged playback: duplicate Timeline child".into());
                    }
                    self.direction = initialization.child_direction.unwrap();
                    *child = Some(
                        VfxTimelineLifecycle::new(
                            definition,
                            clock.local_age,
                            VfxTimelineLifecycle::scheduler_child_life(definition),
                            parent_disables_loop,
                        )
                        .map_err(str::to_owned)?,
                    );
                    if parent_disables_loop {
                        child.as_mut().unwrap().unlock_loop_point();
                    }
                    Ok(())
                },
            )?;
            if !had_child {
                if let Some(child) = child {
                    child.inherit_fade_after_attach(
                        linear.instance.lifecycle.raw_flags(),
                        linear.instance.lifecycle.numeric,
                    );
                }
            }
        } else if let Some(spline) = &mut self.spline {
            let had_child = child.is_some();
            spline.prepare_child(
                runtime,
                &mut self.base,
                input_update,
                u16::from(child.is_some()),
                |initialization, clock| {
                    if child.is_some() {
                        return Err("staged playback: duplicate Timeline child".into());
                    }
                    self.direction = initialization.child_direction.unwrap();
                    *child = Some(
                        VfxTimelineLifecycle::new(
                            definition,
                            clock.local_age,
                            VfxTimelineLifecycle::scheduler_child_life(definition),
                            parent_disables_loop,
                        )
                        .map_err(str::to_owned)?,
                    );
                    if parent_disables_loop {
                        child.as_mut().unwrap().unlock_loop_point();
                    }
                    Ok(())
                },
            )?;
            if !had_child {
                if let Some(child) = child {
                    child.inherit_fade_after_attach(
                        spline.instance.lifecycle.raw_flags(),
                        spline.instance.lifecycle.numeric,
                    );
                }
            }
        } else if let Some(camera) = &mut self.camera {
            camera.prepare(
                runtime,
                &mut self.base,
                input_update,
                u16::from(child.is_some()),
            )?;
        } else {
            // Scheduler-root Timeline getters forward its current source. Its
            // copied constructor matrix does not replace those getters.
            self.base = runtime.bind_base(-1);
        }
        // Timeline getters forward to Point's current source, including while
        // the retired Point remains registered for a live child Timeline.
        Ok(child
            .as_ref()
            .and_then(VfxTimelineLifecycle::begin_dispatch))
    }
}

fn point_base(state: VfxPointBinderState, binder: &AvfxBinder) -> EmitterBase {
    EmitterBase {
        position: state.matrix.position,
        orientation: [0.0, 0.0, 0.0, 1.0],
        rotation_z: 0.0,
        scale: state.scale,
        linear: state.matrix.basis,
        auxiliary_matrix: state.auxiliary_matrix,
        connected_points: None,
        binder_target: Some(-1),
        depth_offset_multiplier: state.depth_offset_multiplier(binder),
    }
}

fn linear_base(state: super::VfxLinearBinderState, binder: &AvfxBinder) -> EmitterBase {
    EmitterBase {
        position: state.matrix.position,
        orientation: [0.0, 0.0, 0.0, 1.0],
        rotation_z: 0.0,
        scale: state.scale,
        linear: state.matrix.basis,
        auxiliary_matrix: state.auxiliary_matrix,
        connected_points: Some([state.start_property_world, state.matrix.position]),
        binder_target: Some(-1),
        depth_offset_multiplier: state.depth_offset_multiplier(binder),
    }
}

fn camera_base(state: super::VfxCameraBinderState, binder: &AvfxBinder) -> EmitterBase {
    EmitterBase {
        position: state.primary.position,
        orientation: [0.0, 0.0, 0.0, 1.0],
        rotation_z: 0.0,
        scale: state.scale,
        linear: state.primary.basis,
        auxiliary_matrix: state.auxiliary,
        connected_points: None,
        binder_target: Some(-1),
        depth_offset_multiplier: state.depth_offset_multiplier(binder),
    }
}

fn advance_owned_root(
    runtime: &VfxRuntime,
    frames: f32,
    input_end: f32,
    input_update: usize,
    root: &mut Root,
    index: usize,
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    if root.unlinked {
        return Ok(());
    }
    let retired_binder = root
        .binder_lifecycle()
        .is_some_and(|lifecycle| lifecycle.retired());
    if retired_binder && preparation.registered_children(index) == 0 {
        root.unlinked = true;
        return Ok(());
    }
    if root.pending_binder.is_none() {
        if root.document_source {
            root.base = runtime.bind_base(-1);
        } else if let Some(lifecycle) = root.binder_lifecycle_mut() {
            lifecycle.advance_time(frames);
        } else if root.timeline_parent.is_none() {
            if let Some(spring) = &mut root.point_spring {
                spring.advance(runtime, &mut root.base, frames)?;
            }
        }
        if root.binder_lifecycle().is_none() && root.timeline_parent.is_none() {
            if let Some(last) = root
                .history
                .last_mut()
                .filter(|last| last.base == root.base)
            {
                last.frame = input_end;
            } else {
                if root.history.len() == 16_384 {
                    return Err("staged playback: root transform history limit".into());
                }
                root.history.push(RootTransformSample {
                    frame: input_end,
                    input_update,
                    base: root.base,
                });
            }
        }
    }
    preparation.set_particle_birth_root(index, root.particle_birth_root());
    preparation.advance_root(index, frames)?;
    let registered = preparation.registered_children(index);
    if let Some(lifecycle) = root.binder_lifecycle_mut() {
        lifecycle.set_registered_children(registered)
    }
    if root.timeline_dispatched && root.binder_lifecycle().is_none() && registered == 0 {
        root.unlinked = true;
    }
    Ok(())
}

fn scheduler_registered_children(parents: &[TimelineRootState], group: usize) -> usize {
    parents
        .iter()
        .filter(|parent| {
            parent.scheduler_index == Some(group)
                && parent.constructed
                && (parent.child.is_some()
                    || (parent.binder_lifecycle().is_some() && !parent.retired_empty_before_time))
        })
        .count()
}

fn advance_owned_tree(
    runtime: &VfxRuntime,
    frames: f32,
    input_end: f32,
    input_update: usize,
    roots: &mut [Root],
    parents: &mut [TimelineRootState],
    order: &[(usize, usize, bool, usize)],
    schedulers: &mut [super::scheduler_ordinary::SchedulerOrdinaryState],
    document_ended: &mut bool,
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    if schedulers.is_empty() {
        return advance_owned_group(
            runtime,
            frames,
            input_end,
            input_update,
            roots,
            parents,
            order,
            schedulers,
            document_ended,
            preparation,
        );
    }
    for group in 0..schedulers.len() {
        if !schedulers[group].linked {
            continue;
        }
        let count = scheduler_registered_children(parents, group);
        schedulers[group].set_registered_children(count);
        // Common Document Time tests the actual child pointer before calling
        // Scheduler Time. Pending factories/mask do not retain empty storage.
        if schedulers[group].retired() && count == 0 {
            schedulers[group].linked = false;
            for parent in parents
                .iter_mut()
                .filter(|p| p.scheduler_index == Some(group) && !p.constructed)
            {
                parent.ended = true;
            }
            continue;
        }
        schedulers[group].advance_time(frames)?;
        let group_order = order
            .iter()
            .copied()
            .filter(|entry| entry.0 == group)
            .collect::<Vec<_>>();
        advance_owned_group(
            runtime,
            frames,
            input_end,
            input_update,
            roots,
            parents,
            &group_order,
            schedulers,
            document_ended,
            preparation,
        )?;
        schedulers[group].set_registered_children(scheduler_registered_children(parents, group));
    }
    Ok(())
}

fn advance_owned_group(
    runtime: &VfxRuntime,
    frames: f32,
    input_end: f32,
    input_update: usize,
    roots: &mut [Root],
    parents: &mut [TimelineRootState],
    order: &[(usize, usize, bool, usize)],
    schedulers: &mut [super::scheduler_ordinary::SchedulerOrdinaryState],
    document_ended: &mut bool,
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    for &(_, _, shared, index) in order {
        preparation.charge_work()?;
        if !shared {
            advance_owned_root(
                runtime,
                frames,
                input_end,
                input_update,
                &mut roots[index],
                index,
                preparation,
            )?;
            continue;
        }
        parents[index].retired_empty_before_time = parents[index].child.is_none()
            && parents[index]
                .binder_lifecycle()
                .is_some_and(|life| life.retired());
        if parents[index].retired_empty_before_time {
            continue;
        }
        if let Some(lifecycle) = parents[index].binder_lifecycle_mut() {
            lifecycle.advance_time(frames)
        }
        if parents[index]
            .child
            .is_some_and(|child| child.retired() && child.registered_children() == 0)
        {
            parents[index].child = None;
        }
        if let Some(child) = &mut parents[index].child {
            child.advance_time(frames).map_err(str::to_owned)?;
        }
        if parents[index].child.is_some() {
            for child in parents[index].children.clone() {
                match child {
                    TimelineChild::Root(root) => advance_owned_root(
                        runtime,
                        frames,
                        input_end,
                        input_update,
                        &mut roots[root],
                        root,
                        preparation,
                    )?,
                    TimelineChild::Clip(clip) => {
                        if parents[index].clips[clip].lifecycle.retired() {
                            parents[index].clips[clip].attached = false;
                        } else if let Some(write) =
                            parents[index].clips[clip].lifecycle.begin_time(frames)
                        {
                            if write.retired && parents[index].clips[clip].end_document_on_retire {
                                *document_ended = true;
                                end_document_tree(roots, parents, schedulers, preparation)?;
                            }
                            parents[index].clips[clip].lifecycle.finish_time(write);
                        }
                    }
                }
            }
            let clips = &parents[index].clips;
            let children = parents[index]
                .children
                .iter()
                .copied()
                .filter(|child| match *child {
                    TimelineChild::Root(index) => !roots[index].unlinked,
                    TimelineChild::Clip(index) => clips[index].attached,
                })
                .collect::<Vec<_>>();
            let parent = &mut parents[index];
            parent.children = children;
            parent
                .effectors
                .retain(|&(_, born, life)| life < 0. || input_end - born <= life);
            parent.sync_child_count();
        }
        let binder_children = u16::from(parents[index].child.is_some());
        if let Some(lifecycle) = parents[index].binder_lifecycle_mut() {
            lifecycle.set_registered_children(binder_children);
        }
    }
    Ok(())
}

fn refresh_owned_root(
    root: &mut Root,
    index: usize,
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    if root.unlinked {
        return Ok(());
    }
    if let Some(lifecycle) = root.binder_lifecycle_mut() {
        lifecycle.refresh_numeric()
    }
    preparation.set_particle_birth_root(index, root.particle_birth_root());
    preparation.refresh_root_numeric(index)
}

fn refresh_owned_tree(
    roots: &mut [Root],
    parents: &mut [TimelineRootState],
    order: &[(usize, usize, bool, usize)],
    document_ended: &mut bool,
    schedulers: &mut [super::scheduler_ordinary::SchedulerOrdinaryState],
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    if schedulers.is_empty() {
        return refresh_owned_group(
            roots,
            parents,
            order,
            document_ended,
            schedulers,
            preparation,
        );
    }
    for group in 0..schedulers.len() {
        if !schedulers[group].linked {
            continue;
        }
        schedulers[group].refresh_numeric();
        let group_order = order
            .iter()
            .copied()
            .filter(|entry| entry.0 == group)
            .collect::<Vec<_>>();
        refresh_owned_group(
            roots,
            parents,
            &group_order,
            document_ended,
            schedulers,
            preparation,
        )?;
    }
    Ok(())
}

fn refresh_owned_group(
    roots: &mut [Root],
    parents: &mut [TimelineRootState],
    order: &[(usize, usize, bool, usize)],
    document_ended: &mut bool,
    schedulers: &mut [super::scheduler_ordinary::SchedulerOrdinaryState],
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    for &(_, _, shared, index) in order {
        preparation.charge_work()?;
        if !shared {
            refresh_owned_root(&mut roots[index], index, preparation)?;
            continue;
        }
        if let Some(lifecycle) = parents[index].binder_lifecycle_mut() {
            lifecycle.refresh_numeric()
        }
        if let Some(child) = &mut parents[index].child {
            child.refresh_numeric()
        }
        if parents[index].child.is_some() {
            for child in parents[index].children.clone() {
                match child {
                    TimelineChild::Root(index) => {
                        refresh_owned_root(&mut roots[index], index, preparation)?
                    }
                    TimelineChild::Clip(clip) => {
                        if let Some(write) = parents[index].clips[clip].lifecycle.begin_numeric() {
                            if write.retire && parents[index].clips[clip].end_document_on_retire {
                                *document_ended = true;
                                end_document_tree(roots, parents, schedulers, preparation)?;
                            }
                            parents[index].clips[clip]
                                .lifecycle
                                .numeric
                                .finish_refresh(write);
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn inherit_clip_fade(parent: &mut TimelineRootState, index: usize) {
    if let Some(owner) = parent.child {
        parent.clips[index]
            .lifecycle
            .inherit_fade_after_attach(owner.raw_flags(), owner.numeric);
        if owner.raw_flags() & 0x0080_0000 != 0 {
            parent.clips[index].lifecycle.unlock_loop_point();
        }
    }
}

fn configure_owned_root_fade(
    root: &mut Root,
    index: usize,
    duration: i32,
    mode: u32,
    flag: bool,
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    if root.unlinked {
        return Ok(());
    }
    if let Some(lifecycle) = root.binder_lifecycle_mut() {
        lifecycle.configure_fade(duration, mode, flag);
    }
    preparation.configure_root_fade(index, duration, mode, flag)
}

fn configure_scheduler_fade_tree(
    file: &AvfxFile,
    state: &mut StagedPlayback,
    group: usize,
    duration: i32,
    mode: u32,
    flag: bool,
) -> Result<(), String> {
    let roots = &mut state.roots;
    let parents = &mut state.timeline_parents;
    let scheduler = &mut state.scheduler_ordinary[group];
    state.instances.control_roots(file, |preparation| {
        preparation.charge_work()?;
        scheduler.configure_fade(duration, mode, flag);
        let mut order = roots
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                r.timeline_parent.is_none() && r.scheduler_index == Some(group) && !r.unlinked
            })
            .map(|(i, r)| (r.prepare_order, false, i))
            .chain(
                parents
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        p.scheduler_index == Some(group)
                            && p.constructed
                            && (p.child.is_some()
                                || (p.binder_lifecycle().is_some() && !p.retired_empty_before_time))
                    })
                    .map(|(i, p)| (p.prepare_order, true, i)),
            )
            .collect::<Vec<_>>();
        order.sort_by_key(|e| e.0);
        for (_, shared, index) in order {
            preparation.charge_work()?;
            if !shared {
                configure_owned_root_fade(
                    &mut roots[index],
                    index,
                    duration,
                    mode,
                    flag,
                    preparation,
                )?;
                continue;
            }
            let parent = &mut parents[index];
            if let Some(lifecycle) = parent.binder_lifecycle_mut() {
                lifecycle.configure_fade(duration, mode, flag);
            }
            if let Some(child) = &mut parent.child {
                child.configure_fade(duration, mode, flag);
                for item in parent.children.iter().copied() {
                    preparation.charge_work()?;
                    match item {
                        TimelineChild::Root(root) => configure_owned_root_fade(
                            &mut roots[root],
                            root,
                            duration,
                            mode,
                            flag,
                            preparation,
                        )?,
                        TimelineChild::Clip(clip) => {
                            if parent.clips[clip].attached {
                                parent.clips[clip]
                                    .lifecycle
                                    .configure_fade(duration, mode, flag);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    })
}

fn configure_fade_targets(
    scheduler: usize,
    control: FadeControl,
    roots: &mut [Root],
    parents: &mut [TimelineRootState],
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    for target in control.targets.into_iter().flatten() {
        for parent in parents.iter_mut() {
            if parent.scheduler_index != Some(scheduler)
                || !target
                    .matches_identity(parent.scheduler_identity.0, parent.scheduler_identity.1)
            {
                continue;
            }
            let Some(timeline) = &mut parent.child else {
                continue;
            };
            timeline.configure_fade(control.duration, control.mode, control.flag);
            preparation.charge_work()?;
            for child in parent.children.iter().copied() {
                match child {
                    TimelineChild::Clip(index) => parent.clips[index].lifecycle.configure_fade(
                        control.duration,
                        control.mode,
                        control.flag,
                    ),
                    TimelineChild::Root(index) => {
                        if let Some(lifecycle) = roots[index].binder_lifecycle_mut() {
                            lifecycle.configure_fade(control.duration, control.mode, control.flag);
                        }
                        preparation.configure_root_fade(
                            index,
                            control.duration,
                            control.mode,
                            control.flag,
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn unlock_owned_root(
    root: &mut Root,
    index: usize,
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    if root.unlinked {
        return Ok(());
    }
    if let Some(lifecycle) = root.binder_lifecycle_mut() {
        if !lifecycle.unlock_loop_point() {
            return Ok(());
        }
    }
    preparation.unlock_root_loop(index)
}

fn unlock_owned_timeline(
    parent: &mut TimelineRootState,
    roots: &mut [Root],
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    let Some(timeline) = &mut parent.child else {
        return Ok(());
    };
    preparation.charge_work()?;
    if !timeline.unlock_loop_point() {
        return Ok(());
    }
    for child in parent.children.iter().copied() {
        match child {
            TimelineChild::Root(index) => unlock_owned_root(&mut roots[index], index, preparation)?,
            TimelineChild::Clip(index) => {
                parent.clips[index].lifecycle.unlock_loop_point();
            }
        }
    }
    Ok(())
}

fn unlock_scheduler_tree(
    scheduler: usize,
    all: bool,
    targets: [Option<AvfxTimelineClipTarget>; 3],
    unlocked: &mut HashSet<usize>,
    roots: &mut [Root],
    parents: &mut [TimelineRootState],
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    if all {
        if !unlocked.insert(scheduler) {
            return Ok(());
        }
        let mut order = parents
            .iter()
            .enumerate()
            .filter(|(_, p)| p.scheduler_index == Some(scheduler))
            .map(|(i, p)| (p.prepare_order, i))
            .collect::<Vec<_>>();
        order.sort_unstable();
        for (_, index) in order {
            let parent = &mut parents[index];
            parent.parent_disables_loop = true;
            if let Some(lifecycle) = parent.binder_lifecycle_mut() {
                if !lifecycle.unlock_loop_point() {
                    continue;
                }
            }
            unlock_owned_timeline(parent, roots, preparation)?;
        }
        for (index, root) in roots
            .iter_mut()
            .enumerate()
            .filter(|(_, r)| r.timeline_parent.is_none() && r.scheduler_index == Some(scheduler))
        {
            unlock_owned_root(root, index, preparation)?;
        }
    } else {
        for target in targets.into_iter().flatten() {
            for parent in parents.iter_mut().filter(|p| {
                p.scheduler_index == Some(scheduler)
                    && target.matches_identity(p.scheduler_identity.0, p.scheduler_identity.1)
            }) {
                unlock_owned_timeline(parent, roots, preparation)?;
            }
        }
    }
    Ok(())
}

fn end_owned_root(
    root: &mut Root,
    index: usize,
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    if root.unlinked {
        return Ok(());
    }
    if let Some(lifecycle) = root.binder_lifecycle_mut() {
        lifecycle.retire()
    }
    preparation.set_particle_birth_root(index, root.particle_birth_root());
    preparation.end_root(index)
}

fn end_document_tree(
    roots: &mut [Root],
    parents: &mut [TimelineRootState],
    schedulers: &mut [super::scheduler_ordinary::SchedulerOrdinaryState],
    preparation: &mut trace::RootPreparation,
) -> Result<(), String> {
    for scheduler in schedulers.iter_mut().filter(|s| s.linked) {
        scheduler.retire();
    }
    let mut order = roots
        .iter()
        .enumerate()
        .filter(|(_, root)| root.timeline_parent.is_none())
        .map(|(index, root)| {
            (
                root.scheduler_index.unwrap_or(0),
                root.prepare_order,
                false,
                index,
            )
        })
        .chain(parents.iter().enumerate().map(|(index, parent)| {
            (
                parent.scheduler_index.unwrap_or(0),
                parent.prepare_order,
                true,
                index,
            )
        }))
        .collect::<Vec<_>>();
    order.sort_by_key(|entry| (entry.0, entry.1));
    for (_, _, shared, index) in order {
        preparation.charge_work()?;
        if !shared {
            end_owned_root(&mut roots[index], index, preparation)?;
            continue;
        }
        let parent = &mut parents[index];
        parent.ended = true;
        parent.effectors.clear();
        if let Some(lifecycle) = parent.binder_lifecycle_mut() {
            lifecycle.retire()
        }
        if let Some(child) = &mut parent.child {
            child.retire()
        }
        for child in parent.children.iter().copied() {
            match child {
                TimelineChild::Root(index) => {
                    end_owned_root(&mut roots[index], index, preparation)?
                }
                TimelineChild::Clip(index) => {
                    // Every Clip +10 is no-op or requests this same recursive
                    // Document END. Retiring before continuing the in-progress
                    // walk folds the reentrant request without restarting clocks
                    // or skipping any registered child's retirement callback.
                    if parent.clips[index].attached {
                        parent.clips[index].lifecycle.retire()
                    }
                }
            }
        }
    }
    Ok(())
}

impl Root {
    // Only the Binder that creates this emitter supplies its target ordinal.
    fn binder_target_selector(&self) -> i32 {
        self.point_binder
            .as_ref()
            .map(|p| p.target_index)
            .or_else(|| self.linear_binder.as_ref().map(|p| p.target_indices[0]))
            .or_else(|| self.spline_binder.as_ref().map(|p| p.target_indices[0]))
            .or_else(|| self.point_birth.map(|p| p.target_index))
            .or_else(|| self.linear_birth.map(|p| p.target_indices[0]))
            .unwrap_or(-1)
    }

    fn particle_birth_root(&self) -> ParticleBirthRoot {
        ParticleBirthRoot {
            model_skin_selector: self.binder_target_selector(),
            base: self.base,
            history: self.history.clone(),
            direction: self.direction,
            seed: self.seed,
        }
    }

    fn binder_lifecycle(&self) -> Option<&VfxBinderLifecycle> {
        self.point_binder
            .as_ref()
            .map(|v| &v.instance.lifecycle)
            .or_else(|| self.linear_binder.as_ref().map(|v| &v.instance.lifecycle))
            .or_else(|| self.spline_binder.as_ref().map(|v| &v.instance.lifecycle))
            .or_else(|| self.camera_binder.as_ref().map(|v| &v.instance.lifecycle))
    }

    fn binder_lifecycle_mut(&mut self) -> Option<&mut VfxBinderLifecycle> {
        if let Some(v) = &mut self.point_binder {
            Some(&mut v.instance.lifecycle)
        } else if let Some(v) = &mut self.linear_binder {
            Some(&mut v.instance.lifecycle)
        } else if let Some(v) = &mut self.spline_binder {
            Some(&mut v.instance.lifecycle)
        } else {
            self.camera_binder
                .as_mut()
                .map(|v| &mut v.instance.lifecycle)
        }
    }
    fn prepare_after_time(
        &mut self,
        runtime: &VfxRuntime,
        input_end: f32,
        input_update: usize,
        root_index: usize,
        preparation: &mut trace::RootPreparation,
    ) -> Result<(), String> {
        let had_child = preparation.registered_children(root_index) != 0;
        if !self.activate_binder(runtime, input_end, root_index, preparation)? {
            return Ok(());
        }
        if let Some(camera) = &mut self.camera_binder {
            camera.prepare(
                runtime,
                &mut self.base,
                input_update,
                preparation.registered_children(root_index),
            )?;
        } else if let Some(linear) = &mut self.linear_binder {
            linear.prepare(
                runtime,
                &mut self.base,
                input_update,
                root_index,
                preparation,
                &mut self.direction,
            )?;
        } else if let Some(spline) = &mut self.spline_binder {
            spline.prepare(
                runtime,
                &mut self.base,
                input_update,
                root_index,
                preparation,
                &mut self.direction,
            )?;
        } else if let Some(point) = &mut self.point_binder {
            point.prepare(
                runtime,
                &mut self.base,
                input_update,
                root_index,
                preparation,
                &mut self.direction,
            )?;
        } else if self.timeline_parent.is_none() {
            return Ok(());
        }
        if !had_child && preparation.registered_children(root_index) != 0 {
            let lifecycle = self.binder_lifecycle().copied();
            if let Some(lifecycle) = lifecycle {
                preparation.inherit_root_after_attach(
                    root_index,
                    lifecycle.raw_flags(),
                    lifecycle.numeric,
                )?;
            }
        }
        if let Some(last) = self
            .history
            .last_mut()
            .filter(|last| last.base == self.base)
        {
            last.frame = input_end;
        } else {
            if self.history.len() == 16_384 {
                return Err("staged playback: root transform history limit".into());
            }
            self.history.push(RootTransformSample {
                frame: input_end,
                input_update,
                base: self.base,
            });
        }
        Ok(())
    }

    fn activate_binder(
        &mut self,
        runtime: &VfxRuntime,
        input_end: f32,
        root_index: usize,
        preparation: &mut trace::RootPreparation,
    ) -> Result<bool, String> {
        let Some(index) = self.pending_binder else {
            return Ok(true);
        };
        if input_end < self.start {
            return Ok(false);
        }
        // 3bce60 computes Timeline age - StTm and 3bd3f0 passes that
        // overshoot to the Point/Linear emitter-owner constructor.
        let age = input_end - self.start;
        self.construct_binder(runtime, index, age, input_end, root_index, preparation)?;
        Ok(true)
    }

    fn construct_binder(
        &mut self,
        runtime: &VfxRuntime,
        index: usize,
        age: f32,
        input_end: f32,
        root_index: usize,
        preparation: &mut trace::RootPreparation,
    ) -> Result<(), String> {
        let binder = &runtime.file.binders[index];
        if binder.binder_type == 3 {
            let (birth, first_distance) = runtime
                .camera_binder_construction(index, age, false)
                .ok_or("staged playback: missing Camera Item sources")?;
            self.base = camera_base(birth.state, binder);
            self.direction = [0.0; 3];
            self.history.push(RootTransformSample {
                frame: input_end,
                input_update: preparation.input_update(),
                base: self.base,
            });
            preparation.set_particle_birth_root(root_index, self.particle_birth_root());
            preparation.create_child_with_cache(root_index, birth.clock.local_age, true)?;
            self.camera_binder = Some(CameraRootState {
                first_distance,
                binder_index: index,
                instance: birth.into_instance(1),
                prepared_input: None,
            });
        } else if binder.binder_type == 0 {
            let plan = self
                .point_birth
                .unwrap_or(super::point_factory::PointTargetBirth {
                    target_index: -1,
                    delay: binder
                        .properties_start
                        .as_ref()
                        .map_or(0.0, |p| p.generate_delay as i16 as f32),
                });
            let (birth, curves) = runtime
                .point_binder_construction_for_target(binder, age, plan, Some(index))
                .ok_or("staged playback: unsupported scheduled Point")?;
            let ready = birth
                .initialization
                .is_some_and(|value| value.child_ready());
            if ready {
                self.direction = birth.initialization.unwrap().child_direction().unwrap();
                self.base = point_base(birth.state, binder);
                self.history.push(RootTransformSample {
                    frame: input_end,
                    input_update: preparation.input_update(),
                    base: self.base,
                });
                preparation.set_particle_birth_root(root_index, self.particle_birth_root());
                preparation.create_child_with_cache(root_index, birth.clock.local_age, true)?;
            }
            self.point_binder = Some(PointRootState {
                binder_index: index,
                target_index: plan.target_index,
                curves,
                instance: birth.into_instance(u16::from(ready)),
                prepared_input: None,
            });
        } else if binder.binder_type == 2 {
            let plan = self
                .linear_birth
                .unwrap_or(super::point_factory::LinearTargetBirth {
                    target_indices: [-1, -1],
                    delay: 0.0,
                });
            let (birth, curves) = runtime
                .local_spline_binder_construction_for_targets(index, age, plan)
                .ok_or("staged playback: unsupported scheduled Spline")?;
            let direction = birth.initialization.and_then(|value| value.child_direction);
            if let Some(direction) = direction {
                self.direction = direction;
                let state = birth.state.common;
                self.base = linear_base(state, binder);
                self.history.push(RootTransformSample {
                    frame: input_end,
                    input_update: preparation.input_update(),
                    base: self.base,
                });
                preparation.set_particle_birth_root(root_index, self.particle_birth_root());
                preparation.create_child_with_cache(root_index, birth.clock.local_age, true)?;
            }
            self.spline_binder = Some(SplineRootState {
                binder_index: index,
                curves,
                target_indices: plan.target_indices,
                instance: birth.into_instance(
                    u16::from(direction.is_some()),
                    runtime.client_binder_random.as_ref().unwrap().2,
                ),
                prepared_input: None,
            });
        } else {
            let plan = self
                .linear_birth
                .unwrap_or(super::point_factory::LinearTargetBirth {
                    target_indices: [-1, -1],
                    delay: 0.0,
                });
            let (birth, curves) = runtime
                .linear_binder_construction_for_targets(binder, Some(index), age, plan)
                .ok_or("staged playback: unsupported scheduled Linear")?;
            let direction = birth.initialization.and_then(|value| value.child_direction);
            if let Some(direction) = direction {
                self.direction = direction;
                let state = birth.state;
                self.base = linear_base(state, binder);
                self.history.push(RootTransformSample {
                    frame: input_end,
                    input_update: preparation.input_update(),
                    base: self.base,
                });
                preparation.set_particle_birth_root(root_index, self.particle_birth_root());
                preparation.create_child_with_cache(root_index, birth.clock.local_age, true)?;
            }
            self.linear_binder = Some(LinearRootState {
                curves,
                binder_index: index,
                target_indices: plan.target_indices,
                instance: birth.into_instance(u16::from(direction.is_some())),
                prepared_input: None,
            });
        }
        self.pending_binder = None;
        Ok(())
    }
}

impl CameraRootState {
    fn prepare(
        &mut self,
        runtime: &VfxRuntime,
        base: &mut EmitterBase,
        input_update: usize,
        registered_children: u16,
    ) -> Result<(), String> {
        if self.prepared_input == Some(input_update) {
            return Ok(());
        }
        self.prepared_input = Some(input_update);
        self.instance
            .lifecycle
            .set_registered_children(registered_children);
        let index = self.binder_index;
        let binder = &runtime.file.binders[index];
        let frame = runtime
            .camera_binder_frame(self.instance.lifecycle.clock.local_age)
            .ok_or("staged playback: missing Camera input")?;
        let mut bad_distance = false;
        self.instance.prepare_self(
            binder,
            frame,
            |age, total| {
                runtime
                    .camera_binder_distance(index, age, total, self.first_distance)
                    .unwrap_or_else(|| {
                        bad_distance = true;
                        0.0
                    })
            },
            |scale, vfx, depth| runtime.camera_binder_query(index, scale, vfx, depth),
        );
        *base = camera_base(self.instance.state, binder);
        if bad_distance
            || !base
                .position
                .into_iter()
                .chain(base.scale)
                .chain(base.linear.into_iter().flatten())
                .chain(base.auxiliary_matrix.basis.into_iter().flatten())
                .chain(base.auxiliary_matrix.position)
                .chain([base.depth_offset_multiplier])
                .all(f32::is_finite)
        {
            return Err("staged playback: invalid Camera curve or resulting transform".into());
        }
        Ok(())
    }
}

impl PointRootState {
    fn prepare(
        &mut self,
        runtime: &VfxRuntime,
        base: &mut EmitterBase,
        input_update: usize,
        root_index: usize,
        preparation: &mut trace::RootPreparation,
        direction: &mut [f32; 3],
    ) -> Result<(), String> {
        self.prepare_child(
            runtime,
            base,
            input_update,
            preparation.registered_children(root_index),
            |initialization, clock| {
                preparation.create_child(root_index, clock.local_age)?;
                *direction = initialization
                    .child_direction()
                    .expect("successful Point birth");
                Ok(())
            },
        )
    }

    fn prepare_child(
        &mut self,
        runtime: &VfxRuntime,
        base: &mut EmitterBase,
        input_update: usize,
        registered_children: u16,
        mut attach: impl FnMut(
            super::VfxPointBinderInitialization,
            super::VfxBinderBirthClock,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.prepared_input == Some(input_update) {
            return Ok(());
        }
        self.prepared_input = Some(input_update);
        self.instance
            .lifecycle
            .set_registered_children(registered_children);
        let mut factory_error = None;
        let binder = &runtime.file.binders[self.binder_index];
        self.instance.prepare_self(
            binder,
            VfxPointBinderFrame {
                age: self.instance.lifecycle.clock.local_age,
                query_deadline: VfxPointBinderFrame::authored_query_deadline(binder),
                camera_position: runtime.camera_position.unwrap_or([0.0; 3]),
                camera: runtime.binder_camera,
                document_scale: runtime.document_scale(),
                self_target: self.target_index < 0,
                root_revision: runtime.file.global.ags_enabled.then(|| {
                    VfxBinderMatrix::root_revision(
                        runtime.file.global.revised_rotation,
                        runtime.document_scale(),
                        runtime.file.global.revised_position,
                    )
                }),
            },
            || {
                runtime.resolved_point_target(
                    binder
                        .properties_start
                        .as_ref()
                        .expect("validated Point properties"),
                    binder.following_target_orientation,
                    self.target_index,
                )
            },
            |scale| runtime.point_listener_scale(self.target_index, scale),
            |age, total| match self.curves {
                Some(state) => {
                    runtime.evaluate_point_curves(self.binder_index, state, [age, total])
                }
                None => {
                    local_point_binder_curves(binder, age, total).expect("validated Point curves")
                }
            },
            |_, initialization, clock| match attach(initialization, clock) {
                Ok(()) => true,
                Err(error) => {
                    factory_error = Some(error);
                    false
                }
            },
        );
        if let Some(error) = factory_error {
            return Err(error);
        }
        *base = point_base(self.instance.state, binder);
        Ok(())
    }
}

impl LinearRootState {
    fn prepare(
        &mut self,
        runtime: &VfxRuntime,
        base: &mut EmitterBase,
        input_update: usize,
        root_index: usize,
        preparation: &mut trace::RootPreparation,
        direction: &mut [f32; 3],
    ) -> Result<(), String> {
        self.prepare_child(
            runtime,
            base,
            input_update,
            preparation.registered_children(root_index),
            |initialization, clock| {
                *direction = initialization.child_direction.unwrap();
                preparation.create_child(root_index, clock.local_age)
            },
        )
    }

    fn prepare_child(
        &mut self,
        runtime: &VfxRuntime,
        base: &mut EmitterBase,
        input_update: usize,
        registered_children: u16,
        mut attach_child: impl FnMut(
            &super::VfxLinearBinderInitialization,
            super::VfxBinderBirthClock,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.prepared_input == Some(input_update) {
            return Ok(());
        }
        self.prepared_input = Some(input_update);
        self.instance
            .lifecycle
            .set_registered_children(registered_children);
        let mut factory_error = None;
        let binder = &runtime.file.binders[self.binder_index];
        runtime
            .staged_linear_binder_curves(binder, 0.0, 0.0)
            .ok_or("staged playback: unsupported persistent Linear")?;
        let endpoints = [
            binder.properties_start.as_ref().unwrap(),
            binder.properties_goal.as_ref().unwrap(),
        ];
        self.instance.prepare_self(
            binder,
            VfxLinearBinderFrame {
                age: self.instance.lifecycle.clock.local_age,
                query_deadlines: VfxLinearBinderFrame::authored_query_deadlines(binder),
                camera_position: runtime.camera_position.unwrap_or([0.0; 3]),
                camera: runtime.binder_camera,
                document_scale: runtime.document_scale(),
                self_targets: self.target_indices.map(|index| index < 0),
                root_ags: runtime.file.global.ags_enabled,
            },
            |endpoint| {
                runtime.resolved_point_target(
                    endpoints[endpoint],
                    binder.following_target_orientation,
                    self.target_indices[endpoint],
                )
            },
            |endpoint, value| runtime.point_listener_scale(self.target_indices[endpoint], value),
            |age, total| {
                runtime.evaluate_dual_binder_curves(self.binder_index, self.curves, age, total)
            },
            // A delayed initializer installs the authored revision at birth;
            // ordinary updates preserve the cache already installed there.
            if runtime.file.global.ags_enabled {
                VfxBinderMatrix::root_revision(
                    runtime.file.global.revised_rotation,
                    runtime.document_scale(),
                    runtime.file.global.revised_position,
                )
            } else {
                VfxBinderMatrix::IDENTITY
            },
            |_, initialization, clock| match attach_child(initialization, clock) {
                Ok(()) => true,
                Err(error) => {
                    factory_error = Some(error);
                    false
                }
            },
        );
        if let Some(error) = factory_error {
            return Err(error);
        }
        let state = self.instance.state;
        *base = linear_base(state, binder);
        Ok(())
    }
}

#[derive(Clone)]
struct LoopSchedule {
    root: Root,
    period: f32,
    next_start: f32,
    cycle: u64,
}

#[derive(Clone)]
struct PointSpringState {
    binder_index: usize,
    transform: VfxPointBinderState,
    offset: [f32; 3],
    age: f32,
}

impl PointSpringState {
    fn advance(
        &mut self,
        runtime: &VfxRuntime,
        base: &mut EmitterBase,
        frames: f32,
    ) -> Result<(), String> {
        let binder = &runtime.file.binders[self.binder_index];
        let spring = binder
            .data
            .as_ref()
            .and_then(|data| data.spring_strength.as_ref())
            .ok_or("staged playback: missing Point spring")?;
        self.age += frames;
        let factor = spring.value_at(self.age, self.age, 1.0);
        if !factor.is_finite() {
            return Err("staged playback: nonfinite Point spring".into());
        }
        // Resolve the admitted static ElementId target through the same cache
        // operation used by native Point updates. Missing targets are query
        // failures, not successful zero-origin refreshes. Dynamic providers
        // remain outside this admitted subset. CoUF is a signed word.
        let target = runtime
            .bind_points
            .iter()
            .find(|point| binder.bind_point_id >= 0 && point.id == binder.bind_point_id as u32)
            .map(|point| {
                VfxBinderTarget::from_matrix(
                    point.local_matrix(),
                    binder.following_target_orientation,
                )
            });
        self.transform.update_frame(
            binder,
            VfxPointBinderFrame {
                age: self.age,
                query_deadline: VfxPointBinderFrame::authored_query_deadline(binder),
                camera_position: runtime.camera_position.unwrap_or([0.0; 3]),
                camera: runtime.binder_camera,
                document_scale: runtime.document_scale(),
                root_revision: runtime
                    .file
                    .global
                    .ags_enabled
                    .then_some(base.auxiliary_matrix),
                self_target: true,
            },
            || target,
            |scale| {
                *scale = runtime.vfx_scale;
                true
            },
            factor,
            self.offset,
        );
        base.position = self.transform.matrix.position;
        base.linear = self.transform.matrix.basis;
        base.auxiliary_matrix = self.transform.auxiliary_matrix;
        base.scale = self.transform.scale;
        base.depth_offset_multiplier = self.transform.depth_offset_multiplier(binder);
        if !base
            .position
            .into_iter()
            .chain(base.linear.into_iter().flatten())
            .all(f32::is_finite)
        {
            return Err("staged playback: Point spring overflow".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimelineChild {
    Root(usize),
    Clip(usize),
}

#[derive(Clone)]
struct ClipState {
    lifecycle: super::VfxBinderLifecycle,
    attached: bool,
    end_document_on_retire: bool,
}

#[derive(Clone, Copy)]
enum ClipAction {
    Trigger(ClipEvent),
    ResetDocument,
    ResetItems([i32; 3]),
    End,
    Fade(FadeControl),
    Unlock {
        all: bool,
        targets: [Option<AvfxTimelineClipTarget>; 3],
    },
}

#[derive(Clone, Copy)]
struct FadeControl {
    duration: i32,
    targets: [Option<AvfxTimelineClipTarget>; 3],
    mode: u32,
    flag: bool,
    end_document_on_retire: bool,
}

#[derive(Clone, Copy)]
struct ClipEvent {
    due: f32,
    scheduler_index: usize,
    minimum_slot: usize,
    maximum_slot: usize,
    random: bool,
    seed: u64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ParticleCollisionFrame {
    pub previous: [f32; 3],
    pub contact: ParticleContact,
}

#[derive(Clone, Copy, Debug)]
pub(super) enum ParticleContact {
    Miss,
    Retire,
    Snap,
    Reflect([f32; 3]),
}

impl ParticleCollisionFrame {
    fn hit_position(self) -> Option<[f32; 3]> {
        matches!(
            self.contact,
            ParticleContact::Snap | ParticleContact::Reflect(_)
        )
        .then_some(self.previous)
    }
}

struct StagedPlayback {
    shared_events: bool,
    has_particle_collisions: bool,
    document_ended: bool,
    document_reset_pending: bool,
    document_generation: u64,
    scheduler_unlocked: HashSet<usize>,
    scheduler_ordinary: Vec<super::scheduler_ordinary::SchedulerOrdinaryState>,
    external_trigger_serial: u64,
    dissolve_observed: HashMap<(usize, i32), (u64, VfxDissolveInstance)>,
    model_skin_observed: HashMap<(usize, i32), VfxModelSkinInstance>,
    model_skin_packets: RefCell<HashMap<u64, ModelSkinPacketCache>>,
    roots: Vec<Root>,
    timeline_parents: Vec<TimelineRootState>,
    loops: Vec<LoopSchedule>,
    events: Vec<ClipEvent>,
    elapsed_frames: f32,
    instances: trace::Instances,
    simple_line_history: RefCell<HashMap<(u64, u64), SimpleLineDraw>>,
    draw_history_pending: Cell<bool>,
    texture_draw_pending: Cell<bool>,
    texture_draws: RefCell<HashMap<u64, super::particle_curves::VfxClientParticleTextureValues>>,
    powder_states: RefCell<HashMap<u64, super::powder::SpawnerState>>,
    polyline_history: RefCell<HashMap<u64, polyline::DrawHistory>>,
    model_number_state: RefCell<HashMap<u64, ModelNumberState>>,
    client_random: RefCell<ClientXorShift128>,
}

#[derive(Clone, Copy)]
struct ModelSkinPacketCache {
    revision: u64,
    packet: Option<VfxModelSkinInstance>,
}

#[derive(Clone, Copy)]
struct SimpleLineDraw {
    generation: u64,
    position: [f32; 3],
    delta: [f32; 3],
}

#[derive(Clone, Copy)]
struct ModelNumberState {
    value: i32,
    bucket: i32,
    random_base: i32,
}

/// Client PnDs, model selection and RTRG share the process TLS xorshift128.
/// This playback preserves their local draw order, but its deterministic seed
/// cannot reproduce calls made by other live client effects.
#[derive(Clone, Copy)]
struct ClientXorShift128 {
    state: [u32; 4],
}

impl ClientXorShift128 {
    fn seeded(seed: u64) -> Self {
        let mut source = SplitMix64::seeded(seed, 0, 0, 0x504e_4453);
        let mut state = std::array::from_fn(|_| source.next_u64() as u32);
        if state == [0; 4] {
            state[0] = 1;
        }
        Self { state }
    }

    fn next_u16(&mut self) -> u16 {
        let mut state = super::VfxClientRandomState::from_words(self.state);
        let draw = state.next_u16();
        self.state = state.words();
        draw
    }

    fn next_for_runtime(&mut self, runtime: &VfxRuntime) -> u16 {
        if runtime.client_binder_random.is_some() {
            runtime.next_client_binder_random_word()
        } else {
            self.next_u16()
        }
    }
}

impl SplineRootState {
    fn prepare(
        &mut self,
        runtime: &VfxRuntime,
        base: &mut EmitterBase,
        input_update: usize,
        root_index: usize,
        preparation: &mut trace::RootPreparation,
        direction: &mut [f32; 3],
    ) -> Result<(), String> {
        self.prepare_child(
            runtime,
            base,
            input_update,
            preparation.registered_children(root_index),
            |initialization, clock| {
                *direction = initialization.child_direction.unwrap();
                preparation.create_child(root_index, clock.local_age)
            },
        )
    }

    fn prepare_child(
        &mut self,
        runtime: &VfxRuntime,
        base: &mut EmitterBase,
        input_update: usize,
        registered_children: u16,
        mut attach_child: impl FnMut(
            &super::VfxLinearBinderInitialization,
            super::VfxBinderBirthClock,
        ) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.prepared_input == Some(input_update) {
            return Ok(());
        }
        self.prepared_input = Some(input_update);
        self.instance
            .lifecycle
            .set_registered_children(registered_children);
        let mut factory_error = None;
        let binder = &runtime.file.binders[self.binder_index];
        runtime
            .spline_binder_curves(binder, 0.0, 0.0)
            .ok_or("staged playback: unsupported persistent Spline")?;
        let endpoints = [
            binder.properties_start.as_ref().unwrap(),
            binder.properties_goal.as_ref().unwrap(),
        ];
        self.instance.prepare_self(
            binder,
            VfxLinearBinderFrame {
                age: self.instance.lifecycle.clock.local_age,
                query_deadlines: VfxLinearBinderFrame::authored_query_deadlines(binder),
                camera_position: runtime.camera_position.unwrap_or([0.0; 3]),
                camera: runtime.binder_camera,
                document_scale: runtime.document_scale(),
                self_targets: self.target_indices.map(|index| index < 0),
                root_ags: runtime.file.global.ags_enabled,
            },
            |endpoint| {
                runtime.resolved_point_target(
                    endpoints[endpoint],
                    binder.following_target_orientation,
                    self.target_indices[endpoint],
                )
            },
            |endpoint, value| runtime.point_listener_scale(self.target_indices[endpoint], value),
            || runtime.next_client_binder_random_word(),
            |age, total| {
                runtime.evaluate_dual_binder_curves(self.binder_index, self.curves, age, total)
            },
            // A delayed initializer installs the authored revision at birth;
            // ordinary updates preserve the cache already installed there.
            if runtime.file.global.ags_enabled {
                VfxBinderMatrix::root_revision(
                    runtime.file.global.revised_rotation,
                    runtime.document_scale(),
                    runtime.file.global.revised_position,
                )
            } else {
                VfxBinderMatrix::IDENTITY
            },
            |_, initialization, clock| match attach_child(initialization, clock) {
                Ok(()) => true,
                Err(error) => {
                    factory_error = Some(error);
                    false
                }
            },
        );
        if let Some(error) = factory_error {
            return Err(error);
        }
        let state = self.instance.state.common;
        *base = linear_base(state, binder);
        Ok(())
    }
}

fn staged_model_index(
    runtime: &VfxRuntime,
    definition: &AvfxParticle,
    draw_ages: CurveAges,
    state: &mut ModelNumberState,
    random: &mut ClientXorShift128,
) -> i32 {
    let AvfxParticleData::Model {
        model_number_random_interval,
        model_indexes,
        ..
    } = &definition.data
    else {
        unreachable!("staged_model_index requires a Model particle")
    };
    // Original 3ee523 returns before MNRi for an empty MdNo pool.
    if model_indexes.is_empty() {
        return -1;
    }
    if *model_number_random_interval <= 0 {
        return super::model_index_from_value(
            definition,
            super::model_particle_value_with_base(definition, draw_ages, state.random_base),
        );
    }

    let bucket = super::cvttss2si(draw_ages.local) / *model_number_random_interval;
    if bucket != state.bucket {
        state.bucket = bucket;
        state.value = (((model_indexes.len() as u32 + 1)
            * u32::from(random.next_for_runtime(runtime)))
            >> 16) as i32;
    } else if state.value < 0 {
        state.value =
            super::model_particle_value_with_base(definition, draw_ages, state.random_base);
    }
    state.value = state.value.unsigned_abs() as i32;
    super::model_index_from_value(definition, state.value)
}

fn staged_injection(
    animation: &EmitterAnimation<'_>,
    item: &AvfxEmitterItem,
    instance: &trace::ParticleView,
    world: EmitterBase,
    direction: [f32; 3],
    seed: u64,
    models: &[crate::parser::VfxModelGeometry],
) -> Option<(InjectionMotion, ShapeBinding)> {
    staged_birth_injection(
        animation,
        item,
        &ParticleBirth {
            id: instance.id,
            item_index: instance.item_index,
            birth_draws: instance.birth_draws,
            shape_ordinal: instance.shape_ordinal,
            ages: CurveAges {
                local: instance.parent_curve_age,
                total: instance.parent_curve_total_age,
            },
            gravity: instance.parent_gravity_offset,
            path: instance.birth_path.clone(),
        },
        world,
        direction,
        seed,
        models,
    )
}

#[derive(Clone)]
pub(super) struct ParticleBirthRoot {
    pub(super) model_skin_selector: i32,
    base: EmitterBase,
    history: Vec<RootTransformSample>,
    direction: [f32; 3],
    seed: u64,
}

pub(super) struct ParticleBirth {
    pub id: u64,
    pub item_index: usize,
    pub birth_draws: Option<super::ShapeBirthDraws>,
    pub shape_ordinal: u64,
    pub ages: CurveAges,
    pub gravity: f32,
    pub path: std::sync::Arc<[trace::EmitterSnapshot]>,
}

fn visit_staged_particle<T>(
    file: &AvfxFile,
    base: EmitterBase,
    history: &[RootTransformSample],
    direction: [f32; 3],
    seed: u64,
    revised_color: [f32; 3],
    elapsed_frames: f32,
    particle: trace::ParticleView,
    visit: impl FnOnce(&SpawnContext<'_>, &AvfxEmitterItem, &AvfxParticle, &trace::ParticleView) -> T,
) -> Option<T> {
    let clock = InstanceClock::new(-1.0, 1.0, 0, 0);
    let definition = &file.particles[particle.definition];
    let particle_emitter = &file.emitters[particle.emitter_definition];
    let owner_seed = if particle.emitter_path.len() == 1 {
        seed
    } else {
        particle.emitter_id
    };
    let owner_animation = staged_emitter_animation_from_file(
        file,
        base,
        history,
        direction,
        seed,
        &particle.emitter_path,
    )?;
    let owner_clock = owner_animation.clock;
    let owner_ages = CurveAges {
        local: particle.emitter_curve_age,
        total: particle.emitter_curve_total_age,
    };
    let owner_components = EmitterComponents {
        emitter: particle_emitter,
        emitter_index: particle.emitter_definition,
        instance_seed: owner_seed,
        clock: owner_clock,
        parent: owner_animation.parent_components,
        parameter_values: owner_animation.parameter_values,
        creation_angle: owner_animation.creation_angle,
    };
    let owner_now = owner_animation.at_with_gravity_at(
        particle.emitter_curve_age,
        owner_ages,
        Some(particle.emitter_gravity_offset),
    );
    let item = &particle_emitter.particle_items[particle.item_index];
    let parent_birth_ages = CurveAges {
        local: particle.parent_curve_age,
        total: particle.parent_curve_total_age,
    };
    let birth_animation = staged_emitter_animation_from_file(
        file,
        base,
        history,
        direction,
        seed,
        &particle.birth_path,
    )?;
    let birth = birth_animation.at_with_gravity_at(
        particle.parent_curve_age,
        parent_birth_ages,
        Some(particle.parent_gravity_offset),
    );
    let world = birth.world();
    let parent_coord = coordinate_mode(item.parent_influence_coord);
    let inherited = match parent_coord {
        0 => ParentComponents::None,
        3 => ParentComponents::Initial(
            EmitterComponents {
                emitter: particle_emitter,
                emitter_index: particle.emitter_definition,
                instance_seed: owner_seed,
                clock: birth_animation.clock,
                parent: birth_animation.parent_components,
                parameter_values: birth_animation.parameter_values,
                creation_angle: birth_animation.creation_angle,
            }
            .at_ages(particle.parent_curve_age, parent_birth_ages),
        ),
        2 | 8 => ParentComponents::Initial(
            owner_components.at_ages(particle.emitter_curve_age, owner_ages),
        ),
        _ => {
            let value = owner_components.at_ages(particle.emitter_curve_age, owner_ages);
            ParentComponents::Initial(Components {
                scale: if item.influence_coord_scale {
                    value.scale
                } else {
                    [1.0; 3]
                },
                rotation: if item.influence_coord_rot {
                    value.rotation
                } else {
                    [0.0; 3]
                },
            })
        }
    };
    let parent_color = particle
        .parent_color
        .map_or(ParentColor::None, ParentColor::Initial);
    let (motion, shape_binding) = staged_injection(
        &birth_animation,
        item,
        &particle,
        world,
        owner_animation.direction,
        owner_seed,
        &file.models,
    )?;

    let ctx = SpawnContext {
        collision_position: particle
            .collision
            .and_then(ParticleCollisionFrame::hit_position),
        cached_textures: None,
        cached_xyz: particle.client_particle_xyz,
        client_injection: particle
            .client_injection
            .as_ref()
            .map(|cache| cache.displacement(motion.stored_velocity())),
        cached_color: Some(particle.color),
        parameter_values: particle.parameter_values,
        age: particle.curve_age,
        total_age: particle.curve_total_age,
        clock,
        gravity_offset: Some(particle.gravity_offset),
        motion,
        shape_binding,
        emitter: birth,
        emitter_now: owner_now,
        detached_parent: particle.detached_parent,
        binder_base: owner_animation.binder_base,
        emitter_animation: &owner_animation,
        root_transform_history: Some(RootTransformHistory {
            samples: history,
            sample_frame: elapsed_frames - (particle.age - particle.curve_age),
            current_base: base,
            file,
            path: &particle.emitter_path,
            direction,
            seed,
        }),
        spawn_loop_age: particle.parent_curve_age,
        parent_color,
        revised_color,
        parent_components: inherited,
        creation_angle: item
            .by_injection_angle
            .map(|angle| angle * f32::from(particle.injection_ordinal)),
        seed: SplitMix64::seeded(owner_seed, particle.item_index as u64, particle.id, 0x5054)
            .next_u64(),
        create_index: particle.id,
    };
    Some(visit(&ctx, item, definition, &particle))
}

fn swept_contact(
    world: &dyn super::VfxGroundRaycast,
    ctx: &SpawnContext<'_>,
    item: &AvfxEmitterItem,
    particle: &AvfxParticle,
    view: &trace::ParticleView,
) -> ParticleCollisionFrame {
    let response = particle.collision_mode();
    let mut current = *ctx;
    current.collision_position = None;
    let (parent, drift) = super::influence_transform(item, &current);
    let target = super::particle_position(&current, particle, current.age, parent.linear, drift);
    // 0x14215cd30 selects a transformed birth point for RBDT 3/7.
    // The other modes start with the common constructor's zero vector.
    let start = view.collision.map_or_else(
        || {
            if matches!(particle.rotation_direction_base as i8, 3 | 7) {
                current.motion.birth_position(current.emitter.world())
            } else {
                [0.0; 3]
            }
        },
        |frame| frame.previous,
    );
    let delta = std::array::from_fn::<_, 3, _>(|i| target[i] - start[i]);
    let length = (delta[1] * delta[1] + delta[0] * delta[0] + delta[2] * delta[2]).sqrt();
    let hit = (length > 0.001)
        .then(|| world.hit_segment(start, target))
        .flatten();
    let (previous, contact) = match (response, hit) {
        (0, Some(_)) => (target, ParticleContact::Retire),
        (1, Some(hit)) => (hit.position, ParticleContact::Reflect(hit.normal)),
        (2, Some(hit)) => (hit.position, ParticleContact::Snap),
        _ => (target, ParticleContact::Miss),
    };
    ParticleCollisionFrame { previous, contact }
}

impl ParticleBirthRoot {
    pub(super) fn prewarm_contact(
        &self,
        file: &AvfxFile,
        world: &dyn super::VfxGroundRaycast,
        particle: trace::ParticleView,
    ) -> Option<ParticleCollisionFrame> {
        visit_staged_particle(
            file,
            self.base,
            &self.history,
            self.direction,
            self.seed,
            [1.; 3],
            self.history.last().map_or(0., |sample| sample.frame),
            particle,
            |ctx, item, definition, view| swept_contact(world, ctx, item, definition, view),
        )
    }

    pub(super) fn emitter_injection(
        &self,
        file: &AvfxFile,
        path: &[trace::EmitterSnapshot],
    ) -> Option<super::motion::InjectionInput> {
        let animation = staged_emitter_animation_from_file(
            file,
            self.base,
            &self.history,
            self.direction,
            self.seed,
            path,
        )?;
        Some(animation.sampled_parent?.motion.client_input())
    }

    pub(super) fn emitter_world(
        &self,
        file: &AvfxFile,
        path: &[trace::EmitterSnapshot],
    ) -> Option<EmitterBase> {
        let owner = path.last()?;
        let animation = staged_emitter_animation_from_file(
            file,
            self.base,
            &self.history,
            self.direction,
            self.seed,
            path,
        )?;
        let ages = CurveAges {
            local: owner.curve_age,
            total: owner.curve_total_age,
        };
        Some(
            animation
                .at_with_gravity_at(ages.local, ages, Some(owner.gravity_offset))
                .world(),
        )
    }

    pub(super) fn injection(
        &self,
        file: &AvfxFile,
        birth: ParticleBirth,
    ) -> Option<super::motion::InjectionInput> {
        let mut path = birth.path.to_vec();
        let owner = path.last_mut()?;
        owner.curve_age = birth.ages.local;
        owner.curve_total_age = birth.ages.total;
        owner.gravity_offset = birth.gravity;
        let owner_definition = owner.definition;
        let owner_id = owner.id;
        let seed = if path.len() == 1 { self.seed } else { owner_id };
        let animation = staged_emitter_animation_from_file(
            file,
            self.base,
            &self.history,
            self.direction,
            self.seed,
            &path,
        )?;
        let world = animation
            .at_with_gravity_at(birth.ages.local, birth.ages, Some(birth.gravity))
            .world();
        let item = file
            .emitters
            .get(owner_definition)?
            .particle_items
            .get(birth.item_index)?;
        let (motion, _) = staged_birth_injection(
            &animation,
            item,
            &birth,
            world,
            animation.direction,
            seed,
            &file.models,
        )?;
        Some(motion.client_input())
    }
}

fn staged_birth_injection(
    animation: &EmitterAnimation<'_>,
    item: &AvfxEmitterItem,
    instance: &ParticleBirth,
    world: EmitterBase,
    root_direction: [f32; 3],
    root_seed: u64,
    models: &[crate::parser::VfxModelGeometry],
) -> Option<(InjectionMotion, ShapeBinding)> {
    let emitter_delta = instance.path.last()?.world_delta;
    if let Some(AvfxEmitterData::Cone(data)) = &animation.emitter.data {
        let mut random = SplitMix64::seeded(
            root_seed,
            instance.item_index as u64,
            instance.id,
            0x434F_4E45,
        );
        let (offset, direction, speed) = cone::sample(
            animation,
            data,
            instance.ages.local,
            instance.birth_draws,
            &mut random,
        );
        let position = world.transform_point(offset);
        let direction = super::motion::normalized(basis_transform(world.linear, direction));
        return Some((
            InjectionMotion::new(
                item,
                world,
                position,
                InjectionDirection::World(direction),
                direction.map(|value| value * speed),
                emitter_delta,
            ),
            ShapeBinding::Center,
        ));
    }
    if let Some(AvfxEmitterData::ConeModel(data)) = &animation.emitter.data {
        let mut random = SplitMix64::seeded(
            root_seed,
            instance.item_index as u64,
            instance.id,
            0x434D_4F44,
        );
        let (offset, direction, speed, binding) = cone_model::sample(
            animation,
            data,
            instance.ages.local,
            instance.shape_ordinal,
            instance.birth_draws,
            &mut random,
        )?;
        let position = world.transform_point(offset);
        let direction = super::motion::normalized(basis_transform(world.linear, direction));
        return Some((
            InjectionMotion::new(
                item,
                world,
                position,
                InjectionDirection::World(direction),
                direction.map(|value| value * speed),
                emitter_delta,
            ),
            binding,
        ));
    }
    if let Some(AvfxEmitterData::CylinderModel(data)) = &animation.emitter.data {
        let mut random = SplitMix64::seeded(
            root_seed,
            instance.item_index as u64,
            instance.id,
            0x4359_4C4D,
        );
        let (offset, direction, speed, binding) = cylinder_model::sample(
            animation,
            data,
            instance.ages.local,
            instance.shape_ordinal,
            instance.birth_draws,
            &mut random,
        )?;
        let position = world.transform_point(offset);
        let direction = super::motion::normalized(basis_transform(world.linear, direction));
        return Some((
            InjectionMotion::new(
                item,
                world,
                position,
                InjectionDirection::World(direction),
                direction.map(|value| value * speed),
                emitter_delta,
            ),
            binding,
        ));
    }
    if let Some(AvfxEmitterData::Model(data)) = &animation.emitter.data {
        let mut random = SplitMix64::seeded(
            root_seed,
            instance.item_index as u64,
            instance.id,
            0x4D4F_444C,
        );
        let Some(slot) = super::emitter_shape::model_slot(data, models.len()) else {
            return Some((
                InjectionMotion::new(
                    item,
                    world,
                    world.position,
                    InjectionDirection::World([0.0; 3]),
                    [0.0; 3],
                    emitter_delta,
                ),
                ShapeBinding::Center,
            ));
        };
        let geometry = &models[slot];
        let numbers = &geometry.emit_vertex_numbers;
        let count = u16::try_from(numbers.len()).ok()?;
        if count == 0 {
            return None;
        }
        let ordinal = if data.generate_method & 1 != 0 {
            (instance.shape_ordinal % u64::from(count)) as usize
        } else {
            let product = i32::from(count).wrapping_mul(i32::from(
                instance
                    .birth_draws
                    .map_or_else(|| random.next_u64() as u16, |draws| draws.coordinates[0]),
            ));
            usize::try_from(product / 65536).ok()?
        };
        let vertex = geometry
            .emit_vertices
            .get(numbers[ordinal] as u16 as usize)?;
        let ages = animation.clock.ages(instance.ages.local);
        let speed = if matches!(data.injection_speed_random.random_type & 7, 3..=5) {
            cone::curve_value_at_draw(
                &data.injection_speed,
                &data.injection_speed_random,
                ages,
                0,
                instance.birth_draws.and_then(|d| d.speed),
                &mut random,
            )
        } else {
            data.injection_speed.value_at(ages.local, ages.total, 0.0)
        };
        let rotation = animation.model_shape_rotation(instance.ages.local, &mut random);
        let (offset, direction, binding) = if data.generate_method & 2 == 0 {
            (
                [0.0; 3],
                quat_rotate(rotation, vertex.position),
                ShapeBinding::Center,
            )
        } else {
            let direction = if animation.emitter.any_direction {
                animation.model_injection_direction(instance.ages.local, &mut random)
            } else {
                vertex.normal
            };
            (
                quat_rotate(rotation, vertex.position),
                quat_rotate(rotation, direction),
                ShapeBinding::ModelVertex {
                    vertex: vertex.position,
                    random_seed: random.clone().next_u64(),
                },
            )
        };
        let position = world.transform_point(offset);
        let direction = super::motion::normalized(basis_transform(world.linear, direction));
        return Some((
            InjectionMotion::new(
                item,
                world,
                position,
                InjectionDirection::World(direction),
                direction.map(|value| value * speed),
                emitter_delta,
            ),
            binding,
        ));
    }
    let Some(AvfxEmitterData::SphereModel(data)) = &animation.emitter.data else {
        return Some((
            InjectionMotion::new(
                item,
                world,
                world.position,
                InjectionDirection::Inherited(root_direction),
                [0.0; 3],
                emitter_delta,
            ),
            ShapeBinding::Center,
        ));
    };
    let mut random = SplitMix64::seeded(
        root_seed,
        instance.item_index as u64,
        instance.id,
        0x5350_484D,
    );
    let (offset, direction, speed, binding) = sphere_model::sample(
        animation,
        data,
        instance.ages.local,
        instance.shape_ordinal,
        instance.birth_draws,
        &mut random,
    )?;
    let position = world.transform_point(offset);
    let direction = super::motion::normalized(basis_transform(world.linear, direction));
    Some((
        InjectionMotion::new(
            item,
            world,
            position,
            InjectionDirection::World(direction),
            direction.map(|value| value * speed),
            emitter_delta,
        ),
        binding,
    ))
}

fn next_prepare_order(roots: &[Root], parents: &[TimelineRootState]) -> usize {
    roots
        .iter()
        .map(|root| root.prepare_order)
        .chain(parents.iter().map(|parent| parent.prepare_order))
        .max()
        .map_or(0, |order| order + 1)
}

/// Expand only at the original factory boundary, using the current list count.
/// Pending definitions carry no target objects and perform no queries.
fn construct_scheduler_definition(
    runtime: &VfxRuntime,
    template: &TimelineRootState,
    age: f32,
) -> Result<Vec<TimelineRootState>, String> {
    let births = if let Some(index) = template.binder_index {
        let binder = &runtime.file.binders[index];
        let count = runtime
            .binder_target_objects
            .as_ref()
            .map_or(0, |sources| sources.len() as i32);
        if binder.binder_type == 3 {
            vec![ItemBinderBirth::default()]
        } else if matches!(binder.binder_type, 1 | 2 | 4) {
            super::point_factory::dual_target_births(binder, count)
                .into_iter()
                .map(|linear| ItemBinderBirth {
                    linear: Some(linear),
                    point: None,
                })
                .collect()
        } else {
            super::point_factory::births(binder, count)
                .into_iter()
                .map(|point| ItemBinderBirth {
                    point: Some(point),
                    linear: None,
                })
                .collect::<Vec<_>>()
        }
    } else {
        vec![ItemBinderBirth::default()]
    };
    let mut result = Vec::with_capacity(births.len());
    for birth in births {
        let mut parent = template.clone();
        parent.point_birth = birth.point;
        parent.linear_birth = birth.linear;
        parent.construct(runtime, age)?;
        result.push(parent);
    }
    Ok(result)
}

fn install_scheduler_definition(
    mut parent: TimelineRootState,
    index: usize,
    runtime_state: &super::scheduler_ordinary::SchedulerOrdinaryState,
    roots: &[Root],
    parents: &mut Vec<TimelineRootState>,
    links: Option<&mut super::ownership::PrepareLinks>,
) {
    if let Some(lifecycle) = parent.binder_lifecycle_mut() {
        lifecycle.inherit_fade_after_attach(runtime_state.flags, runtime_state.numeric);
    } else if let Some(child) = &mut parent.child {
        child.inherit_fade_after_attach(runtime_state.flags, runtime_state.numeric);
    }
    parent.prepare_order = next_prepare_order(roots, parents);
    for template in &mut parent.templates {
        let (_, item) = template.timeline_parent.unwrap();
        template.timeline_parent = Some((index, item));
        template.prepare_order = parent.prepare_order;
    }
    let group = parent.scheduler_index.unwrap();
    let order = parent.prepare_order;
    if index == parents.len() {
        parents.push(parent);
    } else {
        parents[index] = parent;
    }
    if let Some(links) = links {
        links.append((group, order, true, index));
    }
}

fn dispatch_ordinary_scheduler(
    runtime: &VfxRuntime,
    group: usize,
    age: f32,
    state: &mut super::scheduler_ordinary::SchedulerOrdinaryState,
    roots: &[Root],
    parents: &mut Vec<TimelineRootState>,
    mut links: Option<&mut super::ownership::PrepareLinks>,
) -> Result<(), String> {
    let scheduler = &runtime.file.schedulers[group];
    let Some(mut cursor) = state.begin(scheduler, age) else {
        return Ok(());
    };
    while let Some(birth) = state.next_due(scheduler, &mut cursor) {
        let target = parents.iter().position(|parent| {
            parent.scheduler_index == Some(group)
                && parent.scheduler_identity == (birth.item as i32, -1)
                && !parent.constructed
                && (!parent.ended || state.retired())
        });
        let result = if let Some(index) = target {
            construct_scheduler_definition(runtime, &parents[index], birth.age).and_then(
                |created| {
                    if !state.retired() && parents.len() + created.len().saturating_sub(1) > 256 {
                        return Err("staged playback: Timeline parent limit".into());
                    }
                    if state.retired() || created.is_empty() {
                        // Constructors still run before retired Attach rejects all
                        // targets. The pending definition never becomes registered.
                        parents[index].constructed = true;
                        parents[index].child = None;
                        parents[index].point = None;
                        parents[index].linear = None;
                        parents[index].spline = None;
                        parents[index].camera = None;
                        parents[index].binder_index = None;
                        parents[index].ended = true;
                        parents[index].retired_empty_before_time = true;
                        return Ok(());
                    }
                    for (ordinal, parent) in created.into_iter().enumerate() {
                        let slot = if ordinal == 0 { index } else { parents.len() };
                        install_scheduler_definition(
                            parent,
                            slot,
                            state,
                            roots,
                            parents,
                            links.as_deref_mut(),
                        );
                    }
                    Ok(())
                },
            )
        } else {
            Err("staged playback: ordinary Scheduler factory has no pending definition".into())
        };
        // Original factory decrements after construction/attachment even if it
        // fails; the consumed mask is already committed before the callback.
        state.finish_factory();
        state.set_registered_children(scheduler_registered_children(parents, group));
        result?;
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum RestItemOutcome {
    Noop,
    Deleted,
    Attached,
    Rejected,
}

fn destroy_scheduler_item_storage(
    index: usize,
    roots: &mut [Root],
    parents: &mut [TimelineRootState],
    preparation: &mut trace::RootPreparation,
    destroyed_instances: &mut HashSet<u64>,
) -> Result<(), String> {
    for child in parents[index].children.iter().copied() {
        if let TimelineChild::Root(root_index) = child {
            destroyed_instances.extend(preparation.destroy_root(root_index)?);
            let root = &mut roots[root_index];
            root.unlinked = true;
            root.timeline_parent = None;
            root.pending_binder = None;
            root.point_binder = None;
            root.linear_binder = None;
            root.spline_binder = None;
            root.camera_binder = None;
            root.point_spring = None;
            root.history.clear();
        }
    }
    let parent = &mut parents[index];
    parent.child = None;
    parent.point = None;
    parent.linear = None;
    parent.spline = None;
    parent.camera = None;
    parent.binder_index = None;
    parent.children.clear();
    parent.clips.clear();
    parent.effectors.clear();
    parent.templates.clear();
    parent.constructed = true;
    parent.ended = true;
    parent.retired_empty_before_time = true;
    Ok(())
}

fn reset_scheduler_item(
    runtime: &VfxRuntime,
    scheduler: usize,
    state: &mut super::scheduler_ordinary::SchedulerOrdinaryState,
    selector: i32,
    current_parent: usize,
    input_end: f32,
    unlocked: bool,
    roots: &mut Vec<Root>,
    parents: &mut Vec<TimelineRootState>,
    links: &mut super::ownership::PrepareLinks,
    preparation: &mut trace::RootPreparation,
    destroyed_instances: &mut HashSet<u64>,
) -> Result<RestItemOutcome, String> {
    if state.flags & 0x180000 == 0x180000 || selector < 0 {
        return Ok(RestItemOutcome::Noop);
    }
    preparation.charge_work()?;
    // Only currently registered ordinary identities are searched, in the live
    // sibling order. Pending factories and trigger identities are not targets.
    let target = links.entries().into_iter().find(|entry| {
        entry.2
            && parents[entry.3].scheduler_index == Some(scheduler)
            && parents[entry.3].child.is_some()
            && parents[entry.3].scheduler_identity.0 == selector
    });
    let schedule = &runtime.file.schedulers[scheduler];
    if state.retired() && target.is_some() {
        // With real pool/free, the original skips unlink on a retired parent
        // then dereferences the freed registered node. Diagnose before mutation.
        return Err(
            "staged playback: REST retired Scheduler retains freed registered storage".into(),
        );
    }
    let count = super::scheduler_ordinary::ordinary_count(schedule);
    if selector as usize >= count {
        if let Some(entry) = target {
            if entry.3 == current_parent {
                return Err(
                    "staged playback: REST self-deletion leaves freed Timeline storage".into(),
                );
            }
            links.detach(entry);
            destroy_scheduler_item_storage(
                entry.3,
                roots,
                parents,
                preparation,
                destroyed_instances,
            )?;
            state.set_registered_children(scheduler_registered_children(parents, scheduler));
            return Ok(RestItemOutcome::Deleted);
        }
        return Ok(RestItemOutcome::Noop);
    }
    let mapping = schedule
        .items
        .get(selector as usize)
        .ok_or("staged playback: REST compiled count exceeds mapping storage")?;
    let timeline_index = usize::try_from(mapping.timeline_index as i16)
        .map_err(|_| "staged playback: invalid REST Timeline")?;
    let timeline = runtime
        .file
        .timelines
        .get(timeline_index)
        .ok_or("staged playback: invalid REST Timeline")?;
    validate_rest_timeline_binder(runtime, timeline)?;
    // Validate and construct the replacement using the ordinary root factory,
    // independently of mapping enabled/start. Stage the complete definition in
    // temporary storage so unsupported definitions cannot partially delete it.
    let mut fresh_roots = Vec::new();
    let mut fresh_parents = Vec::new();
    let mut loops = Vec::new();
    let mut events = Vec::new();
    stage_timeline(
        runtime,
        timeline,
        SplitMix64::seeded(
            scheduler as u64,
            selector as u64,
            timeline_index as u64,
            0x5C4D,
        )
        .next_u64(),
        0.0,
        Some(scheduler),
        true,
        false,
        (selector, -1),
        unlocked,
        true,
        &mut fresh_roots,
        &mut fresh_parents,
        &mut loops,
        &mut events,
    )?;
    if !fresh_roots.is_empty()
        || !loops.is_empty()
        || !events.is_empty()
        || fresh_parents.len() != 1
    {
        return Err("staged playback: incomplete shared REST target".into());
    }
    let index = target.map_or(parents.len(), |entry| entry.3);
    let fresh = construct_scheduler_definition(runtime, &fresh_parents.pop().unwrap(), 0.0)?;
    if !state.retired()
        && parents.len() + fresh.len().saturating_sub(usize::from(target.is_some())) > 256
    {
        return Err("staged playback: Timeline parent limit".into());
    }
    if state.retired() {
        state.reserve_rest_factory();
        drop(fresh);
        state.finish_factory();
        return Ok(RestItemOutcome::Rejected);
    }
    if target.is_some_and(|entry| entry.3 == current_parent) {
        let old_binder = parents[index].binder_lifecycle().is_some();
        let new_binder = fresh
            .first()
            .is_some_and(|p| p.binder_lifecycle().is_some());
        if old_binder != new_binder
            || (old_binder && fresh.first().is_none_or(|p| p.child.is_none()))
        {
            // Original real-pool probes crash after these self-deletions:
            // either the old inner Timeline remains freed, or its slot becomes
            // a different class. Immediate Point/Linear cross-replacement is
            // safe when both factories recreate that inner Timeline slot.
            return Err(
                "staged playback: REST self-replacement leaves freed Timeline storage".into(),
            );
        }
    }
    state.reserve_rest_factory();
    if let Some(entry) = target {
        links.detach(entry);
        destroy_scheduler_item_storage(index, roots, parents, preparation, destroyed_instances)?;
    }
    let mut attached = false;
    for (ordinal, mut parent) in fresh.into_iter().enumerate() {
        let slot = if ordinal == 0 { index } else { parents.len() };
        parent.start = input_end;
        install_scheduler_definition(parent, slot, state, roots, parents, Some(links));
        attached = true;
    }
    state.set_registered_children(scheduler_registered_children(parents, scheduler));
    state.finish_factory();
    Ok(if attached {
        RestItemOutcome::Attached
    } else {
        RestItemOutcome::Deleted
    })
}

fn item_factory_point_births(
    runtime: &VfxRuntime,
    binder_index: i32,
) -> Vec<Option<super::point_factory::PointTargetBirth>> {
    match usize::try_from(binder_index)
        .ok()
        .and_then(|index| runtime.file.binders.get(index))
    {
        Some(binder) if binder.binder_type == 0 => super::point_factory::item_births(
            binder,
            runtime
                .binder_target_objects
                .as_ref()
                .map_or(0, |list| list.len() as i32),
        )
        .into_iter()
        .map(Some)
        .collect(),
        _ => vec![None],
    }
}

#[derive(Clone, Copy, Default)]
struct ItemBinderBirth {
    point: Option<super::point_factory::PointTargetBirth>,
    linear: Option<super::point_factory::LinearTargetBirth>,
}

fn item_factory_births(runtime: &VfxRuntime, binder_index: i32) -> Vec<ItemBinderBirth> {
    let binder = usize::try_from(binder_index)
        .ok()
        .and_then(|i| runtime.file.binders.get(i));
    match binder {
        Some(binder) if binder.binder_type == 3 => vec![ItemBinderBirth::default()],
        Some(binder) if matches!(binder.binder_type, 1 | 2 | 4) => {
            super::point_factory::dual_target_births(
                binder,
                runtime
                    .binder_target_objects
                    .as_ref()
                    .map_or(0, |list| list.len() as i32),
            )
            .into_iter()
            .map(|linear| ItemBinderBirth {
                linear: Some(linear),
                point: None,
            })
            .collect()
        }
        _ => item_factory_point_births(runtime, binder_index)
            .into_iter()
            .map(|point| ItemBinderBirth {
                point,
                linear: None,
            })
            .collect(),
    }
}

impl VfxRuntime {
    /// Use the Item factory's start ordinal for an ordered target list even
    /// when another feature of the file requires continuous sampling.
    pub(super) fn visit_continuous_item_bases(
        &self,
        timeline: &AvfxTimeline,
        item_binder_index: i32,
        age: f32,
        mut visit: impl FnMut(usize, f32, EmitterBase, [f32; 3]),
    ) {
        let index = signed_byte_index(item_binder_index);
        let target_binder = usize::try_from(index)
            .ok()
            .and_then(|i| self.file.binders.get(i))
            .filter(|b| self.binder_target_objects.is_some() && item_uses_target_factory(b));
        let Some(binder) = target_binder else {
            if !self.fixed_linear_child_ready(index) {
                return;
            }
            visit(
                0,
                age,
                self.bind_base(timeline_root_binder_index(timeline, index)),
                self.root_direction(index),
            );
            return;
        };
        for (ordinal, plan) in item_factory_births(self, index).into_iter().enumerate() {
            let (selector, delay) = match (plan.point, plan.linear) {
                (Some(p), _) => (p.target_index, p.delay),
                (_, Some(p)) => (p.target_indices[0], p.delay),
                _ => continue,
            };
            let elapsed = age - delay;
            if elapsed < 0.0 {
                continue;
            }
            // The continuously evaluated transform uses the same selected
            // target as the listener. Constructor-only Spline orientation
            // remains part of staged playback.
            let (mut base, direction) = if let Some(p) = plan.point {
                let Some(birth) = self.local_point_binder_construction_for_target(
                    binder,
                    0.0,
                    super::point_factory::PointTargetBirth { delay: 0.0, ..p },
                ) else {
                    continue;
                };
                let Some(direction) = birth.initialization.and_then(|v| v.child_direction()) else {
                    continue;
                };
                (point_base(birth.state, binder), direction)
            } else if let Some(p) = plan.linear
                && matches!(binder.binder_type, 1 | 4)
            {
                let Some((birth, _)) = self.linear_binder_construction_for_targets(
                    binder,
                    None,
                    0.0,
                    super::point_factory::LinearTargetBirth { delay: 0.0, ..p },
                ) else {
                    continue;
                };
                let Some(direction) = birth.initialization.and_then(|v| v.child_direction) else {
                    continue;
                };
                (linear_base(birth.state, binder), direction)
            } else {
                (self.bind_base(index), self.root_direction(index))
            };
            base.binder_target = Some(selector);
            visit(ordinal, elapsed, base, direction);
        }
    }
}

fn item_uses_target_factory(binder: &AvfxBinder) -> bool {
    let non_caster =
        |point: &crate::parser::AvfxBinderProperties| point.bind_point_type as u8 & 3 != 0;
    match binder.binder_type {
        0 => binder.properties_start.as_ref().is_some_and(non_caster),
        1 | 2 | 4 => [
            binder.properties_start.as_ref(),
            binder.properties_goal.as_ref(),
        ]
        .into_iter()
        .flatten()
        .any(non_caster),
        _ => false,
    }
}

fn supports_item_linear_factory(runtime: &VfxRuntime, binder: &AvfxBinder) -> bool {
    let (Some(start), Some(goal)) = (&binder.properties_start, &binder.properties_goal) else {
        return false;
    };
    // These compiled modes perform no construction, curves or target query.
    if start.bind_point_type as u8 & 3 >= 2 || goal.bind_point_type as u8 & 3 >= 2 {
        return true;
    }
    runtime
        .staged_linear_binder_curves(binder, 0.0, 0.0)
        .is_some()
        && runtime.supports_binder_target_sources(binder)
        && runtime.supports_binder_camera(binder)
        && (!binder.transform_scale_depth_offset || runtime.camera_position.is_some())
}

fn supports_item_spline_factory(runtime: &VfxRuntime, binder: &AvfxBinder) -> bool {
    let (Some(start), Some(goal)) = (&binder.properties_start, &binder.properties_goal) else {
        return false;
    };
    // These compiled modes perform no construction, curves or target query.
    if start.bind_point_type as u8 & 3 >= 2 || goal.bind_point_type as u8 & 3 >= 2 {
        return true;
    }
    runtime.client_binder_random.is_some()
        && runtime.spline_binder_curves(binder, 0.0, 0.0).is_some()
        && runtime.supports_binder_target_sources(binder)
        && runtime.supports_binder_camera(binder)
        && (!binder.transform_scale_depth_offset || runtime.camera_position.is_some())
}

fn supports_scheduler_point_factory(runtime: &VfxRuntime, binder: &AvfxBinder) -> bool {
    if binder.binder_type != 0 {
        return false;
    }
    let Some(properties) = &binder.properties_start else {
        return false;
    };
    // These compiled modes return before allocation or target/curve queries.
    if properties.bind_point_type as u8 & 3 >= 2 {
        return true;
    }
    runtime
        .staged_point_binder_curves(binder, 0.0, 0.0)
        .is_some()
        && runtime.supports_binder_target_sources(binder)
        && runtime.supports_binder_camera(binder)
        && (!binder.transform_scale_depth_offset || runtime.camera_position.is_some())
}

fn binder_fallback_reason(runtime: &VfxRuntime, binder: &AvfxBinder, factory: &str) -> String {
    for (end, point) in [
        ("start", &binder.properties_start),
        ("goal", &binder.properties_goal),
    ] {
        let Some(point) = point else { continue };
        match runtime.binder_listener {
            Some(VfxBinderListener::Character)
                if point.bind_target_point_type == 3
                    && !runtime.supports_element_name(
                        point,
                        binder.binder_type == 3 || point.bind_point_type as u8 & 3 == 0,
                    ) =>
            {
                return format!(
                    "staged playback: unsupported {factory} Binder: {end} requires Character bone {:?} by name",
                    point.binder_name
                );
            }
            Some(VfxBinderListener::Action { .. }) if point.bind_target_point_type == 2 => {
                let target = binder.binder_type != 3 && point.bind_point_type as u8 & 3 == 1;
                if !runtime.supports_damage_circle(target, point.bct) {
                    let host = if target { "target" } else { "caster" };
                    return format!(
                        "staged playback: unsupported {factory} Binder: {end} DamageCircle requires a posed {host} model or a resolved listener result"
                    );
                }
            }
            _ => {}
        }
    }
    format!("staged playback: unsupported {factory} Binder")
}

fn supports_scheduler_binder_factory(runtime: &VfxRuntime, index: usize) -> bool {
    let binder = &runtime.file.binders[index];
    match binder.binder_type {
        0 => supports_scheduler_point_factory(runtime, binder),
        1 | 4 => supports_item_linear_factory(runtime, binder),
        2 => supports_item_spline_factory(runtime, binder),
        3 => runtime.supports_camera_binder(index, true),
        _ => false,
    }
}

fn validate_rest_timeline_binder(
    runtime: &VfxRuntime,
    timeline: &AvfxTimeline,
) -> Result<(), String> {
    let index = signed_byte_index(timeline.binder_index);
    if index == -1 {
        return Ok(());
    }
    usize::try_from(index)
        .ok()
        .and_then(|index| runtime.file.binders.get(index))
        .ok_or("staged playback: invalid REST Timeline Binder")?;
    if !supports_scheduler_binder_factory(runtime, index as usize) {
        return Err("staged playback: unsupported REST Timeline Binder".into());
    }
    Ok(())
}

fn stage_timeline(
    runtime: &VfxRuntime,
    timeline: &AvfxTimeline,
    seed: u64,
    scheduler_start: f32,
    scheduler_index: Option<usize>,
    shared_events: bool,
    trigger_target: bool,
    scheduler_identity: (i32, i32),
    parent_disables_loop: bool,
    defer_constructor: bool,
    roots: &mut Vec<Root>,
    timeline_parents: &mut Vec<TimelineRootState>,
    loops: &mut Vec<LoopSchedule>,
    events: &mut Vec<ClipEvent>,
) -> Result<(), String> {
    let file = &runtime.file;
    // Scheduler trigger factory always constructs a root Timeline directly,
    // irrespective of the definition's ordinary Scheduler Binder reference.
    let timeline_binder_index = if trigger_target {
        -1
    } else {
        signed_byte_index(timeline.binder_index)
    };
    let loop_period = if timeline.loop_end > timeline.loop_start {
        if timeline.loop_start < 0 {
            return Err("staged playback: Timeline negative loop start".into());
        }
        if timeline_binder_index >= 0
            && !runtime.has_resolved_binder_sources()
            && !runtime.static_loop_point_binder(timeline_binder_index)
        {
            return Err("staged playback: Timeline loop Binder".into());
        }
        Some((timeline.loop_end - timeline.loop_start) as f32)
    } else {
        None
    };
    let shared_parent =
        if runtime.has_resolved_binder_sources() && (timeline_binder_index >= 0 || shared_events) {
            if timeline_binder_index >= 0 {
                let binder = file
                    .binders
                    .get(timeline_binder_index as usize)
                    .ok_or("staged playback: invalid Timeline Binder")?;
                if !supports_scheduler_binder_factory(runtime, timeline_binder_index as usize) {
                    return Err(binder_fallback_reason(runtime, binder, "Timeline"));
                }
                if scheduler_index.is_none() && item_uses_target_factory(binder) {
                    return Err(
                        "staged playback: target-list Timeline requires Scheduler factory".into(),
                    );
                }
            }
            if scheduler_start < 0.0 && !defer_constructor {
                return Err("staged playback: Timeline negative Scheduler start".into());
            }
            if timeline_parents.len() >= 256 {
                return Err("staged playback: Timeline parent limit".into());
            }
            let parent = timeline_parents.len();
            let constructor = if defer_constructor {
                TimelineRootState::new_pending
            } else {
                TimelineRootState::new
            };
            timeline_parents.push(constructor(
                runtime,
                timeline,
                usize::try_from(timeline_binder_index).ok(),
                scheduler_index,
                scheduler_start,
                next_prepare_order(roots, timeline_parents),
                parent_disables_loop,
            )?);
            timeline_parents[parent].scheduler_identity = scheduler_identity;
            Some(parent)
        } else {
            if timeline_binder_index >= 0 {
                let binder = file
                    .binders
                    .get(timeline_binder_index as usize)
                    .ok_or("staged playback: invalid Timeline Binder")?;
                if binder.binder_type != 0
                    || binder.life >= 0
                    || !supports_staged_point_binder_transform(runtime, binder)
                {
                    return Err(binder_fallback_reason(runtime, binder, "Timeline"));
                }
            }
            None
        };
    for (item_index, item) in timeline.items.iter().enumerate().filter(|(_, i)| i.enabled) {
        let item_binder_index = signed_byte_index(item.binder_index);
        let target = item.target();
        if shared_parent.is_none() && loop_period.is_some() && item.start_time >= timeline.loop_end
        {
            continue;
        }
        if let AvfxTimelineItemTarget::Effector(index) = target {
            validate_timeline_effector(file, index, item_index)?;
            continue;
        }
        if target == AvfxTimelineItemTarget::None {
            continue;
        }
        if shared_parent.is_none()
            && loop_period.is_some()
            && timeline.loop_start > 0
            && item.start_time < timeline.loop_start
        {
            return Err("staged playback: Timeline loop prefix item".into());
        }
        if item.start_time < 0 {
            return Err("staged playback: Timeline negative Item start".into());
        }
        if scheduler_start < 0.0 && shared_parent.is_none() {
            return Err("staged playback: Timeline negative Scheduler start".into());
        }
        let start = scheduler_start + item.start_time as f32;
        let emitter_index = match target {
            AvfxTimelineItemTarget::Emitter(index) => index,
            AvfxTimelineItemTarget::Clip(index) => {
                if shared_parent.is_none() && loop_period.is_some() {
                    return Err("staged playback: Timeline Clip reference".into());
                }
                let clip = timeline
                    .clips
                    .get(index as usize)
                    .ok_or("staged playback: Timeline Clip reference")?;
                if matches!(
                    clip.clip_type,
                    Some(AvfxTimelineClipType::Kill | AvfxTimelineClipType::FadeIn)
                ) {
                    let kill = clip.clip_type == Some(AvfxTimelineClipType::Kill);
                    let name = if kill { "KILL" } else { "FADI" };
                    let parent = shared_parent.ok_or_else(|| {
                        format!("staged playback: {name} requires a shared Timeline")
                    })?;
                    if item_binder_index >= 0 {
                        return Err("staged playback: unsupported Clip Binder".into());
                    }
                    if scheduler_index.is_none() {
                        return Err(format!(
                            "staged playback: {name} requires Scheduler ownership"
                        ));
                    }
                    let ints = clip
                        .raw_ints
                        .ok_or("staged playback: incomplete Timeline Clip")?;
                    let floats = if kill {
                        clip.raw_floats
                            .ok_or("staged playback: incomplete Timeline Clip")?
                    } else {
                        [0.0; 4]
                    };
                    timeline_parents[parent].clip_templates.insert(
                        item_index,
                        ClipAction::Fade(FadeControl {
                            duration: ints[0],
                            targets: std::array::from_fn(|index| {
                                AvfxTimelineClipTarget::from_signed_selector(ints[index + 1])
                            }),
                            mode: if !kill {
                                1
                            } else if floats[1] < 0.0 {
                                2
                            } else {
                                3
                            },
                            flag: floats[2] < 0.0,
                            end_document_on_retire: kill && floats[0] < 0.0,
                        }),
                    );
                    continue;
                }
                if clip.clip_type == Some(AvfxTimelineClipType::UnlockLoopPoint) {
                    let parent =
                        shared_parent.ok_or("staged playback: ULLP requires a shared Timeline")?;
                    if item_binder_index >= 0 {
                        return Err("staged playback: unsupported Clip Binder".into());
                    }
                    if scheduler_index.is_none() {
                        return Err("staged playback: ULLP requires Scheduler ownership".into());
                    }
                    let ints = clip
                        .raw_ints
                        .ok_or("staged playback: incomplete Timeline Clip")?;
                    let floats = clip
                        .raw_floats
                        .ok_or("staged playback: incomplete Timeline Clip")?;
                    timeline_parents[parent].clip_templates.insert(
                        item_index,
                        ClipAction::Unlock {
                            all: floats[0] >= 0.0,
                            targets: std::array::from_fn(|i| {
                                AvfxTimelineClipTarget::from_signed_selector(ints[i + 1])
                            }),
                        },
                    );
                    continue;
                }
                if clip.clip_type == Some(AvfxTimelineClipType::End) {
                    let parent =
                        shared_parent.ok_or("staged playback: END requires a shared Timeline")?;
                    if item_binder_index >= 0 {
                        return Err("staged playback: unsupported Clip Binder".into());
                    }
                    timeline_parents[parent]
                        .clip_templates
                        .insert(item_index, ClipAction::End);
                    continue;
                }
                if clip.clip_type == Some(AvfxTimelineClipType::Reset) {
                    let parent =
                        shared_parent.ok_or("staged playback: REST requires a shared Timeline")?;
                    // Direct REST dispatch/factory never reads Item BnNo;
                    // unlike an emitter factory, it creates no Binder/Clip.
                    let ints = clip
                        .raw_ints
                        .ok_or("staged playback: incomplete Timeline Clip")?;
                    let floats = clip
                        .raw_floats
                        .ok_or("staged playback: incomplete Timeline Clip")?;
                    if !(floats[0] >= 0.0) {
                        let scheduler = scheduler_index
                            .ok_or("staged playback: REST requires Scheduler ownership")?;
                        let targets = std::array::from_fn(|i| ints[i + 1].wrapping_sub(1));
                        // Point replacement also changes the in-progress inner
                        // Timeline storage. Keep its unverified lifecycle gated.
                        for &target in &targets {
                            let count = super::scheduler_ordinary::ordinary_count(
                                &file.schedulers[scheduler],
                            );
                            if target >= 0 && (target as usize) < count {
                                let mapping = file.schedulers[scheduler].items.get(target as usize)
                                    .ok_or("staged playback: REST compiled count exceeds mapping storage")?;
                                let timeline = usize::try_from(mapping.timeline_index as i16)
                                    .ok()
                                    .and_then(|i| file.timelines.get(i))
                                    .ok_or("staged playback: invalid REST Timeline")?;
                                validate_rest_timeline_binder(runtime, timeline)?;
                            }
                        }
                        timeline_parents[parent]
                            .clip_templates
                            .insert(item_index, ClipAction::ResetItems(targets));
                        continue;
                    }
                    timeline_parents[parent]
                        .clip_templates
                        .insert(item_index, ClipAction::ResetDocument);
                    continue;
                }
                let (minimum, maximum, random) = match clip.clip_type {
                    Some(AvfxTimelineClipType::Trigger) => {
                        let ints = clip
                            .raw_ints
                            .ok_or("staged playback: incomplete Timeline Clip")?;
                        (ints[0], ints[0], false)
                    }
                    Some(AvfxTimelineClipType::RandomTrigger) => {
                        let ints = clip
                            .raw_ints
                            .ok_or("staged playback: incomplete Timeline Clip")?;
                        (ints[0], ints[1], true)
                    }
                    _ => return Err("staged playback: Timeline Clip reference".into()),
                };
                let scheduler_index =
                    scheduler_index.ok_or("staged playback: Timeline Clip without Scheduler")?;
                let slots = &file.schedulers[scheduler_index].triggers;
                if minimum < 0 || maximum < minimum || maximum as usize >= slots.len() {
                    return Err("staged playback: invalid Timeline trigger slot".into());
                }
                let event = ClipEvent {
                    due: start,
                    scheduler_index,
                    minimum_slot: minimum as usize,
                    maximum_slot: maximum as usize,
                    random,
                    seed: SplitMix64::seeded(seed, item_index as u64, 0, 0x5452_4747).next_u64(),
                };
                if let Some(parent) = shared_parent {
                    if item_binder_index >= 0 {
                        return Err("staged playback: unsupported Clip Binder".into());
                    }
                    timeline_parents[parent]
                        .clip_templates
                        .insert(item_index, ClipAction::Trigger(event));
                } else {
                    events.push(event);
                }
                continue;
            }
            AvfxTimelineItemTarget::Effector(_) | AvfxTimelineItemTarget::None => unreachable!(),
        };
        let initially_copied_target =
            if shared_parent.is_none() && timeline_binder_index >= 0 && item_binder_index >= 0 {
                let outer = &file.binders[timeline_binder_index as usize];
                let inner = file.binders.get(item_binder_index as usize);
                let initially_copied_target =
                    inner.and_then(|binder| point_target_after_initial_copy(outer, binder));
                if outer.following_target_orientation
                    || inner.is_some_and(|binder| binder.following_target_orientation)
                    || static_point_binder_position(outer).is_none()
                    || !(inner.is_some_and(|binder| static_point_binder_position(binder).is_some())
                        || initially_copied_target.is_some())
                {
                    return Err("staged playback: Timeline and Item Binder combination".into());
                }
                initially_copied_target
            } else {
                None
            };
        if item_binder_index >= 0 {
            let binder = file
                .binders
                .get(item_binder_index as usize)
                .ok_or("staged playback: invalid Item Binder")?;
            let target_mode = item_uses_target_factory(binder);
            if target_mode && shared_parent.is_none() {
                return Err("staged playback: target-list Item requires Timeline factory".into());
            }
            let supported = match binder.binder_type {
                0 if shared_parent.is_some() => supports_scheduler_point_factory(runtime, binder),
                0 => {
                    if runtime.has_resolved_binder_sources()
                        && (timeline_binder_index < 0 || shared_parent.is_some())
                    {
                        runtime
                            .staged_point_binder_curves(binder, 0.0, 0.0)
                            .is_some()
                            && runtime.supports_binder_target_sources(binder)
                            && runtime.supports_binder_camera(binder)
                            && (!binder.transform_scale_depth_offset
                                || runtime.camera_position.is_some())
                    } else {
                        binder.life < 0
                            && (supports_staged_point_binder_transform(runtime, binder)
                                || initially_copied_target.is_some())
                    }
                }
                1 | 4 if timeline_binder_index < 0 || shared_parent.is_some() => {
                    if shared_parent.is_some() {
                        supports_item_linear_factory(runtime, binder)
                    } else if runtime.has_resolved_binder_sources() {
                        runtime
                            .staged_linear_binder_curves(binder, 0.0, 0.0)
                            .is_some()
                            && runtime.supports_binder_target_sources(binder)
                            && runtime.supports_binder_camera(binder)
                            && (!binder.transform_scale_depth_offset
                                || runtime.camera_position.is_some())
                    } else {
                        static_linear_binder_factor(binder).is_some()
                    }
                }
                2 if shared_parent.is_some() => supports_item_spline_factory(runtime, binder),
                3 => runtime.supports_camera_binder(item_binder_index as usize, false),
                _ => false,
            };
            if !supported {
                return Err(binder_fallback_reason(runtime, binder, "Item"));
            }
        }
        let index = usize::try_from(emitter_index)
            .ok()
            .filter(|&index| index < file.emitters.len())
            .ok_or("staged playback: invalid Timeline emitter")?;
        validate_emitter(runtime, index)?;
        if shared_parent.is_none()
            && runtime.has_resolved_binder_sources()
            && item_binder_index >= 0
            && loop_period.is_some()
        {
            return Err("staged playback: unsupported dynamic Binder root schedule".into());
        }
        let dynamic_offset = initially_copied_target.filter(|position| *position != [0.0; 3]);
        if dynamic_offset.is_some()
            && (start != 0.0
                || item.end_time >= 0
                || loop_period.is_some()
                || !supports_dynamic_point_subtree(
                    file,
                    index,
                    &mut vec![false; file.emitters.len()],
                ))
        {
            return Err("staged playback: unsupported dynamic Point parent history".into());
        }
        if roots.len() >= trace::STAGED_INSTANCE_LIMIT {
            return Err("staged playback: root limit".into());
        }
        if !runtime.has_resolved_binder_sources()
            && !runtime.fixed_linear_child_ready(item_binder_index)
        {
            continue;
        }
        let duration = if item.end_time < 0 {
            -1.0
        } else {
            if item.end_time < item.start_time {
                return Err("staged playback: Timeline end before start".into());
            }
            (item.end_time - item.start_time).max(0) as f32
        };
        let pending_binder = (shared_parent.is_none()
            && runtime.has_resolved_binder_sources()
            && item_binder_index >= 0
            && start > 0.0)
            .then_some(item_binder_index as usize);
        let mut base = if let Some(parent) = shared_parent {
            timeline_parents[parent].base
        } else if pending_binder.is_some() {
            EmitterBase::root([0.0; 3])
        } else {
            runtime.bind_base(timeline_root_binder_index(timeline, item.binder_index))
        };
        let point_spring = dynamic_offset.map(|position| {
            let matrix = VfxBinderMatrix {
                basis: base.linear,
                position: base.position,
            };
            let mut transform = VfxPointBinderState {
                matrix,
                auxiliary_matrix: base.auxiliary_matrix,
                target: matrix,
                scale: base.scale,
                vfx_scale: runtime.vfx_scale,
                transform_depth_scale: 1.0,
            };
            transform.update(None, [1.0; 3], 1.0, position);
            base.position = transform.matrix.position;
            PointSpringState {
                binder_index: item_binder_index as usize,
                transform,
                offset: position,
                age: 0.0,
            }
        });
        let linear_binder = if shared_parent.is_none() && start == 0.0 && loop_period.is_none() {
            usize::try_from(item_binder_index)
                .ok()
                .and_then(|binder_index| {
                    runtime
                        .local_linear_binder_construction(&file.binders[binder_index])
                        .map(|birth| LinearRootState {
                            curves: None,
                            binder_index,
                            target_indices: [-1, -1],
                            instance: birth.into_instance(u16::from(
                                birth
                                    .initialization
                                    .is_some_and(|value| value.child_direction.is_some()),
                            )),
                            prepared_input: None,
                        })
                })
        } else {
            None
        };
        let point_binder = if shared_parent.is_none()
            && runtime.has_resolved_binder_sources()
            && pending_binder.is_none()
        {
            usize::try_from(item_binder_index)
                .ok()
                .and_then(|binder_index| {
                    runtime
                        .point_binder_construction_for_target(
                            &file.binders[binder_index],
                            0.0,
                            super::point_factory::PointTargetBirth {
                                target_index: -1,
                                delay: file.binders[binder_index]
                                    .properties_start
                                    .as_ref()?
                                    .generate_delay as i16
                                    as f32,
                            },
                            Some(binder_index),
                        )
                        .map(|(birth, curves)| PointRootState {
                            curves,
                            binder_index,
                            target_index: -1,
                            instance: birth.into_instance(u16::from(
                                birth
                                    .initialization
                                    .is_some_and(|value| value.child_ready()),
                            )),
                            prepared_input: None,
                        })
                })
        } else {
            None
        };
        let child_birth_age = if shared_parent.is_some() || pending_binder.is_some() {
            None
        } else if let Some(point) = &point_binder {
            (point.instance.lifecycle.registered_children() != 0)
                .then_some(point.instance.lifecycle.clock.local_age)
        } else if let Some(linear) = &linear_binder {
            (linear.instance.lifecycle.registered_children() != 0)
                .then_some(linear.instance.lifecycle.clock.local_age)
        } else {
            Some(0.0)
        };
        let root = Root {
            scheduler_index,
            prepare_order: shared_parent.map_or_else(
                || next_prepare_order(roots, timeline_parents),
                |parent| timeline_parents[parent].prepare_order,
            ),
            index,
            life: duration,
            start,
            child_birth_age,
            base,
            direction: if shared_parent.is_some() || pending_binder.is_some() {
                [0.0; 3]
            } else {
                runtime.root_direction(item_binder_index)
            },
            seed: SplitMix64::seeded(seed, item_index as u64, 0, 0xE417).next_u64(),
            point_spring,
            point_binder,
            linear_binder,
            spline_binder: None,
            camera_binder: None,
            pending_binder,
            point_birth: None,
            linear_birth: None,
            timeline_parent: shared_parent.map(|parent| (parent, item_index)),
            timeline_dispatched: false,
            unlinked: false,
            document_source: shared_parent.is_none()
                && timeline_root_binder_index(timeline, item.binder_index) < 0,
            history: vec![RootTransformSample {
                frame: if shared_parent.is_some() { 0.0 } else { start },
                input_update: 0,
                base,
            }],
        };
        if let Some(parent) = shared_parent {
            timeline_parents[parent].templates.push(root);
            continue;
        }
        roots.push(root.clone());
        if let Some(period) = loop_period {
            loops.push(LoopSchedule {
                root,
                period,
                next_start: start + period,
                cycle: 1,
            });
        }
    }
    Ok(())
}

impl StagedPlayback {
    fn new(
        runtime: &VfxRuntime,
        model_skin_targets: &std::sync::Arc<HashSet<usize>>,
    ) -> Result<Self, String> {
        Self::new_document(runtime, model_skin_targets, None)
    }

    fn new_document(
        runtime: &VfxRuntime,
        model_skin_targets: &std::sync::Arc<HashSet<usize>>,
        previous: Option<&Self>,
    ) -> Result<Self, String> {
        let file = &runtime.file;
        let mut roots = Vec::new();
        let mut timeline_parents = Vec::new();
        let mut loops = Vec::new();
        let mut events = Vec::new();
        let shared_events = runtime.has_resolved_binder_sources()
            && (!file.schedulers.is_empty()
                || file.timelines.iter().any(|timeline| {
                    timeline.items.iter().any(|item| {
                        item.enabled
                            && (matches!(item.target(), AvfxTimelineItemTarget::Clip(_))
                                || usize::try_from(signed_byte_index(item.binder_index))
                                    .ok()
                                    .and_then(|index| file.binders.get(index))
                                    .is_some_and(|binder| {
                                        binder.binder_type == 3
                                            || (matches!(binder.binder_type, 1 | 4)
                                                && runtime.client_binder_curves.is_some()
                                                && runtime.client_binder_random.is_some())
                                            || item_uses_target_factory(binder)
                                    }))
                    })
                }));
        let mut scheduler_ordinary = if shared_events {
            file.schedulers
                .iter()
                .map(super::scheduler_ordinary::SchedulerOrdinaryState::new)
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        if file.schedulers.is_empty() {
            for (index, timeline) in file.timelines.iter().enumerate() {
                stage_timeline(
                    runtime,
                    timeline,
                    SplitMix64::seeded(index as u64, 0, 0, 0x714E).next_u64(),
                    0.0,
                    None,
                    shared_events,
                    false,
                    (-1, -1),
                    false,
                    false,
                    &mut roots,
                    &mut timeline_parents,
                    &mut loops,
                    &mut events,
                )?;
            }
        } else {
            for (scheduler_index, scheduler) in file.schedulers.iter().enumerate() {
                if shared_events
                    && super::scheduler_ordinary::ordinary_count(scheduler) > scheduler.items.len()
                {
                    return Err(
                        "staged playback: Scheduler compiled Item count exceeds mappings".into(),
                    );
                }
                for (item_index, item) in scheduler
                    .items
                    .iter()
                    .enumerate()
                    .take(if shared_events {
                        super::scheduler_ordinary::ordinary_count(scheduler)
                    } else {
                        scheduler.items.len()
                    })
                    .filter(|(_, i)| i.enabled)
                {
                    let timeline_index = if shared_events {
                        super::scheduler_ordinary::compiled_timeline(item)
                    } else {
                        item.timeline_index
                    };
                    let timeline = usize::try_from(timeline_index)
                        .ok()
                        .and_then(|index| file.timelines.get(index))
                        .ok_or("staged playback: invalid Scheduler timeline")?;
                    stage_timeline(
                        runtime,
                        timeline,
                        SplitMix64::seeded(
                            scheduler_index as u64,
                            item_index as u64,
                            item.timeline_index as u64,
                            0x5C4D,
                        )
                        .next_u64(),
                        if shared_events {
                            super::scheduler_ordinary::compiled_start(item)
                        } else {
                            item.start_time as f32
                        },
                        Some(scheduler_index),
                        shared_events,
                        false,
                        (item_index as i32, -1),
                        false,
                        shared_events,
                        &mut roots,
                        &mut timeline_parents,
                        &mut loops,
                        &mut events,
                    )?;
                }
            }
        }
        for (group, state) in scheduler_ordinary.iter_mut().enumerate() {
            dispatch_ordinary_scheduler(
                runtime,
                group,
                0.0,
                state,
                &roots,
                &mut timeline_parents,
                None,
            )?;
        }
        if runtime.has_resolved_binder_sources() && (!events.is_empty() || !loops.is_empty()) {
            return Err(
                "staged playback: dynamic Binder loop/trigger scheduling is not implemented".into(),
            );
        }
        let definitions = roots
            .iter()
            .map(|root| trace::RootInitialization {
                color_seed: Some(root.seed),
                definition: root.index,
                life: root.life,
                start_delay: root.start,
                binder: root.binder_lifecycle().is_some()
                    || root.pending_binder.is_some()
                    || root.timeline_parent.is_some(),
                child_age: root.child_birth_age,
            })
            .collect::<Vec<_>>();
        let mut seed_roots = roots
            .iter()
            .chain(
                timeline_parents
                    .iter()
                    .flat_map(|parent| parent.templates.iter()),
            )
            .collect::<Vec<_>>();
        seed_roots.sort_by_key(|root| root.prepare_order);
        let polyline_seed = seed_roots
            .iter()
            .enumerate()
            .fold(0_u64, |seed, (index, root)| {
                seed ^ root.seed.rotate_left((index % 64) as u32)
            });
        let mut state = Self {
            shared_events,
            document_ended: false,
            document_reset_pending: false,
            document_generation: match previous {
                Some(value) => value
                    .document_generation
                    .checked_add(1)
                    .ok_or("staged playback: Document generation limit")?,
                None => 0,
            },
            scheduler_unlocked: HashSet::new(),
            scheduler_ordinary,
            external_trigger_serial: previous.map_or(0, |value| value.external_trigger_serial),
            model_skin_observed: HashMap::new(),
            dissolve_observed: HashMap::new(),
            model_skin_packets: RefCell::new(HashMap::new()),
            instances: trace::Instances::new_with_birth_roots(
                file,
                &definitions,
                previous.map(|value| &value.instances),
                roots
                    .iter()
                    .map(|root| root.particle_birth_root())
                    .collect(),
                runtime.particle_collision_world().cloned(),
                model_skin_targets.clone(),
                runtime.color_curve_environment()?,
                runtime.model_skin_host.as_ref().map(|host| host.share()),
                runtime
                    .model_skin_creation_order
                    .as_ref()
                    .map(|order| order.share()),
            )?,
            roots,
            timeline_parents,
            loops,
            events,
            elapsed_frames: 0.0,
            has_particle_collisions: file
                .particles
                .iter()
                .any(|p| matches!(p.collision_mode(), 0..=2)),
            simple_line_history: RefCell::new(HashMap::new()),
            draw_history_pending: Cell::new(true),
            texture_draw_pending: Cell::new(true),
            texture_draws: RefCell::new(HashMap::new()),
            powder_states: RefCell::new(HashMap::new()),
            polyline_history: RefCell::new(HashMap::new()),
            model_number_state: RefCell::new(HashMap::new()),
            client_random: RefCell::new(previous.map_or_else(
                || ClientXorShift128::seeded(polyline_seed),
                |value| *value.client_random.borrow(),
            )),
        };
        let mut operations = trace::OPERATION_LIMIT;
        state.dispatch_due_events(runtime, &mut operations)?;
        state.sync_model_number_states(runtime);
        state.sync_particle_collisions(runtime, true);
        state.sync_powder_states(runtime)?;
        state.observe_model_skin(runtime);
        Ok(state)
    }

    fn observe_model_skin(&mut self, runtime: &VfxRuntime) {
        if self.instances.model_surface_definitions.is_empty() {
            return;
        }
        if self.instances.model_surface_definitions.iter().any(|&i| {
            matches!(
                runtime.file.particles[i].data,
                AvfxParticleData::Dissolve(_)
            )
        }) {
            dissolve::observe(self, runtime);
        }
        for instance in staged_model_skin_instances(runtime, self) {
            self.model_skin_observed
                .entry((
                    instance.particle_index,
                    instance.aura_target_selector.unwrap_or(-1).max(-1),
                ))
                .and_modify(|observed| {
                    if instance.instance_id <= observed.instance_id {
                        *observed = instance;
                    }
                })
                .or_insert(instance);
        }
    }

    fn trigger_document(
        &mut self,
        runtime: &VfxRuntime,
        input: super::VfxSchedulerTrigger,
    ) -> Result<bool, String> {
        if self.document_ended
            || self
                .scheduler_ordinary
                .get(input.scheduler_index)
                .is_some_and(|s| !s.linked || s.retired())
        {
            return Ok(false);
        }
        let slot =
            usize::try_from(input.slot).map_err(|_| "external trigger number must be positive")?;
        let mapping = runtime.file.schedulers[input.scheduler_index]
            .triggers
            .get(slot)
            .ok_or("external trigger slot outside resolved Scheduler table")?;
        let timeline_index = i32::from(mapping.timeline_index as i16);
        if timeline_index < 0 {
            return Ok(false);
        }
        let timeline = runtime
            .file
            .timelines
            .get(timeline_index as usize)
            .ok_or("external trigger Timeline outside document")?;
        if self.timeline_parents.len() >= 256 {
            return Err("staged playback: Timeline parent limit".into());
        }
        // Validate/construct the entire target away from the live tree before
        // committing it. Mapping bEna/StTm and target BnNo are ignored by the
        // native Scheduler factory, as with Clip-triggered roots.
        let mut roots = Vec::new();
        let mut parents = Vec::new();
        let mut loops = Vec::new();
        let mut events = Vec::new();
        let seed = SplitMix64::seeded(
            self.external_trigger_serial,
            input.scheduler_index as u64,
            slot as u64,
            0x4558_5452,
        )
        .next_u64();
        stage_timeline(
            runtime,
            timeline,
            seed,
            self.elapsed_frames,
            Some(input.scheduler_index),
            true,
            true,
            (-1, slot as i32),
            self.scheduler_unlocked.contains(&input.scheduler_index),
            false,
            &mut roots,
            &mut parents,
            &mut loops,
            &mut events,
        )?;
        if !roots.is_empty() || !loops.is_empty() || !events.is_empty() || parents.len() != 1 {
            return Err("staged playback: incomplete external trigger target".into());
        }
        let mut parent = parents.pop().unwrap();
        if !parent.constructed {
            parent.construct(runtime, 0.0)?;
        }
        if let Some(scheduler) = self.scheduler_ordinary.get(input.scheduler_index) {
            if let Some(child) = &mut parent.child {
                child.inherit_fade_after_attach(scheduler.flags, scheduler.numeric);
            }
        }
        let index = self.timeline_parents.len();
        parent.prepare_order = next_prepare_order(&self.roots, &self.timeline_parents);
        for template in &mut parent.templates {
            let (_, item) = template
                .timeline_parent
                .ok_or("external target has no shared parent")?;
            template.timeline_parent = Some((index, item));
            template.prepare_order = parent.prepare_order;
        }
        self.timeline_parents.push(parent);
        if let Some(scheduler) = self.scheduler_ordinary.get_mut(input.scheduler_index) {
            scheduler.set_registered_children(scheduler_registered_children(
                &self.timeline_parents,
                input.scheduler_index,
            ));
        }
        self.external_trigger_serial = self.external_trigger_serial.wrapping_add(1);
        self.shared_events = true;
        Ok(true)
    }

    fn advance(&mut self, runtime: &VfxRuntime, frames: f32) -> Result<(), String> {
        if self.document_reset_pending {
            // Original manager 0x1403b5090 consumes bit14 before external
            // events and +68 Time, including delta zero. Document-local clocks,
            // objects and histories restart; Framework time and process-like
            // RNG/instance identities belong to the enclosing playback.
            // Destruction precedes construction. Retain only the enclosing
            // allocator/input/RNG state, not the old objects or draw caches.
            self.instances.release_document_tree();
            self.roots.clear();
            self.timeline_parents.clear();
            self.loops.clear();
            self.events.clear();
            self.model_skin_observed.clear();
            self.dissolve_observed.clear();
            self.scheduler_unlocked.clear();
            self.simple_line_history.borrow_mut().clear();
            self.powder_states.borrow_mut().clear();
            self.polyline_history.borrow_mut().clear();
            self.model_number_state.borrow_mut().clear();
            *self = Self::new_document(
                runtime,
                &self.instances.model_surface_definitions,
                Some(self),
            )?;
        }
        let file = &runtime.file;
        // Loop boundaries are substeps of one input update and share its work budget.
        self.instances.begin_input_update()?;
        let mut operations = trace::OPERATION_LIMIT;
        if frames <= 0.0 || self.loops.is_empty() {
            self.update_instances(runtime, frames, &mut operations)?;
            self.elapsed_frames += frames.max(0.0);
            self.sync_particle_collisions(runtime, false);
        } else {
            let target = self.elapsed_frames + frames;
            while self.elapsed_frames < target {
                let next = self
                    .loops
                    .iter()
                    .map(|schedule| schedule.next_start)
                    .filter(|start| *start > self.elapsed_frames + f32::EPSILON)
                    .min_by(|left, right| {
                        left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal)
                    });
                let Some(boundary) = next.filter(|start| *start <= target) else {
                    self.update_instances(runtime, target - self.elapsed_frames, &mut operations)?;
                    self.elapsed_frames = target;
                    self.sync_particle_collisions(runtime, false);
                    break;
                };
                let delta = boundary - self.elapsed_frames;
                if delta > 0.0 {
                    self.update_instances(runtime, delta, &mut operations)?;
                    self.elapsed_frames = boundary;
                    self.sync_particle_collisions(runtime, false);
                }
                for schedule in &mut self.loops {
                    while schedule.next_start <= self.elapsed_frames + f32::EPSILON {
                        if self.roots.len() >= trace::STAGED_INSTANCE_LIMIT {
                            return Err("staged playback: root limit".into());
                        }
                        let mut root = schedule.root.clone();
                        root.prepare_order =
                            next_prepare_order(&self.roots, &self.timeline_parents);
                        root.start = schedule.next_start;
                        if root.document_source {
                            root.base = runtime.bind_base(-1);
                        }
                        root.history = vec![RootTransformSample {
                            frame: self.elapsed_frames,
                            input_update: self.instances.input_update(),
                            base: root.base,
                        }];
                        root.seed =
                            SplitMix64::seeded(schedule.root.seed, schedule.cycle, 0, 0x4C4F4F50)
                                .next_u64();
                        self.instances.add_root_with_birth(
                            file,
                            root.index,
                            root.life,
                            0.0,
                            root.seed,
                            Some(root.particle_birth_root()),
                            &mut operations,
                        )?;
                        self.roots.push(root);
                        schedule.cycle = schedule.cycle.wrapping_add(1);
                        schedule.next_start += schedule.period;
                    }
                }
                self.observe_model_skin(runtime);
            }
        }
        self.dispatch_due_events(runtime, &mut operations)?;
        self.sync_particle_collisions(runtime, true);
        self.observe_model_skin(runtime);
        self.prune_root_histories();
        Ok(())
    }

    fn prune_root_histories(&mut self) {
        for (index, root) in self.roots.iter_mut().enumerate() {
            if let Some(oldest) = self.instances.oldest_birth_update(index) {
                let drop = root
                    .history
                    .partition_point(|sample| sample.input_update < oldest);
                root.history.drain(..drop.saturating_sub(1));
            } else if root.history.len() > 1 {
                root.history.drain(..root.history.len() - 1);
            }
        }
    }

    fn dispatch_due_events(
        &mut self,
        runtime: &VfxRuntime,
        operations: &mut usize,
    ) -> Result<(), String> {
        let file = &runtime.file;
        let mut dispatched = 0;
        let mut index = 0;
        while index < self.events.len() {
            if self.events[index].due > self.elapsed_frames + f32::EPSILON {
                index += 1;
                continue;
            }
            if dispatched == 256 {
                return Err("staged playback: Timeline trigger recursion limit".into());
            }
            dispatched += 1;
            *operations = operations
                .checked_sub(1)
                .ok_or("creation trace operation limit")?;
            let event = self.events.remove(index);
            let slot = if event.random {
                let draw = u32::from(self.client_random.borrow_mut().next_for_runtime(runtime));
                let span = (event.maximum_slot - event.minimum_slot + 1) as u32;
                event.minimum_slot + ((draw * span) >> 16) as usize
            } else {
                event.minimum_slot
            };
            let trigger = file.schedulers[event.scheduler_index].triggers[slot];
            let timeline_index = i32::from(trigger.timeline_index as i16);
            if timeline_index < 0 {
                continue;
            }
            let timeline = file
                .timelines
                .get(timeline_index as usize)
                .ok_or("staged playback: invalid trigger Timeline")?;
            let seed =
                SplitMix64::seeded(event.seed, slot as u64, timeline_index as u64, 0x5452_4752)
                    .next_u64();
            let mut roots = Vec::new();
            let mut loops = Vec::new();
            let mut events = Vec::new();
            stage_timeline(
                runtime,
                timeline,
                seed,
                self.elapsed_frames,
                Some(event.scheduler_index),
                false,
                true,
                (-1, slot as i32),
                self.scheduler_unlocked.contains(&event.scheduler_index),
                false,
                &mut roots,
                &mut self.timeline_parents,
                &mut loops,
                &mut events,
            )?;
            for mut root in roots {
                root.history = vec![RootTransformSample {
                    frame: self.elapsed_frames,
                    input_update: self.instances.input_update(),
                    base: root.base,
                }];
                if self.roots.len() >= trace::STAGED_INSTANCE_LIMIT {
                    return Err("staged playback: root limit".into());
                }
                self.instances.add_root_with_birth(
                    file,
                    root.index,
                    root.life,
                    root.start - self.elapsed_frames,
                    root.seed,
                    Some(root.particle_birth_root()),
                    operations,
                )?;
                self.roots.push(root);
            }
            self.loops.extend(loops);
            self.events.extend(events);
        }
        Ok(())
    }

    fn update_instances(
        &mut self,
        runtime: &VfxRuntime,
        frames: f32,
        operations: &mut usize,
    ) -> Result<(), String> {
        let input_update = self.instances.input_update();
        let input_end = self.elapsed_frames + frames.max(0.0);
        let roots = &mut self.roots;
        let parents = &mut self.timeline_parents;
        let document_ended = &mut self.document_ended;
        let document_reset_pending = &mut self.document_reset_pending;
        let client_random = &self.client_random;
        let scheduler_unlocked = &mut self.scheduler_unlocked;
        let scheduler_ordinary = &mut self.scheduler_ordinary;
        let mut destroyed_instances = HashSet::new();
        let mut dispatched = 0;
        // Preserve parent-group traversal when a new loop Item is appended
        // after old tails from other groups. Every factory joins this Prepare.
        let mut order = roots
            .iter()
            .enumerate()
            .filter(|(_, root)| root.timeline_parent.is_none())
            .map(|(index, root)| {
                (
                    root.scheduler_index.unwrap_or(0),
                    root.prepare_order,
                    false,
                    index,
                )
            })
            .chain(parents.iter().enumerate().map(|(index, parent)| {
                (
                    parent.scheduler_index.unwrap_or(0),
                    parent.prepare_order,
                    true,
                    index,
                )
            }))
            .collect::<Vec<_>>();
        // Preserve the legacy traversal for non-event files. External input
        // activates Scheduler grouping; flat roots also retain that owner key.
        order.sort_by_key(|entry| (if self.shared_events { entry.0 } else { 0 }, entry.1));
        let mut links = super::ownership::PrepareLinks::new(&[], self.shared_events);
        for group in 0..scheduler_ordinary.len() {
            links.ensure_group(group);
        }
        for &entry in &order {
            links.ensure_group(if self.shared_events { entry.0 } else { 0 });
            // Pending Scheduler factories own no registered child yet.
            if !self.shared_events || !entry.2 || parents[entry.3].constructed {
                links.append(entry);
            }
        }
        self.instances.update_with_budget_custom_phases(
            &runtime.file,
            frames,
            operations,
            |phase, preparation| {
                if phase == trace::VfxTracePhase::Advance {
                    advance_owned_tree(
                        runtime,
                        frames,
                        input_end,
                        input_update,
                        roots,
                        parents,
                        &order,
                        scheduler_ordinary,
                        document_ended,
                        preparation,
                    )?;
                    // Time destroys retired empty storage before Prepare.
                    for &entry @ (_, _, shared, index) in &order {
                        let destroyed = if shared {
                            parents[index].retired_empty_before_time
                                || (parents[index].constructed
                                    && parents[index].child.is_none()
                                    && parents[index].binder_lifecycle().is_none())
                        } else {
                            roots[index].unlinked
                        };
                        if destroyed {
                            links.detach(entry);
                        }
                    }
                    return Ok(());
                }
                if phase == trace::VfxTracePhase::Numeric {
                    refresh_owned_tree(
                        roots,
                        parents,
                        &links.entries(),
                        document_ended,
                        scheduler_ordinary,
                        preparation,
                    )?;
                    return Ok(());
                }
                for group in links.groups() {
                    if self.shared_events {
                        if let Some(state) = scheduler_ordinary.get_mut(group) {
                            if !state.linked {
                                continue;
                            }
                            dispatch_ordinary_scheduler(
                                runtime,
                                group,
                                state.clock.local_age,
                                state,
                                roots,
                                parents,
                                Some(&mut links),
                            )?;
                        }
                    }
                    let mut current = links.first_in_group(group);
                    while let Some(entry @ (_, _, shared, index)) = current {
                        if !shared {
                            roots[index].prepare_after_time(
                                runtime,
                                input_end,
                                input_update,
                                index,
                                preparation,
                            )?;
                            preparation
                                .set_particle_birth_root(index, roots[index].particle_birth_root());
                            preparation.prepare_root(index, input_end)?;
                            current = links.after_in_group(entry);
                            continue;
                        }
                        let mut item_cursor =
                            parents[index].prepare(runtime, input_end, input_update)?;
                        while let Some(birth) = {
                            let parent = &mut parents[index];
                            item_cursor.as_mut().and_then(|cursor| {
                                parent.child.as_mut().and_then(|child| {
                                    child.next_due_item(&parent.definition, cursor)
                                })
                            })
                        } {
                            if matches!(
                                parents[index].clip_templates.get(&birth.item_index),
                                Some(ClipAction::ResetDocument)
                            ) {
                                // REST's factory branch directly ORs Document bit14:
                                // no allocation/attachment and no retired-parent gate.
                                preparation.charge_work()?;
                                *document_reset_pending = true;
                                continue;
                            }
                            if let Some(ClipAction::ResetItems(targets)) = parents[index]
                                .clip_templates
                                .get(&birth.item_index)
                                .copied()
                            {
                                if dispatched == 256 {
                                    return Err(
                                        "staged playback: Timeline trigger recursion limit".into(),
                                    );
                                }
                                dispatched += 1;
                                preparation.charge_work()?;
                                let scheduler = parents[index].scheduler_index.unwrap();
                                for target in targets {
                                    reset_scheduler_item(
                                        runtime,
                                        scheduler,
                                        &mut scheduler_ordinary[scheduler],
                                        target,
                                        index,
                                        input_end,
                                        scheduler_unlocked.contains(&scheduler),
                                        roots,
                                        parents,
                                        &mut links,
                                        preparation,
                                        &mut destroyed_instances,
                                    )?;
                                }
                                continue;
                            }
                            // Dispatch remains enabled after Common END, but the
                            // native Item factory uses ordinary attachment mode.
                            if parents[index].child.is_some_and(|child| child.retired()) {
                                preparation.charge_work()?;
                                continue;
                            }
                            if let AvfxTimelineItemTarget::Effector(definition) =
                                parents[index].definition.items[birth.item_index].target()
                            {
                                if !runtime
                                    .file
                                    .effectors
                                    .get(definition as usize)
                                    .is_some_and(crate::parser::AvfxEffector::has_scene_output)
                                {
                                    continue;
                                }
                                preparation.charge_work()?;
                                let active = &mut parents[index].effectors;
                                active.retain(|&(_, born, life)| {
                                    life < 0. || input_end - born <= life
                                });
                                if active.len() >= 4096 {
                                    return Err("Timeline Effector instance limit".into());
                                }
                                active.push((birth.item_index, input_end - birth.age, birth.life));
                                continue;
                            }
                            if let Some(action) = parents[index]
                                .clip_templates
                                .get(&birth.item_index)
                                .copied()
                            {
                                if dispatched == 256 {
                                    return Err(
                                        "staged playback: Timeline trigger recursion limit".into(),
                                    );
                                }
                                dispatched += 1;
                                preparation.charge_work()?;
                                if parents[index].clips.len() >= 256 {
                                    return Err("staged playback: Timeline Clip limit".into());
                                }
                                let (life, end_document_on_retire) = match action {
                                    ClipAction::Fade(control) => (
                                        if control.end_document_on_retire {
                                            control.duration as f32
                                        } else {
                                            0.0
                                        },
                                        control.end_document_on_retire,
                                    ),
                                    _ => (birth.life, false),
                                };
                                let clip_index = parents[index].clips.len();
                                parents[index]
                                    .children
                                    .push(TimelineChild::Clip(clip_index));
                                parents[index].clips.push(ClipState {
                                    lifecycle: super::VfxBinderLifecycle::new(
                                        super::VfxBinderBirthClock {
                                            local_age: birth.age,
                                            total_age: birth.age,
                                            previous_age: birth.age,
                                            nominal_life: life,
                                            rate: 1.0,
                                            delay: 0.0,
                                        },
                                    ),
                                    attached: true,
                                    end_document_on_retire,
                                });
                                match action {
                                    ClipAction::Fade(control) => {
                                        configure_fade_targets(
                                            parents[index].scheduler_index.unwrap(),
                                            control,
                                            roots,
                                            parents,
                                            preparation,
                                        )?;
                                        inherit_clip_fade(&mut parents[index], clip_index);
                                        continue;
                                    }
                                    ClipAction::Unlock { all, targets } => {
                                        let scheduler = parents[index].scheduler_index.unwrap();
                                        unlock_scheduler_tree(
                                            scheduler,
                                            all,
                                            targets,
                                            scheduler_unlocked,
                                            roots,
                                            parents,
                                            preparation,
                                        )?;
                                        parents[index].clips[clip_index].lifecycle.retire();
                                        inherit_clip_fade(&mut parents[index], clip_index);
                                        continue;
                                    }
                                    ClipAction::End => {
                                        *document_ended = true;
                                        end_document_tree(
                                            roots,
                                            parents,
                                            scheduler_ordinary,
                                            preparation,
                                        )?;
                                        inherit_clip_fade(&mut parents[index], clip_index);
                                        continue;
                                    }
                                    ClipAction::Trigger(_) => {}
                                    ClipAction::ResetDocument | ClipAction::ResetItems(_) => {
                                        unreachable!()
                                    }
                                }
                                inherit_clip_fade(&mut parents[index], clip_index);
                                let ClipAction::Trigger(event) = action else {
                                    unreachable!()
                                };
                                // Clip +08 attachment callback appends a Scheduler
                                // sibling before traversal reaches existing children.
                                let slot = if event.random {
                                    let draw = u32::from(
                                        client_random.borrow_mut().next_for_runtime(runtime),
                                    );
                                    let span = (event.maximum_slot - event.minimum_slot + 1) as u32;
                                    event.minimum_slot + ((draw * span) >> 16) as usize
                                } else {
                                    event.minimum_slot
                                };
                                let trigger =
                                    runtime.file.schedulers[event.scheduler_index].triggers[slot];
                                let timeline_index = i32::from(trigger.timeline_index as i16);
                                if timeline_index >= 0 {
                                    let timeline = runtime
                                        .file
                                        .timelines
                                        .get(timeline_index as usize)
                                        .ok_or("staged playback: invalid trigger Timeline")?;
                                    let seed = SplitMix64::seeded(
                                        event.seed,
                                        slot as u64,
                                        timeline_index as u64,
                                        0x5452_4752,
                                    )
                                    .next_u64();
                                    let new_index = parents.len();
                                    let mut loops = Vec::new();
                                    let mut events = Vec::new();
                                    stage_timeline(
                                        runtime,
                                        timeline,
                                        seed,
                                        input_end,
                                        Some(event.scheduler_index),
                                        true,
                                        true,
                                        (-1, slot as i32),
                                        scheduler_unlocked.contains(&event.scheduler_index),
                                        false,
                                        roots,
                                        parents,
                                        &mut loops,
                                        &mut events,
                                    )?;
                                    if !loops.is_empty()
                                        || !events.is_empty()
                                        || parents.len() != new_index + 1
                                    {
                                        return Err(
                                            "staged playback: incomplete shared trigger target"
                                                .into(),
                                        );
                                    }
                                    if !parents[new_index].constructed {
                                        parents[new_index].construct(runtime, 0.0)?;
                                    }
                                    links.append((
                                        event.scheduler_index,
                                        parents[new_index].prepare_order,
                                        true,
                                        new_index,
                                    ));
                                }
                                continue;
                            }
                            let parent = &mut parents[index];
                            let Some(template) = parent.templates.iter().find(|root| {
                                root.timeline_parent == Some((index, birth.item_index))
                            }) else {
                                continue;
                            };
                            let binder_index = signed_byte_index(
                                parent.definition.items[birth.item_index].binder_index,
                            );
                            let plans = item_factory_births(runtime, binder_index);
                            for plan in plans {
                                if roots.len() >= trace::STAGED_INSTANCE_LIMIT {
                                    return Err("staged playback: root limit".into());
                                }
                                let mut root = template.clone();
                                root.start = input_end;
                                root.life = birth.life;
                                root.base = parent.base;
                                root.timeline_dispatched = true;
                                root.direction = parent.direction;
                                root.point_birth = plan.point;
                                root.linear_birth = plan.linear;
                                root.history.clear();
                                let generation = parent
                                    .child
                                    .as_ref()
                                    .map_or(0, |child| child.loop_generation());
                                if generation != 0 {
                                    root.seed =
                                        SplitMix64::seeded(root.seed, generation, 0, 0x4C4F4F50)
                                            .next_u64();
                                }
                                let root_index = preparation
                                    .add_binder_root(root.index, root.life, root.seed)?;
                                debug_assert_eq!(root_index, roots.len());
                                roots.push(root);
                                let root = &mut roots[root_index];
                                if binder_index >= 0 {
                                    root.construct_binder(
                                        runtime,
                                        binder_index as usize,
                                        birth.age,
                                        input_end,
                                        root_index,
                                        preparation,
                                    )?;
                                } else {
                                    root.history.push(RootTransformSample {
                                        frame: input_end,
                                        input_update,
                                        base: root.base,
                                    });
                                    preparation.set_particle_birth_root(
                                        root_index,
                                        root.particle_birth_root(),
                                    );
                                    preparation.create_child(root_index, birth.age)?;
                                }
                                // Common Attach rejects a retired owner after the full
                                // Binder/Emitter constructor has already run. Destroy
                                // that storage without END or a terminal particle tail.
                                if parent.child.is_some_and(|child| child.retired()) {
                                    destroyed_instances
                                        .extend(preparation.destroy_root(root_index)?);
                                    root.unlinked = true;
                                    root.point_binder = None;
                                    root.linear_binder = None;
                                    root.spline_binder = None;
                                    root.camera_binder = None;
                                    continue;
                                }
                                parent.children.push(TimelineChild::Root(root_index));
                                if let Some(parent) = parent.child {
                                    if let Some(lifecycle) = root.binder_lifecycle_mut() {
                                        lifecycle.inherit_fade_after_attach(
                                            parent.raw_flags(),
                                            parent.numeric,
                                        );
                                    } else {
                                        preparation.inherit_root_after_attach(
                                            root_index,
                                            parent.raw_flags(),
                                            parent.numeric,
                                        )?;
                                    }
                                    if parent.raw_flags() & 0x0080_0000 != 0
                                        && root.binder_lifecycle().is_some()
                                    {
                                        unlock_owned_root(root, root_index, preparation)?;
                                    }
                                }
                            }
                        }
                        let parent = &mut parents[index];
                        // Native Timeline dispatch constructs all due children
                        // before traversing old and new Item children in order.
                        for child in parent.children.clone() {
                            let TimelineChild::Root(root_index) = child else {
                                continue;
                            };
                            let root = &mut roots[root_index];
                            if root.binder_lifecycle().is_none() {
                                root.base = parent.base;
                            }
                            root.prepare_after_time(
                                runtime,
                                input_end,
                                input_update,
                                root_index,
                                preparation,
                            )?;
                            preparation.set_particle_birth_root(
                                root_index,
                                roots[root_index].particle_birth_root(),
                            );
                            preparation.prepare_root(root_index, input_end)?;
                        }
                        parent.sync_child_count();
                        current = links.after_in_group(entry);
                    }
                    if let Some(state) = scheduler_ordinary.get_mut(group) {
                        state
                            .set_registered_children(scheduler_registered_children(parents, group));
                    }
                }
                Ok(())
            },
        )?;
        // IDs remain monotonic across reconstruction. Remove caches for freed
        // nodes immediately, even if the caller performs no intervening draw.
        if !destroyed_instances.is_empty() {
            self.simple_line_history
                .borrow_mut()
                .retain(|(id, _), _| !destroyed_instances.contains(id));
            self.powder_states
                .borrow_mut()
                .retain(|id, _| !destroyed_instances.contains(id));
            self.polyline_history
                .borrow_mut()
                .retain(|id, _| !destroyed_instances.contains(id));
            self.model_number_state
                .borrow_mut()
                .retain(|id, _| !destroyed_instances.contains(id));
        }
        let retired = self
            .roots
            .iter()
            .map(|root| root.unlinked)
            .collect::<Vec<_>>();
        self.observe_model_skin(runtime);
        let retained_roots = self.instances.retire_finished_roots_with_binders(&retired);
        let mut root_remap = vec![None; retained_roots.len()];
        let mut next = 0;
        for (index, &retained) in retained_roots.iter().enumerate() {
            if retained {
                root_remap[index] = Some(next);
                next += 1;
            }
        }
        let mut index = 0;
        self.roots.retain(|_| {
            let retained = retained_roots[index];
            index += 1;
            retained
        });
        for parent in &mut self.timeline_parents {
            let mut clip_remap = vec![None; parent.clips.len()];
            let mut next = 0;
            for (index, clip) in parent.clips.iter().enumerate() {
                if clip.attached {
                    clip_remap[index] = Some(next);
                    next += 1;
                }
            }
            parent.clips.retain(|clip| clip.attached);
            parent.children.retain_mut(|child| {
                let remap = match child {
                    TimelineChild::Root(index) => &root_remap[*index],
                    TimelineChild::Clip(index) => &clip_remap[*index],
                };
                if let Some(index) = *remap {
                    match child {
                        TimelineChild::Root(value) | TimelineChild::Clip(value) => *value = index,
                    }
                    true
                } else {
                    false
                }
            });
            parent.sync_child_count();
        }
        let mut remap = vec![None; self.timeline_parents.len()];
        let mut old_index = 0;
        let mut new_index = 0;
        self.timeline_parents.retain(|parent| {
            let retain = parent.child.is_some()
                || (!parent.constructed
                    && (!parent.ended
                        || parent.scheduler_index.is_some_and(|group| {
                            self.scheduler_ordinary.get(group).is_some_and(|s| s.linked)
                        })))
                || (parent.binder_index.is_some() && !parent.retired_empty_before_time);
            if retain {
                remap[old_index] = Some(new_index);
                new_index += 1;
            }
            old_index += 1;
            retain
        });
        for root in self.roots.iter_mut().chain(
            self.timeline_parents
                .iter_mut()
                .flat_map(|parent| parent.templates.iter_mut()),
        ) {
            if let Some((parent, item)) = root.timeline_parent {
                root.timeline_parent =
                    Some((remap[parent].expect("live Item retains its Timeline"), item));
            }
        }
        Ok(())
    }

    fn visit_particles(
        &self,
        runtime: &VfxRuntime,
        mut visit: impl FnMut(&SpawnContext<'_>, &AvfxEmitterItem, &AvfxParticle, &trace::ParticleView),
    ) {
        for (index, root) in self.roots.iter().enumerate() {
            for particle in self.instances.particles(index) {
                visit_staged_particle(
                    &runtime.file,
                    root.base,
                    &root.history,
                    root.direction,
                    root.seed,
                    runtime.revised_color(),
                    self.elapsed_frames,
                    particle,
                    &mut visit,
                );
            }
        }
    }

    fn sync_particle_collisions(&mut self, runtime: &VfxRuntime, newborns_only: bool) {
        if !self.has_particle_collisions {
            return;
        }
        let Some(world) = runtime.particle_collision_world() else {
            return;
        };
        let mut frames = HashMap::new();
        self.visit_particles(runtime, |ctx, item, particle, view| {
            let response = particle.collision_mode();
            if !matches!(response, 0..=2) || newborns_only && view.collision.is_some() {
                return;
            }
            frames.insert(
                view.id,
                swept_contact(world.as_ref(), ctx, item, particle, view),
            );
        });
        if !frames.is_empty() {
            self.instances.apply_particle_collisions(frames);
        }
    }

    fn resolve_particle_motion_births(&self, runtime: &VfxRuntime) {
        if self.instances.needs_particle_motion_birth() {
            // visit_particles resolves the existing birth geometry and consumes
            // pending Numeric steps once. No shared random draw occurs here.
            self.visit_particles(runtime, |_, _, _, _| {});
        }
    }

    fn sync_powder_states(&self, runtime: &VfxRuntime) -> Result<(), String> {
        let mut slots = 0_usize;
        // Retail 30 Hz input reaches 364,000 ordinary slot updates in
        // fdd11a7c2f2f86e9. b7f552218e2611d5 needs 20,352,000 during prewarm.
        let mut operations = 500_000_usize;
        let mut prewarm_operations = super::powder::PREWARM_SLOT_LIMIT;
        let mut error = None;
        let mut states = self.powder_states.borrow_mut();
        let mut seen = HashSet::new();
        self.visit_particles(runtime, |ctx, item, definition, particle| {
            if !matches!(
                definition.particle_type,
                Some(ParticleType::Powder | ParticleType::Line)
            ) || !definition.simple_anim_enable
                || definition.simple.is_none()
            {
                return;
            }
            if error.is_some() {
                return;
            }
            let count = (definition.simple.as_ref().unwrap().create_count as i16).max(0) as usize;
            slots += count;
            if slots > trace::OPERATION_LIMIT {
                error = Some("staged playback: Powder slot budget".to_owned());
                return;
            }
            seen.insert(particle.id);
            let state = match states.entry(particle.id) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    let index = item.target_index as usize;
                    let simple = definition.simple.as_ref().unwrap();
                    let models = &runtime.file.models;
                    let allocation = if simple_model_gap(simple, models, false).is_some() {
                        let bytes = runtime
                            .simple_slot_captures
                            .as_ref()
                            .and_then(|captures| captures.0.get(&index))
                            .and_then(|list| list.get(&particle.id));
                        if let Some(reason) = simple_model_gap(simple, models, bytes.is_some()) {
                            error = Some(format!(
                                "Ptcl[{index}]: staged Smpl {reason} at instance {}",
                                particle.id
                            ));
                            return;
                        }
                        bytes.map(Vec::as_slice)
                    } else {
                        None
                    };
                    let random = particle
                        .client_particle
                        .and_then(|state| state.simple_slots);
                    entry.insert(runtime.new_powder_state(ctx, definition, allocation, random))
                }
            };
            let warm_steps: usize = particle
                .powder_prewarm
                .iter()
                .map(|update| super::powder::substeps(update.delta.max(0.0)))
                .sum();
            let frame_steps = super::powder::substeps(particle.input_delta.max(0.0));
            let warm_cost = count.saturating_mul(warm_steps);
            let frame_cost = count.saturating_mul(frame_steps);
            if warm_cost > prewarm_operations || frame_cost > operations {
                error = Some("staged playback: Powder substep budget".to_owned());
                return;
            }
            prewarm_operations -= warm_cost;
            operations -= frame_cost;
            let root_entry = self.roots.iter().enumerate().find(|(index, _)| {
                particle
                    .emitter_path
                    .first()
                    .is_some_and(|first| self.instances.root_id(*index) == Some(first.id))
            });
            let owner_seed = root_entry
                .filter(|(index, _)| self.instances.root_id(*index) == Some(particle.emitter_id))
                .map_or(particle.emitter_id, |(_, root)| root.seed);
            // +e8 invokes the slot loop separately for every prewarm step.
            // Replaying only their sum changes the 10-frame cap, f32 substeps,
            // lifetime resets and the local transform latched at each birth.
            let submitted_line = definition.supports_simple_line()
                && particle
                    .client_particle
                    .is_some_and(|p| p.simple_slots.is_some());
            for update in particle.powder_prewarm.iter().map(Some).chain([None]) {
                if update.is_none() && submitted_line {
                    // The ordinary Line writer updates its slots in draw order.
                    continue;
                }
                let mut random = update.and_then(|warm| warm.line_random);
                let mut update_ctx = *ctx;
                let mut update_animation = ctx.emitter_animation.clone();
                let frames = if let Some(update) = update {
                    if let Some((_, root)) = root_entry {
                        let Some(animation) = staged_emitter_animation(
                            runtime,
                            root.base,
                            &root.history,
                            root.direction,
                            root.seed,
                            &update.ancestor_path,
                        ) else {
                            continue;
                        };
                        update_animation = animation;
                        update_ctx.emitter_animation = &update_animation;
                        update_ctx.binder_base = update_animation.binder_base;
                    }
                    update_ctx.detached_parent = update.detached_parent;
                    update_ctx.age = update.curve_age;
                    update_ctx.cached_xyz = update.client_particle_xyz;
                    update_ctx.parameter_values = update.parameter_values;
                    update_ctx.client_injection = update
                        .client_injection
                        .as_ref()
                        .map(|cache| cache.displacement(ctx.motion.stored_velocity()));
                    update_ctx.total_age = update.curve_total_age;
                    update_ctx.gravity_offset = Some(update.gravity_offset);
                    if let Some(parent) = update.parent.as_ref() {
                        let ages = CurveAges {
                            local: parent.curve_age,
                            total: parent.curve_total_age,
                        };
                        update_ctx.emitter_now = update_animation.at_with_gravity_at(
                            parent.curve_age,
                            ages,
                            Some(parent.gravity_offset),
                        );
                        let components = EmitterComponents {
                            emitter: ctx.emitter_animation.emitter,
                            emitter_index: parent.definition,
                            instance_seed: owner_seed,
                            clock: update_animation.clock,
                            parent: update_animation.parent_components,
                            parameter_values: update_animation.parameter_values,
                            creation_angle: update_animation.creation_angle,
                        }
                        .at_ages(parent.curve_age, ages);
                        update_ctx.parent_components =
                            match coordinate_mode(item.parent_influence_coord) {
                                0 | 3 => ctx.parent_components,
                                2 | 8 => ParentComponents::Initial(components),
                                _ => ParentComponents::Initial(Components {
                                    scale: if item.influence_coord_scale {
                                        components.scale
                                    } else {
                                        [1.0; 3]
                                    },
                                    rotation: if item.influence_coord_rot {
                                        components.rotation
                                    } else {
                                        [0.0; 3]
                                    },
                                }),
                            };
                    }
                    update.delta.max(0.0)
                } else {
                    particle.input_delta.max(0.0)
                };
                if let Err(reason) = runtime.advance_powder_state(
                    &update_ctx,
                    item,
                    definition,
                    frames,
                    state,
                    random.as_mut(),
                ) {
                    error = Some(format!("Ptcl[{}]: staged Smpl {reason}", item.target_index));
                    return;
                }
            }
        });
        states.retain(|id, _| seen.contains(id));
        error.map_or(Ok(()), Err)
    }

    fn sync_model_number_states(&self, runtime: &VfxRuntime) {
        let mut states = self.model_number_state.borrow_mut();
        let mut random = self.client_random.borrow_mut();
        let mut seen = HashSet::new();
        for (root_index, _) in self.roots.iter().enumerate() {
            for instance in self.instances.particles(root_index) {
                let definition = &runtime.file.particles[instance.definition];
                let AvfxParticleData::Model {
                    model_number_random_value,
                    model_number_random_type,
                    ..
                } = &definition.data
                else {
                    continue;
                };
                seen.insert(instance.id);
                states.entry(instance.id).or_insert_with(|| {
                    // Shared Model constructor 1403eeab5 runs before the draw-time
                    // bShp split (1403f0814), including for morph particles.
                    let random_base = if *model_number_random_value > 0
                        && matches!(*model_number_random_type, 0..=2)
                    {
                        super::model_number_random_base_from_unit(
                            *model_number_random_value,
                            *model_number_random_type,
                            random.next_for_runtime(runtime),
                        )
                    } else {
                        0
                    };
                    ModelNumberState {
                        value: -1,
                        bucket: -1,
                        random_base,
                    }
                });
            }
        }
        states.retain(|id, _| seen.contains(id));
    }

    fn sample(
        &self,
        runtime: &VfxRuntime,
        depth_keys: Option<&HashMap<u64, u64>>,
        quads: &mut Vec<VfxQuad>,
        meshes: &mut Vec<VfxMeshInstance>,
    ) {
        let pending = self.draw_history_pending.get();
        let texture_pending = self.texture_draw_pending.get();
        let mut texture_draws = self.texture_draws.borrow_mut();
        let mut seen_texture_draws = HashSet::new();
        let mut simple_line_history = self.simple_line_history.borrow_mut();
        let mut polyline_history = self.polyline_history.borrow_mut();
        let mut model_number_state = self.model_number_state.borrow_mut();
        let mut client_random = self.client_random.borrow_mut();
        let mut seen_simple_lines = HashSet::new();
        let mut seen_polylines = HashSet::new();
        let mut powder_states = self.powder_states.borrow_mut();
        // Keep the independent Decal list out of ordinary priority/Depth sorting.
        // Input traversal order is retained within that list in every DwOT mode.
        let (mut submissions, independent): (Vec<_>, Vec<_>) = (0..self.roots.len())
            .flat_map(|index| {
                self.instances
                    .particles(index)
                    .map(move |particle| (index, particle))
            })
            .partition(|(_, particle)| {
                !matches!(
                    runtime.file.particles[particle.definition].particle_type,
                    Some(ParticleType::Decal | ParticleType::DecalRing)
                )
            });
        // Reverse changes only insertion order inside each priority bucket.
        if runtime.file.global.draw_order == 1 {
            submissions.reverse();
        }
        // Client 0x1403e5dac indexes the bucket with a signed definition byte.
        submissions.sort_by_key(|(_, particle)| {
            (
                runtime.file.particles[particle.definition].draw_priority as i8,
                depth_keys
                    .and_then(|keys| keys.get(&particle.id))
                    .copied()
                    .unwrap_or(0),
            )
        });
        // Each list has its own local command sequence. Their relative GPU
        // submission belongs to scene pass scheduling, not this enumeration.
        let mut ordinary_order = 0_u64;
        let mut independent_order = 0_u64;
        for (index, particle) in submissions.into_iter().chain(independent) {
            let root = &self.roots[index];
            // Properties use saved cache ages; gravity uses accumulated state.
            // Sampling must not advance either clock or motion.
            let clock = InstanceClock::new(-1.0, 1.0, 0, 0);
            let definition = &runtime.file.particles[particle.definition];
            if matches!(
                definition.particle_type,
                Some(ParticleType::ModelSkin | ParticleType::Dissolve)
            ) {
                continue;
            }
            let counter = if matches!(
                definition.particle_type,
                Some(ParticleType::Decal | ParticleType::DecalRing)
            ) {
                &mut independent_order
            } else {
                &mut ordinary_order
            };
            let order = *counter;
            *counter += 1;
            let particle_emitter = &runtime.file.emitters[particle.emitter_definition];
            let owner_seed = if Some(particle.emitter_id) == self.instances.root_id(index) {
                root.seed
            } else {
                particle.emitter_id
            };
            let Some(owner_animation) = staged_emitter_animation(
                runtime,
                root.base,
                &root.history,
                root.direction,
                root.seed,
                &particle.emitter_path,
            ) else {
                continue;
            };
            let owner_clock = owner_animation.clock;
            let owner_ages = CurveAges {
                local: particle.emitter_curve_age,
                total: particle.emitter_curve_total_age,
            };
            let owner_components = EmitterComponents {
                emitter: particle_emitter,
                emitter_index: particle.emitter_definition,
                instance_seed: owner_seed,
                clock: owner_clock,
                parent: owner_animation.parent_components,
                parameter_values: owner_animation.parameter_values,
                creation_angle: owner_animation.creation_angle,
            };
            let owner_now = owner_animation.at_with_gravity_at(
                particle.emitter_curve_age,
                owner_ages,
                Some(particle.emitter_gravity_offset),
            );
            let mesh = matches!(
                definition.particle_type,
                Some(ParticleType::Model | ParticleType::LightModel)
            );
            let draw_ages = CurveAges {
                local: particle.age,
                total: particle.total_age,
            };
            // Texture uniforms run before Model selection. Cache the submitted
            // input so separate geometry queries do not redraw or consume RNG.
            // Laser dimensions, Disc geometry and Polygon count are evaluated
            // before their textures. Windmill geometry remains separate.
            // Line caches endpoint colors and ordinary length, skipping TC1/TP.
            // Polyline's geometry precedes textures; its center width follows them.
            let cached_textures = if matches!(
                definition.particle_type,
                Some(
                    ParticleType::Quad
                        | ParticleType::Model
                        | ParticleType::LightModel
                        | ParticleType::Disc
                        | ParticleType::Laser
                        | ParticleType::Polygon
                        | ParticleType::Windmill
                        | ParticleType::Line
                        | ParticleType::Polyline
                )
            ) {
                seen_texture_draws.insert(particle.id);
                if texture_pending || !texture_draws.contains_key(&particle.id) {
                    if let Some(value) = particle.client_particle.and_then(|state| {
                        self.instances.particle_textures(
                            particle.definition,
                            state,
                            definition,
                            [particle.age, particle.total_age],
                        )
                    }) {
                        texture_draws.insert(particle.id, value);
                    }
                }
                texture_draws.get(&particle.id).copied()
            } else {
                None
            };

            let selected_model = matches!(
                &definition.data,
                AvfxParticleData::Model {
                    is_morph: false,
                    ..
                }
            )
            .then(|| {
                staged_model_index(
                    runtime,
                    definition,
                    draw_ages,
                    model_number_state
                        .get_mut(&particle.id)
                        .expect("staged Model state must be initialized at birth"),
                    &mut client_random,
                )
            });
            if (if mesh { meshes.len() } else { quads.len() }) >= runtime.max_quads {
                continue;
            }
            let item = &particle_emitter.particle_items[particle.item_index];
            let parent_birth_ages = CurveAges {
                local: particle.parent_curve_age,
                total: particle.parent_curve_total_age,
            };
            let Some(birth_animation) = staged_emitter_animation(
                runtime,
                root.base,
                &root.history,
                root.direction,
                root.seed,
                &particle.birth_path,
            ) else {
                continue;
            };
            let birth = birth_animation.at_with_gravity_at(
                particle.parent_curve_age,
                parent_birth_ages,
                Some(particle.parent_gravity_offset),
            );
            let world = birth.world();
            let parent_coord = coordinate_mode(item.parent_influence_coord);
            let inherited = match parent_coord {
                0 => ParentComponents::None,
                3 => ParentComponents::Initial(
                    EmitterComponents {
                        emitter: particle_emitter,
                        emitter_index: particle.emitter_definition,
                        instance_seed: owner_seed,
                        clock: birth_animation.clock,
                        parent: birth_animation.parent_components,
                        parameter_values: birth_animation.parameter_values,
                        creation_angle: birth_animation.creation_angle,
                    }
                    .at_ages(particle.parent_curve_age, parent_birth_ages),
                ),
                2 | 8 => ParentComponents::Initial(
                    owner_components.at_ages(particle.emitter_curve_age, owner_ages),
                ),
                _ => {
                    let value = owner_components.at_ages(particle.emitter_curve_age, owner_ages);
                    ParentComponents::Initial(Components {
                        scale: if item.influence_coord_scale {
                            value.scale
                        } else {
                            [1.0; 3]
                        },
                        rotation: if item.influence_coord_rot {
                            value.rotation
                        } else {
                            [0.0; 3]
                        },
                    })
                }
            };
            let parent_color = particle
                .parent_color
                .map_or(ParentColor::None, ParentColor::Initial);
            let Some((motion, shape_binding)) = staged_injection(
                &birth_animation,
                item,
                &particle,
                world,
                owner_animation.direction,
                owner_seed,
                &runtime.file.models,
            ) else {
                continue;
            };
            let history_path = particle.emitter_path.clone();
            let ctx = SpawnContext {
                collision_position: particle
                    .collision
                    .and_then(ParticleCollisionFrame::hit_position),
                cached_textures,
                cached_xyz: particle.client_particle_xyz,
                client_injection: particle
                    .client_injection
                    .as_ref()
                    .map(|cache| cache.displacement(motion.stored_velocity())),
                cached_color: Some(particle.color),
                parameter_values: particle.parameter_values,
                age: particle.curve_age,
                total_age: particle.curve_total_age,
                clock,
                gravity_offset: Some(particle.gravity_offset),
                motion,
                shape_binding,
                emitter: birth,
                emitter_now: owner_now,
                detached_parent: particle.detached_parent,
                binder_base: owner_animation.binder_base,
                emitter_animation: &owner_animation,
                root_transform_history: Some({
                    RootTransformHistory {
                        samples: &root.history,
                        sample_frame: self.elapsed_frames - (particle.age - particle.curve_age),
                        current_base: root.base,
                        file: &runtime.file,
                        path: &history_path,
                        direction: root.direction,
                        seed: root.seed,
                    }
                }),
                spawn_loop_age: particle.parent_curve_age,
                parent_color,
                revised_color: runtime.revised_color(),
                parent_components: inherited,
                creation_angle: item
                    .by_injection_angle
                    .map(|angle| angle * f32::from(particle.injection_ordinal)),
                seed: SplitMix64::seeded(
                    owner_seed,
                    particle.item_index as u64,
                    particle.id,
                    0x5054,
                )
                .next_u64(),
                create_index: particle.id,
            };
            let quad_start = quads.len();
            let mesh_start = meshes.len();
            if mesh {
                runtime.push_mesh_instance_at_selected(
                    &ctx,
                    item,
                    definition,
                    CurveAges {
                        local: particle.render_curve_age,
                        total: particle.render_curve_total_age,
                    },
                    draw_ages,
                    selected_model,
                    meshes,
                );
            } else {
                let cache_ages = CurveAges {
                    local: particle.render_curve_age,
                    total: particle.render_curve_total_age,
                };
                let draw_ages = CurveAges {
                    local: particle.age,
                    total: particle.total_age,
                };
                let history_polyline = if let AvfxParticleData::Polyline(data) = &definition.data
                    && polyline::needs_submitted_points(definition, data)
                {
                    seen_polylines.insert(particle.id);
                    let points = polyline_history.entry(particle.id).or_default();
                    if pending || points.is_empty() {
                        polyline::update_draw_history(
                            points,
                            runtime.weapon_cross_section(root.binder_target_selector(), data),
                            &ctx,
                            item,
                            definition,
                            data,
                            draw_ages,
                            || client_random.next_for_runtime(runtime),
                        );
                    }
                    polyline::draw_history(
                        points, &ctx, item, definition, data, draw_ages, cache_ages,
                    )
                } else {
                    None
                };
                if let Some(polyline) = history_polyline {
                    runtime.push_quad_at_with_polyline(
                        &ctx, item, definition, cache_ages, draw_ages, polyline, quads,
                    );
                } else if definition.particle_type == Some(ParticleType::Polyline) {
                    if matches!(
                        &definition.data,
                        AvfxParticleData::Polyline(data) if data.create_line_type == 0 && !polyline::needs_submitted_points(definition, data)
                    ) {
                        runtime.push_quad_at(&ctx, item, definition, cache_ages, draw_ages, quads);
                    } else {
                        continue;
                    }
                } else if definition.particle_type == Some(ParticleType::Powder)
                    && definition.simple_anim_enable
                {
                    if let Some(state) = powder_states.get(&particle.id) {
                        runtime.push_powder_with_state(&ctx, item, definition, Some(state), quads);
                    }
                } else if definition.supports_simple_line() {
                    let particle_id = particle.id;
                    if texture_pending
                        && particle
                            .client_particle
                            .is_some_and(|p| p.simple_slots.is_some())
                        && let Some(slots) = powder_states.get_mut(&particle.id)
                        && let Some((stream, _, _)) = &runtime.client_binder_random
                    {
                        stream
                            .with_mut(|random| {
                                runtime.advance_powder_state(
                                    &ctx,
                                    item,
                                    definition,
                                    particle.input_delta.max(0.0),
                                    slots,
                                    Some(random),
                                )
                            })
                            .expect("Line has no movement-triggered Powder update");
                    }
                    let state = powder_states.get(&particle.id);
                    let mut resolve = |slot: u64, position: [f32; 3], birth_delta| {
                        let generation = state
                            .and_then(|state| state.slots.get(slot as usize))
                            .map_or(0, |slot| slot.generation);
                        let key = (particle_id, slot);
                        seen_simple_lines.insert(key);
                        if pending {
                            let delta = simple_line_history
                                .get(&key)
                                .filter(|draw| draw.generation == generation)
                                .map_or(birth_delta, |draw| {
                                    std::array::from_fn(|axis| position[axis] - draw.position[axis])
                                });
                            simple_line_history.insert(
                                key,
                                SimpleLineDraw {
                                    position,
                                    delta,
                                    generation,
                                },
                            );
                            delta
                        } else {
                            simple_line_history
                                .get(&key)
                                .map_or([0.0; 3], |draw| draw.delta)
                        }
                    };
                    runtime.push_simple_line(
                        &ctx,
                        item,
                        definition,
                        state,
                        cache_ages,
                        Some(&mut resolve),
                        quads,
                    );
                } else {
                    runtime.push_quad_at(&ctx, item, definition, cache_ages, draw_ages, quads);
                }
            }
            for quad in &mut quads[quad_start..] {
                quad.draw_order = Some(order);
            }
            for mesh in &mut meshes[mesh_start..] {
                mesh.draw_order = Some(order);
            }
        }
        if texture_pending {
            texture_draws.retain(|id, _| seen_texture_draws.contains(id));
            self.texture_draw_pending.set(false);
        }
        if pending {
            polyline_history.retain(|id, _| seen_polylines.contains(id));
            simple_line_history.retain(|key, _| seen_simple_lines.contains(key));
            self.draw_history_pending.set(false);
        }
    }
}

fn zero(curve: &AvfxCurve) -> bool {
    curve.keys.iter().all(|key| key.z == 0.0)
}

fn supports_staged_sphere_model(
    data: &SphereModelEmitterData,
    has_shape_birth_stream: bool,
) -> bool {
    matches!(data.generate_method, 0..=7)
        && i32::from(data.divide_x as i8) > 0
        && i32::from(data.divide_y as i8) != 0
        && data.rotation.angles.iter().all(staged_shape_curve)
        && data.rotation.angles_random.iter().all(staged_first_curve)
        && staged_speed_curve(&data.injection_speed_random, has_shape_birth_stream)
}

/// Main shape curves are sampled at each staged birth (and by live bound
/// getters). Random companions need an instance-stable First coefficient or a
/// callback cache before staged playback can admit them.
fn staged_shape_curve(curve: &AvfxCurve) -> bool {
    curve.keys.iter().all(|key| key.z.is_finite())
}

fn staged_first_curve(curve: &AvfxCurve) -> bool {
    zero(curve) || (curve.random_type & 7 <= 2 && staged_shape_curve(curve))
}

fn staged_speed_curve(curve: &AvfxCurve, has_shape_birth_stream: bool) -> bool {
    staged_first_curve(curve) || has_shape_birth_stream && staged_shape_curve(curve)
}

fn supports_staged_cone(
    data: &crate::parser::ConeEmitterData,
    has_shape_birth_stream: bool,
) -> bool {
    let main = [
        &data.inner_size,
        &data.outer_size,
        &data.injection_speed,
        &data.injection_angle,
        &data.rotation.angles[0],
        &data.rotation.angles[1],
        &data.rotation.angles[2],
    ];
    let random = [
        &data.inner_size_random,
        &data.outer_size_random,
        &data.injection_angle_random,
        &data.rotation.angles_random[0],
        &data.rotation.angles_random[1],
        &data.rotation.angles_random[2],
    ];
    main.into_iter().all(|curve| staged_shape_curve(curve))
        && random.into_iter().all(staged_first_curve)
        && staged_speed_curve(&data.injection_speed_random, has_shape_birth_stream)
}

fn supports_staged_cone_model(
    data: &crate::parser::ConeModelEmitterData,
    has_shape_birth_stream: bool,
) -> bool {
    let main = [
        &data.radius,
        &data.injection_speed,
        &data.injection_angle,
        &data.rotation.angles[0],
        &data.rotation.angles[1],
        &data.rotation.angles[2],
    ];
    let random = [
        &data.radius_random,
        &data.injection_angle_random,
        &data.rotation.angles_random[0],
        &data.rotation.angles_random[1],
        &data.rotation.angles_random[2],
    ];
    matches!(data.generate_method, 0..=7)
        && i32::from(data.divide_x as i8) != 0
        && i32::from(data.divide_y as i8) != 0
        && main.into_iter().all(|curve| staged_shape_curve(curve))
        && random.into_iter().all(staged_first_curve)
        && staged_speed_curve(&data.injection_speed_random, has_shape_birth_stream)
}

fn supports_staged_cylinder_model(
    data: &crate::parser::CylinderModelEmitterData,
    has_shape_birth_stream: bool,
) -> bool {
    let main = [
        &data.length,
        &data.radius,
        &data.injection_speed,
        &data.rotation.angles[0],
        &data.rotation.angles[1],
        &data.rotation.angles[2],
    ];
    let random_rotation = [
        &data.rotation.angles_random[0],
        &data.rotation.angles_random[1],
        &data.rotation.angles_random[2],
    ];
    matches!(data.generate_method, 0..=7)
        && i32::from(data.divide_x as i8) != 0
        && main.into_iter().all(|curve| staged_shape_curve(curve))
        && staged_speed_curve(&data.injection_speed_random, has_shape_birth_stream)
        && random_rotation.into_iter().all(staged_first_curve)
}

fn supports_staged_model(
    data: &crate::parser::ModelEmitterData,
    has_shape_birth_stream: bool,
) -> bool {
    let main = [
        &data.injection_speed,
        &data.rotation.angles[0],
        &data.rotation.angles[1],
        &data.rotation.angles[2],
    ];
    let random = [
        &data.rotation.angles_random[0],
        &data.rotation.angles_random[1],
        &data.rotation.angles_random[2],
    ];
    matches!(data.generate_method, 0..=7)
        && main.into_iter().all(|curve| staged_shape_curve(curve))
        && staged_speed_curve(&data.injection_speed_random, has_shape_birth_stream)
        && random.into_iter().all(staged_first_curve)
}

fn supports_staged_model_geometry(
    data: &crate::parser::ModelEmitterData,
    models: &[crate::parser::VfxModelGeometry],
) -> bool {
    let Some(slot) = super::emitter_shape::model_slot(data, models.len()) else {
        return true;
    };
    let geometry = &models[slot];
    !geometry.emit_vertex_numbers.is_empty()
        && geometry.emit_vertex_numbers.iter().all(|index| {
            geometry
                .emit_vertices
                .get(*index as u16 as usize)
                .is_some_and(|vertex| {
                    vertex.position.into_iter().all(f32::is_finite)
                        && vertex.normal.into_iter().all(f32::is_finite)
                })
        })
}

fn supports_staged_simple_powder(
    particle: &AvfxParticle,
    models: &[crate::parser::VfxModelGeometry],
) -> bool {
    let (
        AvfxParticleData::Powder {
            use_character_movement,
            ..
        },
        Some(simple),
    ) = (&particle.data, &particle.simple)
    else {
        return false;
    };
    let position_type = simple.injection_position_type as i8;
    let direction_type = simple.injection_direction_type as i8;
    particle.particle_type == Some(ParticleType::Powder)
        && particle.simple_anim_enable
        && (!use_character_movement
            || (simple.create_interval_on_movement.is_finite()
                && simple.create_interval_on_movement > 0.0))
        && matches!(position_type, 0..=2)
        && matches!(direction_type, 0..=5)
        && matches!(simple.base_direction_type as i8, 0..=4)
        && simple_model_gap(simple, models, true).is_none()
}

fn simple_model_gap(
    simple: &crate::parser::AvfxParticleSimple,
    models: &[crate::parser::VfxModelGeometry],
    allow_retained_slots: bool,
) -> Option<&'static str> {
    let position_type = simple.injection_position_type as i8;
    let direction_type = simple.injection_direction_type as i8;
    let moving = simple.velocity_min != 0.0 || simple.velocity_max != 0.0;
    let source_required = position_type == 1 || (direction_type == 5 && moving);
    let injection_model_index = simple.injection_model_index as i8;
    let bind_model_index = simple.injection_vertex_bind_model_index as i8;
    // A missing descriptor leaves its scratch lanes intact. A present but
    // malformed vertex table is a separate input error.
    let missing = |index: i8| super::document_model_index(i32::from(index), models.len()).is_none();
    if source_required
        && (position_type == 2
            || (!staged_powder_model_geometry(models, injection_model_index as i32)
                && !(allow_retained_slots && missing(injection_model_index))))
    {
        return Some(if position_type == 1 {
            "model position (SIPT=1) requires an emission vertex or retained slot position"
        } else {
            "model direction (SIDT=5) requires an emission normal or retained slot normal"
        });
    }
    if position_type != 2
        && bind_model_index != -1
        && !staged_powder_model_geometry(models, bind_model_index as i32)
        && !(allow_retained_slots && missing(bind_model_index))
    {
        return Some("vertex binding (VBMN) requires an emission vertex or retained slot target");
    }
    None
}

fn staged_powder_model_geometry(
    models: &[crate::parser::VfxModelGeometry],
    model_index: i32,
) -> bool {
    let Some(index) = super::document_model_index(model_index, models.len()) else {
        return false;
    };
    let Some(geometry) = models.get(index) else {
        return false;
    };
    !geometry.emit_vertex_numbers.is_empty()
        && geometry.emit_vertex_numbers.iter().all(|number| {
            geometry
                .emit_vertices
                .get(*number as u16 as usize)
                .is_some_and(|vertex| {
                    vertex.position.into_iter().all(f32::is_finite)
                        && vertex.normal.into_iter().all(f32::is_finite)
                })
        })
}

fn validate_emitter(runtime: &VfxRuntime, index: usize) -> Result<(), String> {
    let file = &runtime.file;
    let has_shape_birth_stream = runtime.client_particle_curves.is_some();
    let particle_collision_world = runtime.particle_collision_world().is_some();
    let emitter = &file.emitters[index];
    trace::validate_staged(
        file,
        index,
        &mut vec![false; file.emitters.len()],
        0,
        particle_collision_world,
    )?;
    let direction_supported = !super::emitter_shape::uses_vertex_injection(emitter)
        || (emitter.injection_angle.iter().all(staged_shape_curve)
            && emitter
                .injection_angle_random
                .iter()
                .all(|curve| zero(curve) || has_shape_birth_stream && staged_shape_curve(curve)));
    let shape_supported = match (&emitter.emitter_type, &emitter.data) {
        (Some(EmitterType::Point), None | Some(AvfxEmitterData::None)) => true,
        (Some(EmitterType::Cone), Some(AvfxEmitterData::Cone(data))) => {
            supports_staged_cone(data, has_shape_birth_stream)
        }
        (Some(EmitterType::ConeModel), Some(AvfxEmitterData::ConeModel(data))) => {
            supports_staged_cone_model(data, has_shape_birth_stream)
        }
        (Some(EmitterType::CylinderModel), Some(AvfxEmitterData::CylinderModel(data))) => {
            supports_staged_cylinder_model(data, has_shape_birth_stream)
        }
        (Some(EmitterType::Model), Some(AvfxEmitterData::Model(data))) => {
            supports_staged_model(data, has_shape_birth_stream)
                && supports_staged_model_geometry(data, &file.models)
        }
        (Some(EmitterType::SphereModel), Some(AvfxEmitterData::SphereModel(data))) => {
            supports_staged_sphere_model(data, has_shape_birth_stream)
        }
        _ => false,
    };
    if !shape_supported || !direction_supported {
        return Err(format!(
            "Emit[{index}]: unsupported staged emitter shape or shape randomness"
        ));
    }
    for item in emitter.particle_items.iter().filter(|item| item.enabled) {
        let particle = &file.particles[item.target_index as usize];
        if particle.collision_mode() == 1 && runtime.client_particle_curves.is_none() {
            return Err(format!(
                "Ptcl[{}]: reflection requires the particle Numeric motion state",
                item.target_index
            ));
        }
        if matches!(
            particle.particle_type,
            Some(ParticleType::Model | ParticleType::LightModel)
        ) {
            let model_is_valid = match (&particle.particle_type, &particle.data) {
                // 1403efd10 rejects only a missing endpoint of the selected pair.
                (Some(ParticleType::Model), AvfxParticleData::Model { is_morph: true, .. }) => true,
                (Some(ParticleType::LightModel), AvfxParticleData::LightModel { model_index }) => {
                    super::document_model_index(*model_index, file.models.len())
                        .is_none_or(|index| file.models[index].draw.is_some())
                }
                (
                    Some(ParticleType::Model),
                    AvfxParticleData::Model {
                        model_indexes,
                        is_morph: false,
                        ..
                    },
                ) => model_indexes.iter().all(|&raw| {
                    super::document_model_index(raw, file.models.len())
                        .is_none_or(|index| file.models[index].draw.is_some())
                }),
                _ => false,
            };
            if !model_is_valid {
                return Err(format!(
                    "Ptcl[{}]: staged playback requires a supported static draw model pool",
                    item.target_index
                ));
            }
        }
        if particle.particle_type == Some(ParticleType::Polyline) {
            let supported = match &particle.data {
                AvfxParticleData::Polyline(data) => {
                    data.supports_history(particle) && matches!(data.create_line_type, 0 | 1)
                }
                _ => false,
            };
            if !supported {
                return Err(format!(
                    "Ptcl[{}]: unsupported staged Polyline history or binding mode",
                    item.target_index
                ));
            }
        }
        if matches!(
            particle.particle_type,
            Some(ParticleType::Decal | ParticleType::DecalRing)
        ) {
            let depth_type = match (&particle.particle_type, &particle.data) {
                (Some(ParticleType::Decal), AvfxParticleData::Decal(data)) => Some(data.ddtt),
                (Some(ParticleType::DecalRing), AvfxParticleData::DecalRing(data)) => {
                    Some(data.ddtt)
                }
                _ => None,
            };
            match depth_type {
                Some(0..=5) => {}
                Some(value) => {
                    return Err(format!(
                        "Ptcl[{}]: unsupported staged Decal DDTT={value}",
                        item.target_index
                    ));
                }
                None => {
                    return Err(format!(
                        "Ptcl[{}]: staged playback requires typed Decal data",
                        item.target_index
                    ));
                }
            }
        }
        // Model prefill reads retained slot data only when a particle is
        // constructed. Its allocation is keyed by that particular instance.
        let supported_simple_line = particle.supports_simple_line()
            && particle
                .simple
                .as_ref()
                .is_some_and(|s| simple_model_gap(s, &file.models, true).is_none());
        if particle.simple_anim_enable
            && !supported_simple_line
            && !supports_staged_simple_powder(particle, &file.models)
        {
            let movement_reason = match (&particle.data, &particle.simple) {
                (
                    AvfxParticleData::Powder {
                        use_character_movement: true,
                        ..
                    },
                    Some(simple),
                ) if !simple.create_interval_on_movement.is_finite()
                    || simple.create_interval_on_movement <= 0.0 =>
                {
                    Some("movement (bMV) requires a finite positive birth spacing (CIM)")
                }
                _ => None,
            };
            if let Some(reason) = movement_reason.or_else(|| {
                particle
                    .simple
                    .as_ref()
                    .and_then(|s| simple_model_gap(s, &file.models, true))
            }) {
                return Err(format!("Ptcl[{}]: staged Smpl {reason}", item.target_index));
            }
            return Err(format!(
                "Ptcl[{}]: unsupported staged Smpl configuration",
                item.target_index
            ));
        }
        if !matches!(coordinate_mode(item.parent_influence_coord), 0..=3 | 8) {
            return Err(format!(
                "Ptcl[{}]: unsupported staged PICd {}",
                item.target_index, item.parent_influence_coord
            ));
        }
    }
    Ok(())
}

fn validate_timeline_effector(
    file: &AvfxFile,
    index: i32,
    item_index: usize,
) -> Result<(), String> {
    let Some(index) = usize::try_from(signed_byte_index(index)).ok() else {
        return Ok(());
    };
    let effector = file
        .effectors
        .get(index)
        .ok_or_else(|| format!("Timeline[{item_index}]: invalid effector reference"))?;
    if effector.affect_other_vfx && !effector.supports_other_vfx() {
        return Err(format!(
            "Timeline[{item_index}]: staged playback excludes VFX-affecting effector"
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "playback_tests.rs"]
mod tests;
