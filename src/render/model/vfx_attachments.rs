mod dissolve;
pub(crate) use dissolve::PreparedDissolve;

use super::{
    ModelInstance, ModelRenderContext, SurfaceOverlayUniform, VfxAuraGpuTexture,
    VfxDocumentSortRange, VfxParticles, VfxTextureInput,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use super::vfx::{VfxParticleStyle, vfx_clip_fade};
use wgpu::util::DeviceExt;
use crate::assets::{
    AvfxParticle, AvfxParticleData, ModelSkeleton, SkeletonPose, VfxAuraTextureArrayRgba,
    VfxBindPoint, VfxBinderCameraSnapshot, VfxBinderTargetObjectSnapshot, VfxBinderTargetSnapshot, VfxCameraViewSnapshot,
    VfxClientBinderCurveDefaults, VfxClientColorCurveDefaults, VfxClientModelSkinCurveDefaults,
    VfxClientRandomState, VfxClientTrigMode, VfxDrawModel, VfxMeshInstance,
    VfxModelSkinCameraFacing, VfxModelSkinCharacterTargets, VfxModelSkinCreationOrder,
    VfxModelSkinInstance, VfxModelSkinSurface, VfxModelSkinTargetInput, VfxModelSkinTargetSnapshot,
    VfxFrameInputs, VfxPlayback, VfxQuad, VfxRuntime, VfxSharedRandomStream, ModelVfxAttachments,
};

/// Scene material parameters indexed by AVFX particle definition.
pub struct ParticleMaterials(Vec<(bool, VfxParticleStyle)>);
impl ParticleMaterials {
    pub fn prepare(file: &crate::assets::AvfxFile) -> Self {
        let global = &file.global;
        let global_fog = global.global_fog_enabled;
        let global_ambient = global.is_full_env_light;
        let global_directional = global.directional_light_source != 0
            || global.point_light_1 != 0
            || global.point_light_2 != 0
            || global.lts_enabled;
        let own_clip = global.is_clip_own_setting.then_some([
            global.near_clip_begin,
            global.near_clip_end,
            global.far_clip_begin,
            global.far_clip_end,
        ]);
        Self(
            file.particles
                .iter()
                .map(|p| {
                    (
                        p.is_apply_tone_map,
                        VfxParticleStyle {
                            fog: p.is_apply_fog || global_fog,
                            ambient_light: p.env_light_type != 0 || global_ambient,
                            directional_light: p.dir_light_type != 0 || global_directional,
                            clip_near: p
                                .clip_near_enable
                                .then_some([p.clip_near_start, p.clip_near_end]),
                            clip_far: p
                                .clip_far_enable
                                .then_some([p.clip_far_start, p.clip_far_end]),
                            clip_from_caster: p.clip_base_point == 1,
                            own_clip,
                            clip_fade: 1.0,
                        },
                    )
                })
                .collect(),
        )
    }
    pub fn sample(
        &self,
        particle_index: usize,
        position: [f32; 3],
        root: [f32; 3],
        camera: Option<[f32; 3]>,
    ) -> (bool, VfxParticleStyle) {
        let (tone, mut style) = self.0[particle_index];
        style.clip_fade = vfx_clip_fade(&style, position, root, camera);
        (tone, style)
    }
}

impl VfxParticles {
    pub fn clear_document_ranges(&mut self) {
        self.document_sort_ranges.clear();
    }
    pub fn register_document_range(
        &mut self,
        orders: std::ops::Range<u64>,
        position: [f32; 3],
        soft_key_offset: f32,
        registration_serial: u32,
    ) {
        if !orders.is_empty() {
            self.document_sort_ranges.push(VfxDocumentSortRange {
                order_start: orders.start,
                order_end: orders.end,
                position,
                soft_key_offset,
                registration_serial,
            });
        }
    }
}

/// Independently advanced mounts sharing one GPU batch, so DwPr ordering spans
/// all attachments and both geometry types.
pub struct ModelVfxParticles {
    particles: VfxParticles,
    samples: ModelVfxPlayback,
    dissolve_resources: Vec<PreparedDissolve>,
    active_dissolves: Vec<usize>,
    aura_resources: Vec<ModelVfxAuraResource>,
    aura_bindings: ModelVfxAuraBindings,
    aura_diagnostics: Vec<String>,
}

/// GPU objects tied to one model instance palette. The simulation and its
/// retained surface selections are owned by the Scene.
pub(crate) struct ResidentGpuBatch {
    pub diagnostics: Vec<crate::diagnostics::DiagnosticEvent>,
    pub surface_version: u64,
    pub particles: VfxParticles,
    auras: Vec<Option<ModelVfxAuraResource>>,
    active_auras: Vec<usize>,
    dissolves: Vec<PreparedDissolve>,
    active_dissolves: Vec<usize>,
}

impl ResidentGpuBatch {
    pub(crate) fn new(
        ctx: &ModelRenderContext,
        host: ModelSkinHost<'_>,
        surface_version: u64,
        mounts: std::sync::Arc<ModelVfxAttachments>,
        playback: &ModelVfxPlayback,
        entity: &crate::scene::Entity,
    ) -> Self {
        let (textures, models) = attachment_resources(&mounts);
        let mut uploaded = AuraTextureCache::new();
        let mut diagnostics = Vec::new();
        let inputs = playback.scene_surfaces.as_ref().map(|plan| plan.inputs.as_slice()).unwrap_or_default();
        // Preserve CPU indices when a device rejects an individual overlay.
        let auras = inputs.iter().map(|input| {
            ctx.upload_aura_inputs(&mut uploaded, vec![input.clone()], |bit, path| host.models[bit.trailing_zeros() as usize].iter().copied().find(|model| model.accepts_aura_target(path)),
                |index| &mounts.attachments[index].data.avfx_path, &mut diagnostics).pop()
        }).collect();
        let dissolves = mounts.attachments.iter().enumerate().flat_map(|(index, mount)| {
            ctx.prepare_dissolves(index, &mount.data.avfx_path, &mount.data.file, &mount.data.textures, &host, &mut diagnostics)
        }).collect();
        Self {
            particles: ctx.create_vfx_particles(&textures, &models),
            diagnostics: crate::render::api::surface_diagnostics(entity, diagnostics),
            surface_version, auras, dissolves,
            active_auras: Vec::new(), active_dissolves: Vec::new(),
        }
    }

    pub(crate) fn upload(
        &mut self, ctx: &ModelRenderContext, playback: &ModelVfxPlayback,
        time: f32, offsets: &HashMap<String, [f32; 3]>,
    ) {
        playback.upload_frame(ctx, &mut self.particles, &self.dissolves,
            &mut self.active_dissolves, time, |path| offsets.get(path).copied());
        self.active_auras.clear();
        if let Some(plan) = &playback.scene_surfaces {
            for selected in plan.bindings.selected_instances() {
                if let Some(resource) = &self.auras[selected.resource_index] {
                    resource.upload_instance(ctx, &selected.instance);
                    self.active_auras.push(selected.resource_index);
                }
            }
        }
    }

    pub(crate) fn auras(&self) -> impl Iterator<Item = &ModelVfxAuraResource> {
        self.active_auras.iter().filter_map(|&index| self.auras[index].as_ref())
    }

    pub(crate) fn dissolves(&self) -> impl Iterator<Item = &super::VfxDissolveResource> {
        self.active_dissolves.iter().map(|&index| &self.dissolves[index].gpu)
    }
}

/// A prepared per-definition Aura target.
pub struct ModelVfxAuraResource {
    // Logical MDL paths can repeat between hands (or between actors).
    pub(super) creation_order: Cell<Option<u64>>,
    pub(super) owner_palette: wgpu::BindGroup,
    pub attachment_index: usize,
    pub particle_index: usize,
    pub target_model_path: String,
    pub body_filter: u32,
    pub(crate) slot_bit: u8,
    pub(crate) target_list_index: Option<usize>,
    pub(crate) summon_index: Option<usize>,
    pub priority: u8,
    pub texture: VfxAuraGpuTexture,
    material_override: Option<AuraMaterialOverride>,
    pub sampler: wgpu::Sampler,
    pub(crate) overlay_bind_group: wgpu::BindGroup,
    pub(crate) uniform_buffer: wgpu::Buffer,
    pub(crate) fresnel_type: i32,
    pub(crate) current_uniform: Cell<SurfaceOverlayUniform>,
    pub(crate) current_camera_facing: Cell<Option<VfxModelSkinCameraFacing>>,
}

struct AuraMaterialOverride {
    device: wgpu::Device,
    groups: RefCell<HashMap<usize, (wgpu::BindGroup, wgpu::BindGroup)>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelVfxAuraInstance {
    pub resource_index: usize,
    pub instance: VfxModelSkinInstance,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct AuraBinding {
    resource_index: usize,
    instance_id: u64,
}

struct AuraTargetSlot {
    slot_bit: u8,
    target_model_path: String,
    priority: u8,
    binding: Option<AuraBinding>,
    binding_attachment_index: Option<usize>,
    creation_order: Option<u64>,
    last_instance: Option<VfxModelSkinInstance>,
    last_uniform: Option<SurfaceOverlayUniform>,
    last_camera_facing: Option<VfxModelSkinCameraFacing>,
}

#[derive(Clone, Copy)]
struct AuraCandidate<'a> {
    slot_bit: u8,
    target_model_path: &'a str,
    priority: u8,
    attachment_index: usize,
    creation_order: Option<u64>,
    binding: AuraBinding,
}

fn advance_aura_slots<'a>(
    slots: &mut Vec<AuraTargetSlot>,
    candidates: impl IntoIterator<Item = AuraCandidate<'a>>,
) {
    let mut highest: Vec<((&str, u8), u8, Option<(AuraBinding, usize, Option<u64>)>)> = Vec::new();
    for candidate in candidates {
        let key = (candidate.target_model_path, candidate.slot_bit);
        if let Some((_, priority, binding)) = highest
            .iter_mut()
            .find(|(target, _, _)| *target == key)
        {
            if candidate.priority > *priority {
                *priority = candidate.priority;
                *binding = Some((
                    candidate.binding,
                    candidate.attachment_index,
                    candidate.creation_order,
                ));
            } else if candidate.priority == *priority {
                if let Some((selected, attachment_index, creation_order)) = binding {
                    if let (Some(previous), Some(next)) =
                        (*creation_order, candidate.creation_order)
                    {
                        // QPC keys prefer earlier construction; strict equality
                        // retains the first binding. Host serials preserve order.
                        if next < previous {
                            *selected = candidate.binding;
                            *attachment_index = candidate.attachment_index;
                            *creation_order = Some(next);
                        }
                    } else if *attachment_index != candidate.attachment_index {
                        *binding = None;
                    } else if candidate.binding.instance_id < selected.instance_id {
                        *selected = candidate.binding;
                        *creation_order = candidate.creation_order;
                    }
                }
            }
        } else {
            highest.push((
                key,
                candidate.priority,
                Some((
                    candidate.binding,
                    candidate.attachment_index,
                    candidate.creation_order,
                )),
            ));
        }
    }
    for ((target, slot_bit), priority, binding) in highest {
        if let Some(slot) = slots
            .iter_mut()
            .find(|slot| slot.target_model_path == target && slot.slot_bit == slot_bit)
        {
            let earlier = binding.is_some_and(|(binding, attachment, order)| {
                match (order, slot.creation_order) {
                    (Some(next), Some(previous)) => next < previous,
                    _ => {
                        slot.binding_attachment_index == Some(attachment)
                            && slot
                                .binding
                                .is_some_and(|old| binding.instance_id < old.instance_id)
                    }
                }
            });
            if priority > slot.priority || (priority == slot.priority && earlier) {
                slot.priority = priority;
                slot.binding = binding.map(|(binding, _, _)| binding);
                slot.binding_attachment_index = binding.map(|(_, attachment, _)| attachment);
                slot.creation_order = binding.and_then(|(_, _, order)| order);
                slot.last_instance = None;
                slot.last_uniform = None;
                slot.last_camera_facing = None;
            }
        } else {
            slots.push(AuraTargetSlot {
                slot_bit,
                target_model_path: target.to_owned(),
                priority,
                binding: binding.map(|(binding, _, _)| binding),
                binding_attachment_index: binding.map(|(_, attachment, _)| attachment),
                creation_order: binding.and_then(|(_, _, order)| order),
                last_instance: None,
                last_uniform: None,
                last_camera_facing: None,
            });
        }
    }
}

struct AuraResourceTarget {
    slot_bit: u8,
    target_model_path: String,
    priority: u8,
    attachment_index: usize,
}

/// Production Aura target selection and last-parameter retention, without GPU
/// allocation. One coordinator belongs to one ModelVfxPlayback group.
/// Prepared input indexes must match that playback's output resource indexes.
#[derive(Default)]
pub struct ModelVfxAuraBindings {
    resources: Vec<AuraResourceTarget>,
    slots: Vec<AuraTargetSlot>,
    last_time: Option<f32>,
}

impl ModelVfxAuraBindings {
    pub fn from_prepared_inputs(inputs: &[ModelVfxAuraInput]) -> Self {
        Self {
            resources: inputs
                .iter()
                .map(|input| AuraResourceTarget {
                    slot_bit: input.slot_bit,
                    target_model_path: input.target_model_path.clone(),
                    priority: input.priority,
                    attachment_index: input.attachment_index,
                })
                .collect(),
            ..Default::default()
        }
    }

    fn from_resources(resources: &[ModelVfxAuraResource]) -> Self {
        Self {
            resources: resources
                .iter()
                .map(|resource| AuraResourceTarget {
                    slot_bit: resource.slot_bit,
                    target_model_path: resource.target_model_path.clone(),
                    priority: resource.priority,
                    attachment_index: resource.attachment_index,
                })
                .collect(),
            ..Default::default()
        }
    }

    pub fn update(&mut self, time: f32, playback: &ModelVfxPlayback) {
        self.note_time(time);
        if time.is_finite() && time >= 0.0 {
            self.sync(playback);
        }
    }

    /// Selected resources with their last successful parameters, including
    /// resources retained after source retirement or playback fallback.
    pub fn selected_instances(&self) -> Vec<ModelVfxAuraInstance> {
        self.slots
            .iter()
            .filter_map(|slot| {
                Some(ModelVfxAuraInstance {
                    resource_index: slot.binding?.resource_index,
                    instance: slot.last_instance?,
                })
            })
            .collect()
    }

    fn note_time(&mut self, time: f32) {
        if !time.is_finite() || time < 0.0 || self.last_time.is_some_and(|last| time < last) {
            self.slots.clear();
        }
        self.last_time = (time.is_finite() && time >= 0.0).then_some(time);
    }

    fn sync(&mut self, playback: &ModelVfxPlayback) {
        advance_aura_slots(
            &mut self.slots,
            playback
                .aura_observed_instances
                .iter()
                .filter_map(|active| {
                    self.resources
                        .get(active.resource_index)
                        .map(|resource| AuraCandidate {
                            slot_bit: resource.slot_bit,
                            target_model_path: &resource.target_model_path,
                            priority: resource.priority,
                            attachment_index: resource.attachment_index,
                            creation_order: active.instance.aura_creation_order,
                            binding: AuraBinding {
                                resource_index: active.resource_index,
                                instance_id: active.instance.instance_id,
                            },
                        })
                }),
        );
        for slot in &mut self.slots {
            let Some(binding) = slot.binding else {
                continue;
            };
            if let Some(active) = playback.aura_observed_instances.iter().find(|active| {
                active.resource_index == binding.resource_index
                    && active.instance.instance_id == binding.instance_id
            }) {
                slot.last_instance = Some(active.instance);
                slot.last_uniform = Some(model_skin_aura_uniform(&active.instance));
                slot.last_camera_facing = active.instance.aura_camera_facing;
            }
        }
    }
}

impl ModelVfxAuraResource {
    pub(super) fn material_group(&self, batch: usize, material: &super::MaterialBindings) -> Option<wgpu::BindGroup> {
        let bindings = self.material_override.as_ref()?;
        let (_, texture) = self.texture.separate.as_ref()?;
        let mut groups = bindings.groups.borrow_mut();
        if let Some((original, active)) = groups.get(&batch) && original == &material.group {
            return Some(active.clone());
        }
        let group = material.bind_aura(&bindings.device, texture);
        groups.insert(batch, (material.group.clone(), group.clone()));
        Some(group)
    }

    pub(crate) fn upload_instance(&self, context: &ModelRenderContext, instance: &VfxModelSkinInstance) {
        let uniform = model_skin_aura_uniform(instance);
        self.creation_order.set(instance.aura_creation_order);
        self.current_uniform.set(uniform);
        self.current_camera_facing.set(instance.aura_camera_facing);
        context.queue().write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
    }
}

fn model_skin_aura_uniform(instance: &VfxModelSkinInstance) -> SurfaceOverlayUniform {
    let mut aura_params = [[0.0; 4]; 16];
    aura_params[0] = instance.aura_color_begin;
    aura_params[1] = instance.aura_color_end;
    aura_params[2] = instance.aura_fresnel;
    aura_params[3][0] = instance.aura_fresnel_selector;
    aura_params[3][1] = instance.aura_sem;
    aura_params[3][2] = instance.aura_eem;
    aura_params[3][3] = instance.aura_distortion_power;
    aura_params[4] = instance.aura_color_combine;
    aura_params[5] = instance.aura_material_combine;
    aura_params[6] = instance.aura_combine_extras;
    aura_params[7] = instance.aura_uv_point_density;
    for (slot, rows) in instance.aura_texture_uv.iter().enumerate() {
        aura_params[8 + slot * 2] = rows[0];
        aura_params[9 + slot * 2] = rows[1];
    }
    for (index, control) in instance.aura_texture_controls.iter().enumerate() {
        aura_params[14][index] = f32::from_bits(*control);
    }
    // 140401b77 writes an integer enable bit, consumed by DXBC movc.
    aura_params[14][3] = f32::from_bits(u32::from(instance.aura_tc2_alpha_enabled != 0.0));
    aura_params[15][0] = instance.color[3];
    aura_params[15][1] = instance.aura_tc2_color_enabled;
    aura_params[15][2] = instance.aura_color_mix;
    // Preview-only active marker; the default overlay keeps this lane zero.
    aura_params[15][3] = 1.0;
    SurfaceOverlayUniform { aura_params }
}

#[cfg(test)]
fn aura_uniform_with_camera(
    uniform: SurfaceOverlayUniform,
    fresnel_type: i32,
    camera_position: [f32; 3],
    view_dir: [f32; 3],
    camera_facing: Option<VfxModelSkinCameraFacing>,
) -> Option<SurfaceOverlayUniform> {
    aura_uniform_with_camera_up(
        uniform,
        fresnel_type,
        camera_position,
        view_dir,
        None,
        camera_facing,
    )
}

fn aura_uniform_with_camera_up(
    mut uniform: SurfaceOverlayUniform,
    fresnel_type: i32,
    camera_position: [f32; 3],
    view_dir: [f32; 3],
    camera_up: Option<[f32; 3]>,
    camera_facing: Option<VfxModelSkinCameraFacing>,
) -> Option<SurfaceOverlayUniform> {
    match fresnel_type {
        1 => uniform.aura_params[2][..3].copy_from_slice(&camera_position),
        3 => {
            let facing = camera_facing?;
            let direction = match camera_up {
                Some(up) => facing.direction_with_camera_up(camera_position, view_dir, up)?,
                None => facing.direction_with_camera(camera_position, view_dir)?,
            };
            uniform.aura_params[2][..3].copy_from_slice(&direction);
        }
        _ => return None,
    }
    Some(uniform)
}

impl ModelVfxAuraResource {
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn uniform_with_camera(
        &self,
        camera_position: [f32; 3],
        view_dir: [f32; 3],
    ) -> Option<SurfaceOverlayUniform> {
        self.uniform_with_camera_up(camera_position, view_dir, None)
    }

    pub(crate) fn uniform_with_camera_up(
        &self,
        camera_position: [f32; 3],
        view_dir: [f32; 3],
        camera_up: Option<[f32; 3]>,
    ) -> Option<SurfaceOverlayUniform> {
        let uniform = aura_uniform_with_camera_up(
            self.current_uniform.get(),
            self.fresnel_type,
            camera_position,
            view_dir,
            camera_up,
            self.current_camera_facing.get(),
        )?;
        self.current_uniform.set(uniform);
        Some(uniform)
    }
}

pub(crate) type AuraTextureCache = HashMap<(usize, usize), Result<VfxAuraGpuTexture, super::VfxAuraTextureUploadError>>;

/// Render instances bound to the body, hands and first summoned-model slot.
pub(crate) struct ModelSkinHost<'a> {
    pub targets: &'a crate::assets::ModelVfxModelTargets,
    pub models: [&'a [&'a ModelInstance]; 4],
}

impl ModelRenderContext {
    pub fn create_model_vfx_particles(
        &self,
        model: &ModelInstance,
        data: &ModelVfxAttachments,
    ) -> ModelVfxParticles {
        self.create_model_vfx_particles_inner(&[model], ModelSkinHost { models: [&[model]; 4], targets: &data.model_skin_targets }, data, None, None, None)
    }

    /// Install camera inputs before constructing Binder and particle birth state.
    pub fn create_model_vfx_particles_with_camera(
        &self,
        model: &ModelInstance,
        data: &ModelVfxAttachments,
        camera: VfxBinderCameraSnapshot,
    ) -> Result<ModelVfxParticles, String> {
        camera.validate()?;
        for attachment in &data.attachments {
            local_camera(camera, model.mdl_preview_offset(&attachment.model_path)).validate()?;
        }
        Ok(self.create_model_vfx_particles_inner(&[model], ModelSkinHost { models: [&[model]; 4], targets: &data.model_skin_targets }, data, Some(camera), None, None))
    }

    /// Install the actual inverse view and viewport before Camera Binder birth.
    pub fn create_model_vfx_particles_with_camera_view(
        &self,
        model: &ModelInstance,
        data: &ModelVfxAttachments,
        view: VfxCameraViewSnapshot,
    ) -> Result<ModelVfxParticles, String> {
        self.create_model_vfx_particles_with_stream(&[model], ModelSkinHost { models: [&[model]; 4], targets: &data.model_skin_targets }, data, view, None)
    }

    /// A supplied stream is owned and rewound by the whole scene, not a mount.
    pub(crate) fn create_model_vfx_particles_with_stream(
        &self,
        models: &[&ModelInstance],
        host: ModelSkinHost<'_>,
        data: &ModelVfxAttachments,
        view: VfxCameraViewSnapshot,
        stream: Option<std::sync::Arc<super::document::ParticleStreams>>,
    ) -> Result<ModelVfxParticles, String> {
        view.validate()?;
        // Validate all model-local inputs and authored constructor fields before
        // allocating GPU resources or constructing any mounted playback tree.
        for attachment in &data.attachments {
            let local = local_camera_view(view, models.iter().find_map(|model| model.mdl_preview_offset(&attachment.model_path)));
            attachment
                .data
                .runtime()
                .with_preview_camera_host_rotation([0.0; 3])?
                .with_preview_camera_view(local)?;
        }
        Ok(self.create_model_vfx_particles_inner(models, host, data, None, Some(view), stream))
    }

    fn create_model_vfx_particles_inner(
        &self,
        models: &[&ModelInstance],
        host: ModelSkinHost<'_>,
        data: &ModelVfxAttachments,
        camera: Option<VfxBinderCameraSnapshot>,
        camera_view: Option<VfxCameraViewSnapshot>,
        stream: Option<std::sync::Arc<super::document::ParticleStreams>>,
    ) -> ModelVfxParticles {
        let (textures, particle_models) = attachment_resources(data);
        let target = |bit: u8, path: &str| host.models[bit.trailing_zeros() as usize].iter().copied().find(|model| model.accepts_aura_target(path));
        let (aura_inputs, mut aura_diagnostics) =
            model_skin_aura_inputs_for_surfaces(data, host.targets, |bit, path| target(bit, path).is_some());
        let aura_resources = self.upload_aura_inputs(&mut Default::default(), aura_inputs, target, |idx| &data.attachments[idx].data.avfx_path, &mut aura_diagnostics);
        let dissolve_resources: Vec<_> = data.attachments.iter().enumerate().flat_map(|(index, a)| {
            self.prepare_dissolves(index, &a.data.avfx_path, &a.data.file, &a.data.textures, &host, &mut aura_diagnostics)
        }).collect();
        ModelVfxParticles {
            particles: self.create_vfx_particles(&textures, &particle_models),
            samples: ModelVfxPlayback::new_with_inputs_and_stream(
                data,
                &aura_resources,
                &dissolve_resources,
                camera,
                camera_view,
                stream,
                |path| models.iter().find_map(|model| model.mdl_preview_offset(path)),
            ),
            dissolve_resources, active_dissolves: Vec::new(),
            aura_bindings: ModelVfxAuraBindings::from_resources(&aura_resources),
            aura_resources,
            aura_diagnostics,
        }
    }
    pub(crate) fn upload_aura_inputs<'m, 'p>(
        &self, uploaded: &mut AuraTextureCache, aura_inputs: Vec<ModelVfxAuraInput>,
        target: impl Fn(u8, &str) -> Option<&'m ModelInstance>,
        source_name: impl Fn(usize) -> &'p str,
        aura_diagnostics: &mut Vec<String>,
    ) -> Vec<ModelVfxAuraResource> {
        aura_inputs
            .into_iter()
            .filter_map(|input| {
                let owner = target(input.slot_bit, &input.target_model_path)?;
                if input.packed.separate.is_some() && !owner.accepts_separate_aura(&input.target_model_path, input.body_filter) {
                    aura_diagnostics.push(format!(
                        "{} Ptcl[{}] has no vacant binding for its independent Aura texture on {}",
                        source_name(input.attachment_index), input.particle_index, input.target_model_path
                    ));
                    return None;
                }
                let key = (input.attachment_index, input.particle_index);
                let texture = match uploaded.entry(key).or_insert_with(|| self.upload_vfx_aura_texture_array(&input.packed)) {
                    Ok(texture) => texture.clone(),
                    Err(error) => {
                        aura_diagnostics.push(format!(
                            "{} Ptcl[{}] Aura GPU upload: {error:?}",
                            source_name(input.attachment_index),
                            input.particle_index
                        ));
                        return None;
                    }
                };
                let mut descriptor = super::vfx::vfx_sampler_descriptor(input.border, input.filter);
                descriptor.label = Some("model ModelSkin Aura sampler");
                let sampler = self.device().create_sampler(&descriptor);
                let initial_uniform = SurfaceOverlayUniform {
                    aura_params: [[0.0; 4]; 16],
                };
                let uniform_buffer =
                    self.device()
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("model ModelSkin Aura uniform"),
                            contents: bytemuck::bytes_of(&initial_uniform),
                            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        });
                let overlay_bind_group =
                    self.device().create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("model ModelSkin Aura surface overlay"),
                        layout: self.surface_overlay_bind_group_layout(),
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: uniform_buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&texture.view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::Sampler(&sampler),
                            },
                            wgpu::BindGroupEntry { binding: 3, resource: texture.routing.as_entire_binding() },
                        ],
                    });
                Some(ModelVfxAuraResource {
                    creation_order: Cell::new(None),
                    owner_palette: owner.palette_identity().clone(),
                    attachment_index: input.attachment_index,
                    particle_index: input.particle_index,
                    target_model_path: input.target_model_path,
                    body_filter: input.body_filter,
                    slot_bit: input.slot_bit,
                    target_list_index: None,
                    summon_index: None,
                    priority: input.priority,
                    material_override: texture.separate.as_ref().map(|_| AuraMaterialOverride {
                        device: self.device().clone(),
                        groups: RefCell::default(),
                    }),
                    texture,
                    sampler,
                    overlay_bind_group,
                    uniform_buffer,
                    fresnel_type: input.fresnel_type,
                    current_uniform: Cell::new(initial_uniform),
                    current_camera_facing: Cell::new(None),
                })
            })
            .collect()
    }

}

impl ModelVfxParticles {
    /// Publish the instance and its local joint pose together; model paths only
    /// identify resources inside this instance's playback.
    pub fn set_instance_pose(&mut self, pose: Option<&SkeletonPose>, world: glam::Mat4) -> Result<(), String> {
        self.samples.set_instance_pose(pose, world)
    }
    #[cfg(feature = "gpu-tests")]
    pub(crate) fn sampled_quads(&self) -> &[VfxQuad] {
        &self.samples.quads
    }

    /// Queue a world-space preview camera for every owning MDL. Only position
    /// changes under the preview's per-MDL translation; facing stays unchanged.
    pub fn set_camera(
        &mut self,
        model: &ModelInstance,
        camera: VfxBinderCameraSnapshot,
    ) -> Result<(), String> {
        self.samples
            .set_camera(camera, |path| model.mdl_preview_offset(path))
    }

    /// Queue the complete preview view in each owning MDL's local space.
    pub fn set_camera_view(
        &mut self,
        model: &ModelInstance,
        view: VfxCameraViewSnapshot,
    ) -> Result<(), String> {
        self.samples
            .set_camera_view(view, |path| model.mdl_preview_offset(path))
    }

    /// Keep input history even when drawing is disabled or the surface is unavailable.
    pub fn advance_to(&mut self, time: f32) {
        self.observe_initial_aura(time);
        self.note_aura_time(time);
        self.samples.advance_to(time);
        self.sync_aura_slots();
    }
    // A first presentation can occur after a short-lived surface effect has
    // retired. Register its birth before processing that elapsed interval.
    fn observe_initial_aura(&mut self, time: f32) {
        if self.samples.last_input_time.is_none() && time.is_finite() && time > 0.
            && (!self.aura_resources.is_empty() || !self.dissolve_resources.is_empty())
        {
            self.note_aura_time(0.);
            self.samples.advance_to(0.);
            self.sync_aura_slots();
        }
    }

    /// Queue this owner's local bone pose for the next absolute-time update.
    /// Each MDL retains its own skeleton and Binder birth/current history.
    /// This is not a skinning matrix or a character-hand/world transform.
    pub fn set_attachment_pose(
        &mut self,
        model_path: &str,
        pose: &SkeletonPose,
    ) -> Result<(), String> {
        self.samples.set_attachment_pose(model_path, pose)
    }

    /// Supply external objects in the mounted Document's coordinate space.
    pub fn set_attachment_targets(
        &mut self, model_path: &str, targets: &[VfxBinderTargetObjectSnapshot],
    ) -> Result<(), String> {
        self.samples.set_attachment_targets(model_path, targets)
    }

    /// Attach an external target Timeline to this MDL's Document. Trigger
    /// numbers are one based; no implicit Time/Prepare or GPU update occurs.
    /// The next advancing preview timestamp processes the target. Restarting
    /// or seeking backwards discards external inputs rather than replaying them.
    pub fn trigger_attachment_document(
        &mut self,
        model_path: &str,
        scheduler_index: i32,
        trigger_number: i32,
    ) -> Result<bool, String> {
        self.samples
            .trigger_attachment_document(model_path, scheduler_index, trigger_number)
    }

    pub fn binding_diagnostics(&self) -> Vec<(&str, &str)> {
        self.samples
            .attachments
            .iter()
            .filter_map(|attachment| {
                attachment
                    .target_error
                    .as_deref()
                    .or(attachment.playback.fallback_reason())
                    .map(|reason| (attachment.model_path.as_str(), reason))
            })
            .collect()
    }

    pub fn update(&mut self, context: &ModelRenderContext, model: &ModelInstance, time: f32) {
        self.update_with_offset(context, &[model], time, |path| model.mdl_preview_offset(path));
    }

    /// As [`Self::update`], but a unified scene may own attachments from more
    /// than one draw instance. The caller supplies the combined preview offsets
    /// so an armor/standalone mount is not dropped merely because it is absent
    /// from the primary weapon MDL.
    pub fn update_with_offset(
        &mut self,
        context: &ModelRenderContext,
        models: &[&ModelInstance],
        time: f32,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) {
        if time.is_finite() && time >= 0.0 {
            self.samples.refresh_model_skin_targets(|path| models.iter().any(|model| {
                let palette = model.palette_identity();
                (model.accepts_aura_target(path) && self.aura_resources.iter()
                    .any(|r| r.target_model_path == path && &r.owner_palette == palette))
                    || (model.accepts_dissolve_target(path) && self.dissolve_resources.iter()
                        .any(|r| r.gpu.target_model_path == path && &r.gpu.owner_palette == palette))
            }));
        }
        self.observe_initial_aura(time);
        self.note_aura_time(time);
        self.samples.sample(time, self.particles.capacity(), &offset);
        self.samples.upload_frame(context, &mut self.particles, &self.dissolve_resources,
            &mut self.active_dissolves, time, offset);
        self.sync_aura_slots();
        for slot in &self.aura_bindings.slots {
            let (Some(binding), Some(uniform)) = (slot.binding, slot.last_uniform) else {
                continue;
            };
            let resource = &self.aura_resources[binding.resource_index];
            resource.creation_order.set(slot.creation_order);
            resource.current_uniform.set(uniform);
            resource.current_camera_facing.set(slot.last_camera_facing);
            context
                .queue()
                .write_buffer(&resource.uniform_buffer, 0, bytemuck::bytes_of(&uniform));
        }

    }


    pub fn particles(&self) -> &VfxParticles {
        &self.particles
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn active_dissolves(&self) -> impl Iterator<Item=&super::VfxDissolveResource> {
        self.active_dissolves.iter().map(|&index| &self.dissolve_resources[index].gpu)
    }

    pub fn aura_resources(&self) -> &[ModelVfxAuraResource] {
        &self.aura_resources
    }

    pub fn active_aura_instances(&self) -> &[ModelVfxAuraInstance] {
        &self.samples.aura_instances
    }

    fn note_aura_time(&mut self, time: f32) {
        self.aura_bindings.note_time(time);
    }

    fn sync_aura_slots(&mut self) {
        self.aura_bindings.sync(&self.samples);
    }

    /// The target retains an observed binding after the source instance dies
    /// or the preview switches this attachment to continuous fallback.
    /// Mounted documents share actual ModelSkin constructor order. Equal
    /// priority selects the earlier resource; equal keys retain the first bind.
    pub fn unambiguous_active_aura_resources(&self) -> Vec<&ModelVfxAuraResource> {
        self.aura_bindings
            .slots
            .iter()
            .filter_map(|slot| slot.binding)
            .filter_map(|binding| self.aura_resources.get(binding.resource_index))
            .collect()
    }

    /// Compatibility path for callers that can draw only one active Aura.
    pub fn unambiguous_active_aura_resource(&self) -> Option<&ModelVfxAuraResource> {
        let resources = self.unambiguous_active_aura_resources();
        if resources.len() == 1 {
            Some(resources[0])
        } else {
            None
        }
    }

    pub fn aura_diagnostics(&self) -> &[String] {
        &self.aura_diagnostics
    }
}

/// CPU-prepared Aura resource: a real target MDL, compatible rendered surface,
/// validated texture-array layers/mips and the authored sampler. Preparing
/// this resource does not assert GPU upload or client pixel equivalence.
#[derive(Clone)]
pub struct ModelVfxAuraInput {
    pub attachment_index: usize,
    pub particle_index: usize,
    pub target_model_path: String,
    pub body_filter: u32,
    pub(crate) slot_bit: u8,
    pub priority: u8,
    pub packed: std::sync::Arc<VfxAuraTextureArrayRgba>,
    pub border: [i32; 2],
    pub filter: i32,
    pub fresnel_type: i32,
}

fn model_skin_aura_sampler(particle: &AvfxParticle) -> Option<([i32; 2], i32)> {
    for texture in [
        particle.texture_color2.as_ref(),
        particle.texture_color3.as_ref(),
    ]
    .into_iter()
    .flatten()
    .filter(|texture| texture.enabled)
    {
        return Some((
            [texture.texture_border_u, texture.texture_border_v],
            texture.texture_filter,
        ));
    }
    particle
        .texture_distortion
        .as_ref()
        .filter(|texture| texture.enabled)
        .map(|texture| {
            (
                [texture.texture_border_u, texture.texture_border_v],
                texture.texture_filter,
            )
        })
}

/// Prepare Aura inputs without a GPU, using the same flattened draw eligibility
/// and surface/material checks as model-instance creation. Options must match
/// the model instance whose batches will receive the overlays.
pub fn prepare_model_vfx_aura_inputs<M: super::ModelRenderData + ?Sized>(
    model: &M,
    data: &ModelVfxAttachments,
    options: super::PreparedModelOptions,
) -> (Vec<ModelVfxAuraInput>, Vec<String>) {
    let flattened = super::instance::flatten_model_with_options_and_skeleton(model, options, None);
    model_skin_aura_inputs_for_surfaces(data, &data.model_skin_targets, |_, path| {
        flattened
            .draw_batches
            .iter()
            .any(|batch| batch.accepts_aura_target(path))
    })
}

#[cfg(test)]
fn model_skin_aura_inputs(data: &ModelVfxAttachments) -> (Vec<ModelVfxAuraInput>, Vec<String>) {
    model_skin_aura_inputs_for_surfaces(data, &data.model_skin_targets, |_, _| true)
}

fn model_skin_aura_inputs_for_surfaces(
    data: &ModelVfxAttachments,
    targets: &crate::assets::ModelVfxModelTargets,
    accepts: impl Fn(u8, &str) -> bool,
) -> (Vec<ModelVfxAuraInput>, Vec<String>) {
    let mut inputs = Vec::new();
    let mut diagnostics = Vec::new();
    for (attachment_index, attachment) in data.attachments.iter().enumerate() {
        let (prepared, notes) = prepare_file_aura_inputs(attachment_index,
            &attachment.data.avfx_path, &attachment.data.file, &attachment.data.textures,
            targets, &accepts);
        inputs.extend(prepared);
        diagnostics.extend(notes);
    }
    (inputs, diagnostics)
}

pub(crate) fn prepare_file_aura_inputs(
    attachment_index: usize,
    avfx_path: &str,
    file: &crate::assets::AvfxFile,
    textures: &[Option<crate::assets::VfxTextureRgba>],
    targets: &crate::assets::ModelVfxModelTargets,
    accepts: impl Fn(u8, &str) -> bool,
) -> (Vec<ModelVfxAuraInput>, Vec<String>) {
    let mut inputs = Vec::new();
    let mut diagnostics = Vec::new();
    for (particle_index, particle) in file.particles.iter().enumerate() {
        let AvfxParticleData::ModelSkin(model_skin) = &particle.data else {
            continue;
        };
        let flags = model_skin.aura_target as u32;
        for (bit, role, loaded) in [
            (1, "character", !targets.body.is_empty()),
            (2, "weapon", targets.weapon.is_some()),
            (4, "off hand", targets.off_hand.is_some()),
            (8, "summon", targets.summon.is_some()),
        ] {
            if flags & bit != 0 && !loaded {
                diagnostics.push(format!(
                    "{} Ptcl[{particle_index}] has no loaded Aura target for {role} (AuTT={})",
                    avfx_path, model_skin.aura_target
                ));
            }
        }
        if flags & 15 == 0 {
            diagnostics.push(format!(
                "{} Ptcl[{particle_index}] has no loaded Aura target for AuTT={}",
                avfx_path, model_skin.aura_target
            ));
        }
        let target_paths = targets
            .model_skin_target_paths(model_skin.aura_target)
            .filter(|(slot,path)| {
                if accepts(*slot,path) {
                    true
                } else {
                    diagnostics.push(format!(
                        "{} Ptcl[{particle_index}] has no compatible Aura surface in {}",
                        avfx_path, path
                    ));
                    false
                }
            })
            .collect::<Vec<_>>();
        if target_paths.is_empty() {
            continue;
        }
        let packed = match VfxAuraTextureArrayRgba::from_model_skin_particle(
            particle,
            textures,
        ) {
            Ok(packed) => packed,
            Err(error) => {
                diagnostics.push(format!(
                    "{} Ptcl[{particle_index}] Aura texture array: {error:?}",
                    avfx_path
                ));
                continue;
            }
        };
        // All three layers may be disabled. The neutral texture is constant
        // at every coordinate, so its sampler cannot change the Aura color.
        let (border, filter) = model_skin_aura_sampler(particle).unwrap_or(([0, 0], 0));
        let packed = std::sync::Arc::new(packed);
        inputs.extend(target_paths.into_iter().map(|(slot_bit, target_model_path)| ModelVfxAuraInput {
            attachment_index,
            particle_index,
            target_model_path: target_model_path.to_string(),
            slot_bit,
            body_filter: if slot_bit == 1 { flags & 0x3e0 } else { 0 },
            priority: file.global.a_pri as u8,
            packed: packed.clone(),
            border,
            filter,
            fresnel_type: model_skin.fresnel_type & 3,
        }));
    }
    (inputs, diagnostics)
}

fn attachment_resources(
    data: &ModelVfxAttachments,
) -> (Vec<Option<VfxTextureInput>>, Vec<VfxDrawModel>) {
    let mut textures = Vec::new();
    let mut models = Vec::new();
    for attachment in &data.attachments {
        let data = &attachment.data;
        textures.extend((0..data.file.texture_paths.len()).map(|index| {
            data.textures
                .get(index)
                .and_then(Option::as_ref)
                .map(VfxTextureInput::from)
        }));
        models.extend(
            data.file
                .models
                .iter()
                .map(|model| model.draw.clone().unwrap_or_default()),
        );
    }
    (textures, models)
}

fn local_camera(
    mut camera: VfxBinderCameraSnapshot,
    offset: Option<[f32; 3]>,
) -> VfxBinderCameraSnapshot {
    if let Some(offset) = offset {
        for (position, offset) in camera.position.iter_mut().zip(offset) {
            *position -= offset;
        }
    }
    camera
}

fn local_camera_view(
    mut view: VfxCameraViewSnapshot,
    offset: Option<[f32; 3]>,
) -> VfxCameraViewSnapshot {
    view.camera = local_camera(view.camera, offset);
    if let Some(offset) = offset {
        for (position, offset) in view.inverse_view.position.iter_mut().zip(offset) {
            *position -= offset;
        }
    }
    view
}

struct AttachmentRuntime {
    document: super::document::ActiveDocument,
    instance: Option<crate::assets::VfxBinderObjectSnapshot>,
    object_source: bool,
    has_binders: bool,
    local_transform: glam::Mat4,
    world_transform: glam::Mat4,
    document_matrix: Option<crate::assets::VfxBinderMatrix>,
    applied_document_matrix: Option<crate::assets::VfxBinderMatrix>,
    color: [f32; 4],
    speed: f32,
    materials: ParticleMaterials,
    model_path: String,
    bind_points: Vec<VfxBindPoint>,
    skeleton: Option<ModelSkeleton>,
    named_bones: Vec<(String, usize)>,
    targets: Option<Vec<VfxBinderTargetSnapshot>>,
    camera: Option<VfxBinderCameraSnapshot>,
    camera_view: Option<VfxCameraViewSnapshot>,
    requires_camera_view: bool,
    target_error: Option<String>,
    playback: VfxPlayback,
    soft_key_offset: f32,
    registration_serial: u32,
    aura_resource_indexes: HashMap<usize, Vec<usize>>,
    aura_resource_target_slots: HashMap<usize, u8>,
    texture_base: usize,
    texture_count: usize,
    model_base: usize,
    model_count: usize,
    particle_base: usize,
}

fn mat4_to_binder_matrix(m: glam::Mat4) -> crate::assets::VfxBinderMatrix {
    crate::assets::VfxBinderMatrix {
        basis: [m.x_axis, m.y_axis, m.z_axis].map(|v| v.truncate().to_array()),
        position: m.w_axis.truncate().to_array(),
    }
}

fn transform_binder_targets(
    targets: &mut [crate::assets::VfxBinderTargetSnapshot],
    transform: glam::Mat4,
) {
    if transform == glam::Mat4::IDENTITY {
        return;
    }
    for target in targets {
        target.matrix.position = transform.transform_point3(target.matrix.position.into()).into();
        for axis in &mut target.matrix.basis {
            *axis = transform.transform_vector3((*axis).into()).into();
        }
    }
}

fn mat4_to_binder_object(m: glam::Mat4) -> Result<crate::assets::VfxBinderObjectSnapshot, String> {
    if !m.is_finite() {
        return Err("VFX object transform must be finite".into());
    }
    let (scale, rotation, translation) = m.to_scale_rotation_translation();
    let object = crate::assets::VfxBinderObjectSnapshot {
        logical_position: None,
        position: translation.into(),
        quaternion: rotation.to_array(),
        scale: scale.into(),
    };
    object.validate()?;
    Ok(object)
}

/// Named Character selectors read the posed bone directly, without the MDL ElementId offset.
fn fixed_element_targets(
    points: &[VfxBindPoint],
) -> Result<Vec<crate::assets::VfxBinderTargetSnapshot>, String> {
    let matrices = points
        .iter()
        .map(VfxBindPoint::local_matrix)
        .collect::<Vec<_>>();
    VfxRuntime::bind_point_matrix_targets(points, &matrices)
}

fn named_bone_pose(
    names: &[(String, usize)],
    skeleton: &ModelSkeleton,
    pose: &SkeletonPose,
    world: glam::Mat4,
) -> HashMap<String, crate::assets::VfxBinderMatrix> {
    if names.is_empty() {
        return HashMap::new();
    }
    let matrices = crate::assets::skeleton::world_matrices(skeleton, pose);
    names
        .iter()
        .filter_map(|(name, index)| {
            let m = world * glam::Mat4::from_cols_array(matrices.get(*index)?);
            Some((
                name.clone(),
                crate::assets::VfxBinderMatrix {
                    basis: [m.x_axis, m.y_axis, m.z_axis].map(|v| v.truncate().to_array()),
                    position: m.w_axis.truncate().to_array(),
                },
            ))
        })
        .collect()
}

impl AttachmentRuntime {
    fn aura_instances(
        &self,
        instance: VfxModelSkinInstance,
    ) -> impl Iterator<Item = ModelVfxAuraInstance> + '_ {
        self.aura_resource_indexes
            .get(&instance.particle_index)
            .into_iter()
            .flatten()
            .copied()
            .filter(move |resource_index| {
                instance.aura_registered_target_slots.is_none_or(|mask| {
                    self.aura_resource_target_slots
                        .get(resource_index)
                        .is_some_and(|slot| mask & slot != 0)
                })
            })
            .map(move |resource_index| ModelVfxAuraInstance {
                resource_index,
                instance,
            })
    }

    fn texture_index(&self, index: i32) -> i32 {
        if index < 0 {
            return index;
        }
        // A positive invalid reference must still sample the fallback texture,
        // without aliasing another AVFX's slot or disabling its TC/TD layer.
        ((index as usize) < self.texture_count)
            .then(|| self.texture_base.checked_add(index as usize))
            .flatten()
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(i32::MAX)
    }
}

// The weapon preview owns one caster with prepared main/off-hand resources.
// These are preview identities, not game object handles or an IFY resolver.
fn preview_model_skin_input(
    paths: &[Vec<String>; 4],
    accepts: impl Fn(&str) -> bool,
) -> VfxModelSkinTargetInput {
    let surface = |index: usize| {
        paths[index].iter().any(|path| accepts(path)).then(|| VfxModelSkinSurface {
                identity: 1 << index,
                type_code: 3,
            })
    };
    VfxModelSkinTargetInput {
        listener_present: true,
        character: Some(VfxModelSkinCharacterTargets {
            // Model replacement creates new attachment playback/resources.
            generation: 1,
            surfaces: std::array::from_fn(surface),
        }),
        ..Default::default()
    }
}

/// CPU playback used by mounted GPU effects. Prepared Aura inputs retain
/// their list indexes as output resource indexes; actual GPU creation uses
/// the same constructor and updates. This does not create/upload GPU resources.
struct SceneSurfacePlan {
    inputs: Vec<ModelVfxAuraInput>,
    bindings: ModelVfxAuraBindings,
}

pub struct ModelVfxPlayback {
    scene_surfaces: Option<SceneSurfacePlan>,
    quad_tone: Vec<bool>,
    mesh_tone: Vec<bool>,
    quad_color: Vec<[f32; 4]>,
    mesh_color: Vec<[f32; 4]>,
    quad_styles: Vec<VfxParticleStyle>,
    mesh_styles: Vec<VfxParticleStyle>,
    random_stream: std::sync::Arc<VfxSharedRandomStream>,
    owns_stream: bool,
    model_skin_creation_order: std::sync::Arc<VfxModelSkinCreationOrder>,
    last_input_time: Option<f32>,
    model_skin_paths: [Vec<String>; 4],
    attachments: Vec<AttachmentRuntime>,
    document_sort_ranges: Vec<VfxDocumentSortRange>,
    aura_instances: Vec<ModelVfxAuraInstance>,
    aura_observed_instances: Vec<ModelVfxAuraInstance>,
    quads: Vec<VfxQuad>,
    meshes: Vec<VfxMeshInstance>,
    quad_scratch: Vec<VfxQuad>,
    mesh_scratch: Vec<VfxMeshInstance>,
}

impl ModelVfxPlayback {
    pub(crate) fn set_instance_pose(
        &mut self,
        pose: Option<&SkeletonPose>,
        world: glam::Mat4,
    ) -> Result<(), String> {
        if !world.is_finite() {
            return Err("instance world transform must be finite".into());
        }
        if self.attachments.is_empty() || self.attachments.iter().any(|a| a.has_binders) {
            let _ = mat4_to_binder_object(world)?;
        }
        for attachment in &mut self.attachments {
            let composed = world * attachment.local_transform;
            if !composed.is_finite() {
                return Err("composed attachment transform must be finite".into());
            }
            attachment.world_transform = world;
            if !attachment.has_binders {
                attachment.document_matrix = Some(mat4_to_binder_matrix(composed));
                continue;
            }
            if attachment.object_source {
                attachment.instance = Some(mat4_to_binder_object(composed)?);
            }
            let local_targets = if let Some(skeleton) = &attachment.skeleton {
                let rest;
                let pose = match pose.filter(|p| p.bone_count() == skeleton.bone_count()) {
                    Some(pose) => pose,
                    None => {
                        rest = SkeletonPose::rest_pose(skeleton);
                        &rest
                    }
                };
                if !attachment.named_bones.is_empty() {
                    attachment.playback.set_character_bones(named_bone_pose(
                        &attachment.named_bones,
                        skeleton,
                        pose,
                        composed,
                    ))?;
                }
                Some(crate::assets::bind_point_pose_targets(
                    &attachment.bind_points,
                    skeleton,
                    pose,
                )?)
            } else if attachment.targets.is_some() {
                Some(fixed_element_targets(&attachment.bind_points)?)
            } else {
                None
            };
            if let Some(mut targets) = local_targets {
                transform_binder_targets(&mut targets, composed);
                attachment.targets = Some(targets);
            }
        }
        Ok(())
    }

    /// Prepare the same surface identities and per-MDL layout used for drawing,
    /// without creating a GPU device or an instance palette.
    pub(crate) fn for_scene(
        mounts: &ModelVfxAttachments,
        offsets: &HashMap<String, [f32; 3]>,
        view: VfxCameraViewSnapshot,
        streams: std::sync::Arc<super::document::ParticleStreams>,
    ) -> Result<Self, String> {
        view.validate()?;
        for mount in &mounts.attachments {
            local_camera_view(view, offsets.get(&mount.model_path).copied()).validate()?;
        }
        Ok(Self::new_with_resource_indexes(mounts, true, [], None, Some(view), Some(streams),
            |path| offsets.get(path).copied()))
    }

    /// Rebind draw targets without rewinding any resident Document or its RNG.
    pub(crate) fn bind_scene_surfaces(
        &mut self,
        mounts: &ModelVfxAttachments,
        targets: &crate::assets::ModelVfxModelTargets,
        accepts: impl Fn(u8, &str, bool) -> bool,
        generation: u32,
    ) -> Result<Vec<String>, String> {
        let (inputs, diagnostics) = model_skin_aura_inputs_for_surfaces(mounts, targets,
            |slot, path| accepts(slot, path, true));
        let mut resources: Vec<_> = inputs.iter().map(|input| {
            (input.attachment_index, input.particle_index, input.target_model_path.as_str(), input.slot_bit)
        }).collect();
        for (attachment, mount) in mounts.attachments.iter().enumerate() {
            for (particle, definition) in mount.data.file.particles.iter().enumerate() {
                let AvfxParticleData::Dissolve(data) = &definition.data else { continue };
                for (slot, path) in targets.model_skin_target_paths(data.dissolve_target) {
                    if accepts(slot, path, false) {
                        resources.push((attachment, particle, path, slot));
                    }
                }
            }
        }
        self.model_skin_paths = Default::default();
        for attachment in &mut self.attachments {
            attachment.aura_resource_indexes.clear();
            attachment.aura_resource_target_slots.clear();
        }
        for (i, (attachment, particle, path, slot)) in resources.into_iter().enumerate() {
            let runtime = &mut self.attachments[attachment];
            runtime.aura_resource_indexes.entry(particle).or_default().push(i);
            runtime.aura_resource_target_slots.insert(i, slot);
            let paths = &mut self.model_skin_paths[slot.trailing_zeros() as usize];
            if !paths.iter().any(|p| p == path) { paths.push(path.to_owned()); }
        }
        let mut input = preview_model_skin_input(&self.model_skin_paths, |_| true);
        if let Some(character) = &mut input.character { character.generation = generation; }
        for (runtime, mount) in self.attachments.iter_mut().zip(&mounts.attachments) {
            if mount.data.file.particles.iter().any(|p| matches!(p.data, AvfxParticleData::ModelSkin(_) | AvfxParticleData::Dissolve(_))) {
                runtime.playback.set_model_skin_target_input(input)?;
            }
        }
        self.scene_surfaces = Some(SceneSurfacePlan {
            bindings: ModelVfxAuraBindings::from_prepared_inputs(&inputs),
            inputs,
        });
        Ok(diagnostics)
    }

    fn upload_frame(
        &self,
        context: &ModelRenderContext,
        particles: &mut VfxParticles,
        dissolves: &[PreparedDissolve],
        active_dissolves: &mut Vec<usize>,
        time: f32,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) {
        particles.scene_effects.clear();
        active_dissolves.clear();
        if time.is_finite() && time >= 0. {
            for (index, resource) in dissolves.iter().enumerate() {
                let attachment = &self.attachments[resource.attachment_index];
                let Some(offset) = offset(&attachment.model_path) else { continue };
                if attachment.playback.observed_dissolve_instances().any(|p| resource.upload(context, p, offset)) {
                    active_dissolves.push(index);
                }
            }
            for attachment in &self.attachments {
                if let Some(offset) = offset(&attachment.model_path) {
                    particles.append_scene_effects(attachment.registration_serial, &attachment.document, &attachment.playback, offset);
                }
            }
        }
        particles.document_sort_ranges.clone_from(&self.document_sort_ranges);
        particles.update_documents_with_styles(context, &self.quads, &self.quad_tone, &self.quad_color, &self.quad_styles);
        particles.update_mesh_documents_with_styles(context, &self.meshes, &self.mesh_tone, &self.mesh_color, &self.mesh_styles);
    }

    pub(crate) fn retain_scene_auras(&mut self, time: f32) {
        if let Some(mut surfaces) = self.scene_surfaces.take() {
            surfaces.bindings.update(time, self);
            self.scene_surfaces = Some(surfaces);
        }
    }

    pub fn from_prepared_aura_inputs(
        data: &ModelVfxAttachments,
        inputs: &[ModelVfxAuraInput],
        camera: Option<VfxBinderCameraSnapshot>,
        camera_view: Option<VfxCameraViewSnapshot>,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) -> Self {
        Self::new_with_resource_indexes(
            data,
            false,
            inputs.iter().enumerate().map(|(index, input)| {
                (
                    input.attachment_index,
                    input.particle_index,
                    index,
                    input.target_model_path.as_str(),
                    input.slot_bit,
                )
            }),
            camera,
            camera_view,
            None,
            offset,
        )
    }

    pub fn quads(&self) -> &[VfxQuad] {
        &self.quads
    }
    pub fn meshes(&self) -> &[VfxMeshInstance] {
        &self.meshes
    }
    pub fn aura_instances(&self) -> &[ModelVfxAuraInstance] {
        &self.aura_instances
    }
    pub fn observed_aura_instances(&self) -> &[ModelVfxAuraInstance] {
        &self.aura_observed_instances
    }
    pub fn random_state(&self) -> VfxClientRandomState {
        self.random_stream.snapshot()
    }
    pub fn fallback_reasons(&self) -> Vec<(&str, &str)> {
        self.attachments
            .iter()
            .filter_map(|attachment| {
                attachment
                    .target_error
                    .as_deref()
                    .or(attachment.playback.fallback_reason())
                    .map(|reason| (attachment.model_path.as_str(), reason))
            })
            .collect()
    }

    #[cfg(test)]
    fn new(data: &ModelVfxAttachments) -> Self {
        Self::new_with_aura_resources(data, &[])
    }

    #[cfg(test)]
    fn new_with_aura_resources(
        data: &ModelVfxAttachments,
        aura_resources: &[ModelVfxAuraResource],
    ) -> Self {
        Self::new_with_camera(data, aura_resources, None, |_| None)
    }

    #[cfg(test)]
    fn new_with_camera(
        data: &ModelVfxAttachments,
        aura_resources: &[ModelVfxAuraResource],
        camera: Option<VfxBinderCameraSnapshot>,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) -> Self {
        Self::new_with_inputs(data, aura_resources, camera, None, offset)
    }

    #[cfg(test)]
    fn new_with_inputs(
        data: &ModelVfxAttachments,
        aura_resources: &[ModelVfxAuraResource],
        camera: Option<VfxBinderCameraSnapshot>,
        camera_view: Option<VfxCameraViewSnapshot>,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) -> Self {
        Self::new_with_inputs_and_stream(data, aura_resources, &[], camera, camera_view, None, offset)
    }

    fn new_with_inputs_and_stream(
        data: &ModelVfxAttachments,
        aura_resources: &[ModelVfxAuraResource],
        dissolve_resources: &[PreparedDissolve],
        camera: Option<VfxBinderCameraSnapshot>,
        camera_view: Option<VfxCameraViewSnapshot>,
        stream: Option<std::sync::Arc<super::document::ParticleStreams>>,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) -> Self {
        Self::new_with_resource_indexes(
            data,
            false,
            aura_resources.iter().enumerate().map(|(index, resource)| {
                (
                    resource.attachment_index,
                    resource.particle_index,
                    index,
                    resource.target_model_path.as_str(),
                    resource.slot_bit,
                )
            }).chain(dissolve_resources.iter().enumerate().map(|(i,r)| (
                r.attachment_index, r.particle_index, aura_resources.len() + i, r.gpu.target_model_path.as_str(), r.slot_bit
            ))),
            camera,
            camera_view,
            stream,
            offset,
        )
    }

    // This constructor is shared by actual GPU resources and CPU verification
    // of preparation -> retained playback -> every surface's output packet.
    fn new_with_resource_indexes<'a>(
        data: &ModelVfxAttachments,
        dynamic_targets: bool,
        resources: impl IntoIterator<Item = (usize, usize, usize, &'a str, u8)>,
        camera: Option<VfxBinderCameraSnapshot>,
        camera_view: Option<VfxCameraViewSnapshot>,
        stream: Option<std::sync::Arc<super::document::ParticleStreams>>,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) -> Self {
        // Reproducible preview seed, not a live TLS snapshot. All mounts share
        // this stream in their input order, including constructors and REST.
        let owns_stream = stream.is_none();
        let streams = stream.unwrap_or_default();
        let random_stream = streams.rng.clone();
        let model_skin_creation_order = streams.aura_order.clone();
        let mut indexes = HashMap::<usize, HashMap<usize, Vec<usize>>>::new();
        let mut prepared_paths: [Vec<String>; 4] = Default::default();
        let mut resource_slots = HashMap::<usize, HashMap<usize, u8>>::new();
        for (attachment, particle, resource, path, slot_bit) in resources {
            let slot_paths = &mut prepared_paths[slot_bit.trailing_zeros() as usize];
            if !slot_paths.iter().any(|p| p == path) {
                slot_paths.push(path.to_owned());
            }
            resource_slots
                .entry(attachment)
                .or_default()
                .insert(resource, slot_bit);
            indexes
                .entry(attachment)
                .or_default()
                .entry(particle)
                .or_default()
                .push(resource);
        }
        let model_skin_paths = prepared_paths;
        let model_skin_input = preview_model_skin_input(&model_skin_paths, |_| true);
        let mut texture_base = 0;
        let mut model_base = 0;
        let mut particle_base = 0;
        let attachments = data
            .attachments
            .iter()
            .enumerate()
            .map(|(attachment_index, attachment)| {
                let texture_count = attachment.data.file.texture_paths.len();
                let model_count = attachment.data.file.models.len();
                let aura_resource_indexes = indexes.remove(&attachment_index).unwrap_or_default();
                let model_skin_indexes = if dynamic_targets { attachment.data.file.particles.iter().enumerate()
                    .filter_map(|(i, p)| matches!(p.data, AvfxParticleData::ModelSkin(_) | AvfxParticleData::Dissolve(_)).then_some(i))
                    .collect::<Vec<_>>() } else { aura_resource_indexes.keys().copied().collect() };
                let file = &attachment.data.file;
                let points = &attachment.data.bind_points;
                let fixed_elements = !points.is_empty()
                    && points.iter().all(|p| p.parent_bone.as_deref().unwrap_or("").is_empty())
                    && file.binders.iter().flat_map(|b| [&b.properties_start, &b.properties_goal])
                        .flatten().any(|p| p.bind_target_point_type == 3);
                let resolved = match &attachment.data.skeleton {
                    Some(skeleton) => Some(attachment
                        .data
                        .binder_targets_for_pose(&SkeletonPose::rest_pose(skeleton))),
                    None if fixed_elements => Some(fixed_element_targets(points)),
                    None => None,
                };
                let local_transform = attachment.local_transform.unwrap_or(glam::Mat4::IDENTITY);
                let has_local_transform = local_transform != glam::Mat4::IDENTITY;
                let has_binders = !file.binders.is_empty();
                let color = attachment
                    .color
                    .filter(|c| c.iter().all(|v| v.is_finite()))
                    .unwrap_or([1.0; 4]);
                let speed = attachment
                    .speed
                    .filter(|s| s.is_finite() && *s >= 0.0)
                    .unwrap_or(1.0);
                let (mut targets, mut target_error) = match resolved.transpose() {
                    Ok(targets) => (targets, None),
                    Err(error) => (Some(Vec::new()), Some(error)),
                };
                if has_local_transform && let Some(targets) = &mut targets {
                    transform_binder_targets(targets, local_transform);
                }
                let model_offset = offset(&attachment.model_path);
                let camera_view = camera_view.map(|view| local_camera_view(view, model_offset));
                let camera = camera_view
                    .map(|view| view.camera)
                    .or_else(|| camera.map(|camera| local_camera(camera, model_offset)));
                // Explicit preview baseline: current EXE initial image has
                // empty RanT=0, RGBA=1, XYZ random fallback=0. These are not a
                // capture of runtime-mutated globals or complete client RNG.
                let materials = ParticleMaterials::prepare(file);
                let mut source = VfxRuntime::with_bind_points(file, &attachment.data.bind_points)
                    .with_binder_listener(crate::assets::VfxBinderListener::Character)
                    .expect("resident Character listener has no external matrix")
                    .with_shared_model_skin_creation_order(&model_skin_creation_order)
                    .with_shared_client_random_stream(&random_stream, VfxClientTrigMode::Sse2)
                    .with_client_particle_constructor()
                    .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
                        empty_random_type: 0,
                        empty_rgba: [1.0; 4],
                    });
                let mut named_bones = Vec::new();
                if let Some(skeleton) = &attachment.data.skeleton {
                    for point in file.binders.iter().flat_map(|binder| [&binder.properties_start, &binder.properties_goal]).flatten() {
                        if point.bind_target_point_type == 3 && point.bind_point_id as u8 == 0
                            && !matches!(point.binder_name.as_str(), "" | "null")
                            && let Some(index) = skeleton.bone_index(&point.binder_name)
                            && !named_bones.iter().any(|(_, i)| *i == index)
                        {
                            named_bones.push((point.binder_name.clone(), index));
                        }
                    }
                    let pose = SkeletonPose::rest_pose(skeleton);
                    let bones = named_bone_pose(&named_bones, skeleton, &pose, local_transform);
                    if let Err(error) = source.set_character_bones(bones) {
                        target_error = Some(error);
                    }
                }
                let (document_matrix, applied_document_matrix) = if !has_binders {
                    if !local_transform.is_finite() {
                        target_error = Some("Document host matrix must be finite".into());
                        (None, None)
                    } else {
                        let doc = mat4_to_binder_matrix(local_transform);
                        if has_local_transform {
                            source = source
                                .with_document_matrix(doc)
                                .expect("finite attachment local transform");
                        }
                        (Some(doc), Some(doc))
                    }
                } else {
                    (None, None)
                };
                if attachment
                    .data
                    .file
                    .binders
                    .iter()
                    .any(|binder| matches!(binder.binder_type, 0..=4))
                {
                    source =
                        source.with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
                            empty_scalar_random_type: 0,
                            vector_random_fallback: [0.0; 3],
                        });
                }
                if !model_skin_indexes.is_empty() {
                    source = source.with_client_model_skin_curve_defaults(
                        VfxClientModelSkinCurveDefaults {
                            vector_random_fallback: [0.0; 3],
                        },
                    );
                    source = source.with_model_skin_target_snapshot(VfxModelSkinTargetSnapshot {
                        selector: -1,
                        input: model_skin_input,
                    });
                }
                let object_source = targets.is_some()
                    || attachment.data.file.binders.iter().any(|binder| {
                        [
                            binder.properties_start.as_ref(),
                            binder.properties_goal.as_ref(),
                        ]
                        .into_iter()
                        .flatten()
                        .any(|point| matches!(point.bind_target_point_type, 0..=2))
                    });
                let mut initial_instance = None;
                if object_source {
                    // Packets and bone targets are in the owner MDL's local
                    // space. Its object origin starts at local_transform (identity
                    // when unset); preview placement is applied once when copying output packets.
                    let initial_object = if has_local_transform {
                        match mat4_to_binder_object(local_transform) {
                            Ok(obj) => {
                                initial_instance = Some(obj);
                                obj
                            }
                            Err(error) => {
                                target_error = Some(error);
                                crate::assets::VfxBinderObjectSnapshot::IDENTITY
                            }
                        }
                    } else {
                        crate::assets::VfxBinderObjectSnapshot::IDENTITY
                    };
                    source = source
                        .with_binder_object_snapshot(initial_object)
                        .expect("finite model-local object origin");
                }
                if let Some(view) = camera_view {
                    // Preview MDLs have translation placement only. Their
                    // owner Euler rotation is zero, independent of skeleton
                    // poses, authored root revision and the orbit camera.
                    source = source
                        .with_preview_camera_host_rotation([0.0; 3])
                        .expect("finite model-local host rotation")
                        .with_preview_camera_view(view)
                        .expect("validated complete preview camera");
                } else if let Some(camera) = camera {
                    source = source
                        .with_binder_camera_snapshot(camera)
                        .expect("validated preview camera");
                }
                if let Some(targets) = &targets {
                    // Already validated; an invalid initial pose supplies an
                    // empty provider so it cannot silently create static roots.
                    source = source
                        .with_binder_target_snapshot(targets)
                        .expect("validated pose targets");
                }
                if object_source {
                    // This model preview has a caster and no target objects.
                    // Supply that empty host list explicitly: Point target mode
                    // uses the original single-caster/GenD fallback.
                    source = source
                        .with_binder_target_objects(&[])
                        .expect("empty preview target-object list");
                }
                let runtime = AttachmentRuntime {
                    document: streams.register(),
                    instance: initial_instance,
                    object_source,
                    has_binders,
                    local_transform,
                    world_transform: glam::Mat4::IDENTITY,
                    document_matrix,
                    applied_document_matrix,
                    color,
                    speed,
                    materials,
                    model_path: attachment.model_path.clone(),
                    bind_points: attachment.data.bind_points.clone(),
                    named_bones,
                    skeleton: attachment.data.skeleton.clone(),
                    targets,
                    camera,
                    camera_view,
                    requires_camera_view: attachment
                        .data
                        .file
                        .binders
                        .iter()
                        .any(|binder| binder.binder_type == 3),
                    target_error,
                    playback: VfxPlayback::new_with_model_surfaces(source, &model_skin_indexes),
                    soft_key_offset: attachment.data.file.global.soft_key_offset,
                    // The preview registers these mounts in input order. The
                    // client counter is global; its absolute value is unknown.
                    registration_serial: u32::try_from(attachment_index + 1).unwrap_or(u32::MAX),
                    aura_resource_indexes,
                    aura_resource_target_slots: resource_slots
                        .remove(&attachment_index)
                        .unwrap_or_default(),
                    texture_base,
                    texture_count,
                    model_base,
                    model_count,
                    particle_base,
                };
                texture_base += texture_count;
                model_base += model_count;
                particle_base += attachment.data.file.particles.len();
                runtime
            })
            .collect();
        Self {
            scene_surfaces: None,
            random_stream,
            owns_stream,
            quad_tone: Vec::new(),
            mesh_tone: Vec::new(),
            quad_color: Vec::new(),
            mesh_color: Vec::new(),
            quad_styles: Vec::new(),
            mesh_styles: Vec::new(),
            model_skin_creation_order,
            last_input_time: None,
            model_skin_paths,
            attachments,
            document_sort_ranges: Vec::new(),
            aura_instances: Vec::new(),
            aura_observed_instances: Vec::new(),
            quads: Vec::new(),
            meshes: Vec::new(),
            quad_scratch: Vec::new(),
            mesh_scratch: Vec::new(),
        }
    }

    pub fn refresh_model_skin_targets(&mut self, accepts: impl Fn(&str) -> bool) {
        let input = preview_model_skin_input(&self.model_skin_paths, accepts);
        for attachment in &mut self.attachments {
            if !attachment.aura_resource_indexes.is_empty() {
                attachment
                    .playback
                    .set_model_skin_target_input(input)
                    .expect("prepared attachment has an explicit ModelSkin host");
            }
        }
    }

    pub fn advance_to(&mut self, time: f32) {
        self.aura_instances.clear();
        self.aura_observed_instances.clear();
        if !time.is_finite() || time < 0.0 {
            return;
        }
        if self.last_input_time.is_some_and(|previous| time < previous) {
            if self.owns_stream {
                self.random_stream.reset();
                self.model_skin_creation_order.reset();
            }
            // Match initial construction order: ALL constructors precede any
            // input update. Interleaving reset+Time per mount changes First.
            for attachment in &mut self.attachments {
                let result = if let Some(view) = attachment.camera_view {
                    attachment
                        .playback
                        .reset_preview_camera_view(attachment.targets.as_deref(), view)
                } else {
                    attachment.playback.reset_preview_binder_sources(
                        attachment.targets.as_deref(),
                        attachment.instance,
                        attachment.camera,
                    )
                };
                if let Err(error) = result {
                    attachment.target_error = Some(error);
                }
            }
        }
        self.last_input_time = Some(time);
        for attachment in &mut self.attachments {
            let targets = attachment.targets.as_deref();
            let mut inputs = if let Some(view) = attachment.camera_view {
                VfxFrameInputs::default().sources(targets, attachment.instance).view(view).scene()
            } else if let Some(camera) = attachment.camera {
                VfxFrameInputs::default().sources(targets, attachment.instance).camera(camera).preview()
            } else {
                VfxFrameInputs::default().sources(targets, attachment.instance)
            };
            let doc_update = attachment
                .document_matrix
                .filter(|doc| Some(*doc) != attachment.applied_document_matrix);
            if let Some(doc) = doc_update {
                inputs = inputs.document_matrix(doc);
            }
            let attachment_time = time * attachment.speed;
            let updated = attachment.playback.update_to_with(attachment_time, inputs);
            if updated && let Some(doc) = doc_update {
                attachment.applied_document_matrix = Some(doc);
            }
            if !updated && (targets.is_some() || doc_update.is_some() || attachment.camera.is_some() || attachment.camera_view.is_some()) {
                attachment.target_error = attachment.playback.last_update_error().map(str::to_owned);
            }
            if updated {
                self.aura_instances.extend(
                    attachment
                        .playback
                        .model_skin_instances()
                        .into_iter()
                        .flat_map(|instance| attachment.aura_instances(instance)),
                );
                self.aura_observed_instances.extend(
                    attachment
                        .playback
                        .observed_model_skin_instances()
                        .into_iter()
                        .flat_map(|instance| attachment.aura_instances(instance)),
                );
            }
        }
    }

    pub fn set_camera(
        &mut self,
        camera: VfxBinderCameraSnapshot,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) -> Result<(), String> {
        camera.validate()?;
        if self
            .attachments
            .iter()
            .any(|attachment| attachment.requires_camera_view)
        {
            return Err("Camera Binder requires a complete preview view".into());
        }
        let cameras = self
            .attachments
            .iter()
            .map(|attachment| {
                let camera = local_camera(camera, offset(&attachment.model_path));
                camera.validate()?;
                Ok(camera)
            })
            .collect::<Result<Vec<_>, String>>()?;
        for (attachment, camera) in self.attachments.iter_mut().zip(cameras) {
            attachment.camera = Some(camera);
            attachment.camera_view = None;
        }
        Ok(())
    }

    pub fn set_camera_view(
        &mut self,
        view: VfxCameraViewSnapshot,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) -> Result<(), String> {
        view.validate()?;
        if self
            .attachments
            .iter()
            .any(|attachment| attachment.requires_camera_view && attachment.camera_view.is_none())
        {
            return Err("Camera Binder requires a complete view at initial construction".into());
        }
        let views = self
            .attachments
            .iter()
            .map(|attachment| {
                let view = local_camera_view(view, offset(&attachment.model_path));
                view.validate()?;
                Ok(view)
            })
            .collect::<Result<Vec<_>, String>>()?;
        for (attachment, view) in self.attachments.iter_mut().zip(views) {
            attachment.camera = Some(view.camera);
            attachment.camera_view = Some(view);
        }
        Ok(())
    }

    /// Publish the ordered target list before sampling the owner's next input.
    pub fn set_attachment_targets(
        &mut self, model_path: &str, targets: &[VfxBinderTargetObjectSnapshot],
    ) -> Result<(), String> {
        let attachment = self.attachments.iter_mut().find(|a| a.model_path == model_path)
            .ok_or("VFX model attachment not found")?;
        attachment.playback.set_binder_target_objects(targets)
    }

    pub fn set_attachment_pose(&mut self, path: &str, pose: &SkeletonPose) -> Result<(), String> {
        let attachment = self
            .attachments
            .iter_mut()
            .find(|attachment| attachment.model_path == path)
            .ok_or("VFX model attachment not found")?;
        let skeleton = attachment
            .skeleton
            .as_ref()
            .ok_or("VFX owner skeleton unavailable")?;
        let mut targets = crate::assets::bind_point_pose_targets(&attachment.bind_points, skeleton, pose)?;
        let composed = attachment.world_transform * attachment.local_transform;
        transform_binder_targets(&mut targets, composed);
        if !attachment.named_bones.is_empty() {
            attachment.playback.set_character_bones(named_bone_pose(&attachment.named_bones, skeleton, pose, composed))?;
        }
        attachment.targets = Some(targets);
        attachment.target_error = None;
        Ok(())
    }

    pub fn trigger_attachment_document(
        &mut self,
        path: &str,
        scheduler_index: i32,
        trigger_number: i32,
    ) -> Result<bool, String> {
        self.attachments
            .iter_mut()
            .find(|attachment| attachment.model_path == path)
            .ok_or("VFX model attachment not found")?
            .playback
            .trigger_document(scheduler_index, trigger_number)
    }


    pub fn sample(
        &mut self,
        time: f32,
        capacity: usize,
        offset: impl Fn(&str) -> Option<[f32; 3]>,
    ) {
        self.quads.clear();
        self.meshes.clear();
        self.quad_tone.clear();
        self.mesh_tone.clear();
        self.quad_color.clear();
        self.mesh_color.clear();
        self.quad_styles.clear();
        self.mesh_styles.clear();
        self.document_sort_ranges.clear();
        if !time.is_finite() || time < 0.0 {
            self.aura_instances.clear();
            self.aura_observed_instances.clear();
            return;
        }
        self.advance_to(time);
        let mut order_base = 0_u64;
        for attachment in &mut self.attachments {
            // Visibility and output capacity must not discard input updates.
            // Both geometry types consume the same simulation state.
            let Some(offset) = offset(&attachment.model_path) else {
                continue;
            };
            let clip_camera = attachment
                .camera_view
                .as_ref()
                .map(|view| view.camera.position)
                .or_else(|| attachment.camera.map(|camera| camera.position));
            if self.quads.len() >= capacity && self.meshes.len() >= capacity {
                continue;
            }
            attachment
                .playback
                .sample(&mut self.quad_scratch, &mut self.mesh_scratch);
            let order_span = self
                .quad_scratch
                .iter()
                .filter_map(|quad| quad.draw_order)
                .chain(self.mesh_scratch.iter().filter_map(|mesh| mesh.draw_order))
                .max()
                .map_or(0, |last| last.saturating_add(1));
            let root_position = (attachment.world_transform * attachment.local_transform)
                .w_axis
                .truncate()
                .to_array();
            let sort_position = [
                offset[0] + root_position[0],
                offset[1] + root_position[1],
                offset[2] + root_position[2],
            ];
            if order_span != 0 {
                self.document_sort_ranges.push(VfxDocumentSortRange {
                    order_start: order_base,
                    order_end: order_base.saturating_add(order_span),
                    position: sort_position,
                    soft_key_offset: attachment.soft_key_offset,
                    registration_serial: attachment.registration_serial,
                });
            }
            if self.quads.len() < capacity {
                self.quads.extend(
                    self.quad_scratch
                        .drain(..)
                        .take(capacity - self.quads.len())
                        .map(|mut quad| {
                            let (tone, style) = attachment.materials.sample(
                                quad.particle_index, quad.position, root_position, clip_camera,
                            );
                            self.quad_tone.push(tone);
                            self.quad_color.push(attachment.color);
                            self.quad_styles.push(style);
                            quad.draw_order = quad
                                .draw_order
                                .map(|order| order.saturating_add(order_base));
                            quad.particle_index += attachment.particle_base;
                            for (position, offset) in quad.position.iter_mut().zip(offset) {
                                *position += offset;
                            }
                            if offset != [0.; 3] && let Some(line) = quad.polyline.as_deref_mut() {
                                for point in line.positions[..usize::from(line.point_count)].iter_mut()
                                    .chain(line.weapon_edges.iter_mut().flatten().flatten()) {
                                    for axis in 0..3 { point[axis] += offset[axis]; }
                                }
                            }
                            quad.texture_indexes = quad
                                .texture_indexes
                                .map(|index| attachment.texture_index(index));
                            quad.texture_distortion_index =
                                attachment.texture_index(quad.texture_distortion_index);
                            quad.texture_palette_index =
                                attachment.texture_index(quad.texture_palette_index);
                            quad
                        }),
                );
            }
            if self.meshes.len() < capacity {
                self.meshes.extend(
                    self.mesh_scratch
                        .iter()
                        .filter(|mesh| {
                            mesh.model_index < attachment.model_count
                                && mesh.morph.is_none_or(|target| target.model_index < attachment.model_count)
                        })
                        .take(capacity - self.meshes.len())
                        .map(|mesh| {
                            let mut mesh = *mesh;
                            let (tone, style) = attachment.materials.sample(
                                mesh.particle_index, mesh.position, root_position, clip_camera,
                            );
                            self.mesh_tone.push(tone);
                            self.mesh_color.push(attachment.color);
                            self.mesh_styles.push(style);
                            mesh.draw_order = mesh
                                .draw_order
                                .map(|order| order.saturating_add(order_base));
                            for (position, offset) in mesh.position.iter_mut().zip(offset) {
                                *position += offset;
                            }
                            mesh.texture_indexes = mesh
                                .texture_indexes
                                .map(|index| attachment.texture_index(index));
                            mesh.texture_distortion_index =
                                attachment.texture_index(mesh.texture_distortion_index);
                            mesh.texture_palette_index =
                                attachment.texture_index(mesh.texture_palette_index);
                            mesh.texture_normal_index =
                                attachment.texture_index(mesh.texture_normal_index);
                            mesh.reflection_texture_index =
                                attachment.texture_index(mesh.reflection_texture_index);
                            mesh.particle_index += attachment.particle_base;
                            mesh.model_index += attachment.model_base;
                            if let Some(target) = &mut mesh.morph {
                                target.model_index += attachment.model_base;
                            }
                            mesh
                        }),
                );
            }
            // A hole between Documents stops compatible GPU instances from
            // being merged into a range that cannot later be reordered.
            order_base = order_base.saturating_add(order_span).saturating_add(1);
        }
    }
}

#[cfg(test)]
#[path = "vfx_attachments_tests.rs"]
mod tests;
