//! Public CPU/GPU boundary: `Scene` owns runtime state, `Assets` owns immutable
//! CPU content, and `Renderer` owns the device plus reusable GPU caches.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::Mat4;

use crate::assets::formats::havok::skeleton::SkeletonInverseBindCache;
use crate::assets::{AssetError, Assets};
use crate::scene::{InstanceId, Scene, SceneId};

use super::capabilities::{RenderCapabilities, RenderSettingValue, default_render_capabilities};
use super::model::{
    GpuModelAsset, ModelCacheKey, ModelInstance, ModelRenderContext, ModelRenderOptions, ResidentGpuBatch,
};

pub use crate::scene::protocol::CameraState as Camera;

/// Typed error returned by [`Renderer`].
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("frame needs {bytes}/{limit} offscreen bytes and {color}/{color_limit} color bytes per sample after fallback")]
    FrameBudget {
        bytes: u64,
        limit: u64,
        color: u32,
        color_limit: u32,
    },
    #[error("device limits below renderer requirements")]
    InsufficientLimits,
    #[error("MSAA sample count must be 1 or 4 (got {0})")]
    UnsupportedMsaa(u32),
    #[error("asset cache budget must be non-zero")]
    InvalidCacheBudget,
    #[error("invalid render frame (zero viewport or non-finite camera parameter)")]
    InvalidFrame,
    #[error("invalid solid scene background color: {0}")]
    InvalidBackgroundColor(String),
    #[error("unknown render setting: {0}")]
    UnknownSetting(String),
    #[error("invalid value for render setting `{id}`: {reason}")]
    InvalidSettingValue { id: String, reason: String },
    #[error(transparent)]
    Asset(#[from] AssetError),
    #[error(transparent)]
    Scene(#[from] crate::scene::SceneError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RendererOptions {
    pub msaa_samples: u32,
    /// Budget for cached geometry and unique material textures. The newest model
    /// stays cached even when it exceeds the budget. Live instances retain their assets.
    pub asset_cache_budget_bytes: u64,
    /// Whether the underlying adapter is a CPU/software fallback renderer
    /// (for example WebGPU `isFallbackAdapter`, SwiftShader, llvmpipe, lavapipe,
    /// WARP, or `wgpu::DeviceType::Cpu`). When true, `QualityTier::Auto` resolves
    /// directly to `QualityTier::Low` with 1x MSAA while explicit `High`/`Medium`/`Low`
    /// overrides remain active.
    pub software_fallback: bool,
}

impl Default for RendererOptions {
    fn default() -> Self {
        Self {
            msaa_samples: 1,
            // Sampled weapon items are roughly 200-450 MiB of textures each.
            // 2 GiB keeps several recent items resident without making Web
            // hosts accept an unnecessarily large default.
            asset_cache_budget_bytes: 2 * 1024 * 1024 * 1024,
            software_fallback: false,
        }
    }
}

impl RendererOptions {
    /// Mark `software_fallback` when `wgpu::AdapterInfo` identifies a CPU/software adapter.
    pub fn with_adapter_info(mut self, info: &wgpu::AdapterInfo) -> Self {
        self.software_fallback |= super::DeviceCapabilities::is_software_adapter(info);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderFrame {
    pub camera: Camera,
    pub viewport: [u32; 2],
    pub options: ModelRenderOptions,
}

impl Default for RenderFrame {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            viewport: [640, 480],
            options: ModelRenderOptions::default(),
        }
    }
}

impl RenderFrame {
    fn options_for_scene(&self, scene: &Scene) -> Result<ModelRenderOptions, RenderError> {
        let mut options = self.scene_options(scene.environment())?;
        options.weather = options.weather.or(scene.weather());
        Ok(options)
    }

    /// Frame-level background and non-default lighting values override the scene.
    pub(crate) fn scene_options(&self, environment: &crate::scene::SceneEnvironment) -> Result<ModelRenderOptions, RenderError> {
        use crate::scene::BackgroundMode;

        let mut options = self.options;
        options.camera_roll = self.camera.roll;
        if options.background_color.is_none() {
            options.background_color = match environment.background.mode {
                BackgroundMode::Studio => None,
                BackgroundMode::Transparent => Some([0.; 4]),
                BackgroundMode::Solid => {
                    let color = environment.background.color.trim();
                    let hex = color.strip_prefix('#').unwrap_or(color);
                    let invalid = || RenderError::InvalidBackgroundColor(color.to_owned());
                    if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
                        return Err(invalid());
                    }
                    let value = u32::from_str_radix(hex, 16).map_err(|_| invalid())?;
                    let rgb = match hex.len() {
                        3 => [8, 4, 0].map(|shift| (((value >> shift) & 15u32) * 17) as u8),
                        6 => [16, 8, 0].map(|shift| ((value >> shift) & 255u32) as u8),
                        _ => return Err(invalid()),
                    }.map(crate::color::srgb_to_linear);
                    Some([rgb[0], rgb[1], rgb[2], 1.])
                }
            };
        }
        let defaults = ModelRenderOptions::default();
        if options.local_lights.is_none() && !environment.lighting.local_lights.is_empty() {
            options.local_lights = Some(environment.lighting.local_lights);
        }
        if options.light_yaw == defaults.light_yaw {
            options.light_yaw = environment.lighting.yaw;
        }
        if options.key_light_intensity == defaults.key_light_intensity {
            options.key_light_intensity = environment.lighting.key;
        }
        if options.ambient_intensity == defaults.ambient_intensity {
            options.ambient_intensity = environment.lighting.ambient;
        }
        Ok(options)
    }
}

/// Geometry and material texture counters. Sizes include each resident mip level
/// and compressed block; driver allocation padding is implementation-specific.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RendererStats {
    pub asset_cache_hits: u64,
    pub asset_cache_misses: u64,
    pub asset_cache_evictions: u64,
    /// Geometry and material texture bytes uploaded over this renderer's lifetime.
    pub uploaded_bytes: u64,
    /// Material texture bytes uploaded on cache misses, including each mip level.
    pub uploaded_texture_bytes: u64,
    /// Geometry and unique texture bytes retained by the model LRU.
    pub cached_gpu_bytes: u64,
    pub live_instances: u64,
    /// Material texture lookups that reused an existing device upload.
    pub texture_cache_hits: u64,
    pub texture_cache_misses: u64,
    /// Unique material textures held by live bindings or cached models.
    pub live_textures: u64,
    pub live_texture_bytes: u64,
}

struct InstanceState {
    key: ModelCacheKey,
    instance: ModelInstance,
    inverse: SkeletonInverseBindCache,
    world: Option<(Mat4, glam::Vec3)>,
    terrain_plate_edges: crate::assets::model::TerrainPlateEdges,
    pose_revision: u64,
    resident: Option<ResidentGpuBatch>,
}

/// Long-lived GPU renderer. It borrows a CPU scene for each frame and caches
/// immutable model assets by content identity across scene switches.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    context: ModelRenderContext,
    lod_override: Option<u8>,
    shadows_enabled: bool,
    ssao_enabled: bool,
    dof_enabled: bool,
    lens: super::DepthOfField,
    taa_enabled: bool,
    color_grade_strength: f32,
    custom_lut: Option<std::sync::Arc<super::ColorLut>>,
    vision_luts: [Option<std::sync::Arc<super::ColorLut>>; 3],
    options: RendererOptions,
    asset_cache: HashMap<ModelCacheKey, std::sync::Arc<GpuModelAsset>>,
    // An address is indexed only while at least one cached model owns its Arc.
    cached_texture_references: HashMap<usize, usize>,
    lru: VecDeque<ModelCacheKey>,
    instances: HashMap<(SceneId, InstanceId), InstanceState>,
    action_batches: HashMap<InstanceId, (u64, Option<u64>, super::action::ActionGpuBatch)>,
    history_clock: Option<(u64, u64)>,
    active_scene: Option<SceneId>,
    stats: RendererStats,
}

pub(super) fn surface_diagnostics(
    entity: &crate::scene::Entity,
    notes: Vec<String>,
) -> Vec<crate::diagnostics::DiagnosticEvent> {
    use crate::diagnostics::{DiagnosticCode, DiagnosticDomain, DiagnosticEvent};
    let mut reported = HashSet::new();
    notes.into_iter().filter_map(|message| {
        if !reported.insert(message.clone()) { return None }
        Some(DiagnosticEvent::warning(DiagnosticDomain::Render, DiagnosticCode::RenderFallback, message)
            .with_entity(entity.name.clone().unwrap_or_else(|| entity.id.0.to_string())))
    }).collect()
}

impl Renderer {
    /// Minimum WebGPU limits required by [`Renderer`], clamped to `adapter_limits`.
    pub fn required_limits(adapter_limits: wgpu::Limits) -> wgpu::Limits {
        ModelRenderContext::required_limits(adapter_limits)
    }

    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        options: RendererOptions,
    ) -> Result<Self, RenderError> {
        if !matches!(options.msaa_samples, 1 | 4) {
            return Err(RenderError::UnsupportedMsaa(options.msaa_samples));
        }
        if options.asset_cache_budget_bytes == 0 {
            return Err(RenderError::InvalidCacheBudget);
        }
        let limits = device.limits();
        if limits.max_sampled_textures_per_shader_stage < 16 || limits.max_samplers_per_shader_stage < 16
            || limits.max_storage_buffers_per_shader_stage < 4 || limits.max_storage_textures_per_shader_stage < 2
            || limits.max_color_attachment_bytes_per_sample < 16 {
            return Err(RenderError::InsufficientLimits);
        }
        let mut context = ModelRenderContext::new_with_msaa(
            device.clone(),
            queue.clone(),
            format,
            options.msaa_samples,
        );
        context.set_software_fallback(options.software_fallback);
        Ok(Self {
            device,
            queue,
            format,
            context,
            lod_override: None,
            shadows_enabled: false,
            ssao_enabled: false,
            dof_enabled: false,
            lens: Default::default(),
            taa_enabled: false,
            color_grade_strength: 0.,
            custom_lut: None,
            vision_luts: Default::default(),
            options,
            asset_cache: HashMap::new(),
            cached_texture_references: HashMap::new(),
            lru: VecDeque::new(),
            instances: HashMap::new(),
            history_clock: None,
            active_scene: None,
            action_batches: HashMap::new(),
            stats: RendererStats::default(),
        })
    }

    pub fn capabilities() -> RenderCapabilities {
        default_render_capabilities()
    }

    pub fn device_capabilities(&self) -> &super::DeviceCapabilities {
        self.context.device_capabilities()
    }

    pub fn frame_ledger(&self) -> &super::FrameResourceLedger {
        self.context.frame_ledger()
    }

    pub fn options(&self) -> RendererOptions {
        self.options
    }

    pub fn msaa_samples(&self) -> u32 {
        self.options.msaa_samples
    }

    /// Switch MSAA sample count at runtime (1 or 4), rebuilding GPU pipelines and depth target.
    pub fn set_msaa_samples(&mut self, samples: u32) -> Result<(), RenderError> {
        if !matches!(samples, 1 | 4) {
            return Err(RenderError::UnsupportedMsaa(samples));
        }
        if self.options.msaa_samples == samples {
            return Ok(());
        }
        self.options.msaa_samples = samples;
        self.stats = self.stats();
        let capture = self.context.captures_surface_draws();
        self.context = ModelRenderContext::new_with_msaa(
            self.device.clone(),
            self.queue.clone(),
            self.format,
            samples,
        );
        self.context.set_software_fallback(self.options.software_fallback);
        self.context.capture_surface_draws(capture);
        self.context.set_color_lut(self.custom_lut.clone());
        self.context.set_vision_luts(self.vision_luts.clone());
        self.clear_asset_cache();
        Ok(())
    }

    /// Configure the lens used when the persistent dofEnabled setting is active.
    pub fn set_depth_of_field(&mut self, lens: super::DepthOfField) -> Result<(), RenderError> {
        if !lens.valid() {
            return Err(RenderError::InvalidSettingValue {
                id: "depthOfField".into(), reason: "expected finite, nonnegative lens parameters".into(),
            });
        }
        self.lens = lens;
        Ok(())
    }

    /// Preload one optional client ToneAdjust cube. Select it with
    /// color_vision_filter and set color_grade_strength above zero.
    pub async fn load_color_vision_filter(
        &mut self,
        resource: &impl crate::assets::AsyncResource,
        filter: super::ColorVisionFilter,
    ) -> anyhow::Result<()> {
        let suffix = match filter {
            super::ColorVisionFilter::Protanopia => 'p',
            super::ColorVisionFilter::Deuteranopia => 'd',
            super::ColorVisionFilter::Tritanopia => 't',
        };
        let path = format!("common/graphics/texture/-output_lut_{suffix}.tex");
        let view = crate::assets::loaders::load_volume_texture(
            resource, &path, &self.device, &self.queue,
        ).await?;
        self.vision_luts[filter as usize] = Some(std::sync::Arc::new(super::ColorLut::volume(view)?));
        self.context.set_vision_luts(self.vision_luts.clone());
        Ok(())
    }

    /// Supply an explicit cube. Legacy falls back to ENVB, game mode to no grade.
    pub fn set_color_lut(&mut self, lut: Option<super::ColorLut>) {
        self.custom_lut = lut.map(std::sync::Arc::new);
        self.context.set_color_lut(self.custom_lut.clone());
    }

    /// Load an authored RGB lattice from a Volume TEX into the color grading pass.
    /// The current look stays active if reading or validation fails.
    pub async fn load_color_lut(
        &mut self,
        resource: &impl crate::assets::AsyncResource,
        path: &str,
    ) -> anyhow::Result<()> {
        let view = crate::assets::loaders::load_volume_texture(resource, path, &self.device, &self.queue).await?;
        self.set_color_lut(Some(super::ColorLut::volume(view)?));
        Ok(())
    }

    /// Discard accumulation on a host camera cut, including same-pose resets.
    pub fn reset_temporal_history(&mut self) {
        self.context.reset_temporal_history();
    }

    /// Release regenerable transient offscreen RenderTargets, MSAA buffers,
    /// temporal history, and shadow/AO maps while retaining compiled GPU
    /// pipelines and the bounded model/texture caches. Returns the previously
    /// accounted offscreen peak bytes released.
    pub fn park(&mut self) -> u64 {
        self.history_clock = None;
        self.context.release_transient_targets()
    }

    /// Update the bounded GPU model/texture LRU budget at runtime and
    /// immediately evict least-recently-used cached models down to the new cap.
    pub fn set_asset_cache_budget_bytes(&mut self, budget_bytes: u64) -> Result<(), RenderError> {
        if budget_bytes == 0 {
            return Err(RenderError::InvalidCacheBudget);
        }
        self.options.asset_cache_budget_bytes = budget_bytes;
        self.evict_asset_cache_to_budget();
        Ok(())
    }

    /// Read a renderer-owned runtime setting advertised by [`Renderer::capabilities`].
    pub fn get_setting(&self, id: &str) -> Result<RenderSettingValue, RenderError> {
        match id {
            "taaEnabled" => Ok(RenderSettingValue::Bool(self.taa_enabled)),
            "dofEnabled" => Ok(RenderSettingValue::Bool(self.dof_enabled)),
            "colorGradeStrength" => Ok(RenderSettingValue::Float(self.color_grade_strength.into())),
            "shadowsEnabled" => Ok(RenderSettingValue::Bool(self.shadows_enabled)),
            "ssaoEnabled" => Ok(RenderSettingValue::Bool(self.ssao_enabled)),
            "modelLod" => Ok(self.lod_override.map_or_else(
                || RenderSettingValue::String("auto".into()), |level| RenderSettingValue::Int(level.into())
            )),
            "msaa" => Ok(RenderSettingValue::Int(i64::from(self.options.msaa_samples))),
            other => Err(RenderError::UnknownSetting(other.to_owned())),
        }
    }

    /// Validate and apply a renderer-owned runtime setting advertised by [`Renderer::capabilities`].
    pub fn set_setting(&mut self, id: &str, value: RenderSettingValue) -> Result<(), RenderError> {
        match id {
            "colorGradeStrength" => {
                let strength = match value {
                    RenderSettingValue::Float(v) => v,
                    RenderSettingValue::Int(v) => v as f64,
                    _ => f64::NAN,
                };
                if !(0.0..=1.0).contains(&strength) {
                    return Err(RenderError::InvalidSettingValue { id:id.into(), reason:"expected a strength in [0,1]".into() });
                }
                self.color_grade_strength = strength as f32;
                Ok(())
            }
            "taaEnabled" | "dofEnabled" | "shadowsEnabled" | "ssaoEnabled" => {
                let enabled = value.as_bool().ok_or_else(|| RenderError::InvalidSettingValue {
                    id: id.into(), reason: "expected a boolean".into(),
                })?;
                match id {
                    "taaEnabled" => {
                        if !enabled { self.context.reset_temporal_history(); }
                        self.taa_enabled = enabled;
                    },
                    "dofEnabled" => self.dof_enabled = enabled,
                    "shadowsEnabled" => self.shadows_enabled = enabled,
                    _ => self.ssao_enabled = enabled,
                }
                Ok(())
            }
            "modelLod" => {
                self.lod_override = match value {
                    RenderSettingValue::String(s) if s == "auto" => None,
                    v if v.as_u32().is_some_and(|level| level < 3) => v.as_u32().map(|level| level as u8),
                    _ => return Err(RenderError::InvalidSettingValue {
                        id: id.into(), reason: "expected auto or an integer from 0 to 2".into(),
                    }),
                };
                Ok(())
            }
            "msaa" => {
                let samples = value.as_u32().ok_or_else(|| RenderError::InvalidSettingValue {
                    id: id.to_owned(),
                    reason: "expected integer 1 or 4".to_owned(),
                })?;
                self.set_msaa_samples(samples)
            }
            other => Err(RenderError::UnknownSetting(other.to_owned())),
        }
    }

    /// Retain submitted surface draws for inspection via the render context.
    pub fn capture_surface_draws(&mut self, enabled: bool) {
        self.context.capture_surface_draws(enabled);
    }

    pub fn context(&self) -> &ModelRenderContext {
        &self.context
    }

    /// Device-side surface preparation warnings for currently cached scene instances.
    /// Rebuilding or dropping a batch replaces its warnings along with its GPU bindings.
    pub fn diagnostics(&self) -> impl Iterator<Item = &crate::diagnostics::DiagnosticEvent> {
        self.instances.values()
            .filter_map(|state| state.resident.as_ref())
            .flat_map(|batch| &batch.diagnostics)
            .chain(self.action_batches.values().flat_map(|(_, _, batch)| &batch.diagnostics))
    }

    pub fn stats(&self) -> RendererStats {
        let textures = self.context.gpu.material_textures.lock().unwrap();
        let (live_textures, live_texture_bytes) = textures.live_usage();
        RendererStats {
            texture_cache_hits: self.stats.texture_cache_hits + textures.hits,
            texture_cache_misses: self.stats.texture_cache_misses + textures.misses,
            uploaded_bytes: self.stats.uploaded_bytes + textures.uploaded_bytes,
            uploaded_texture_bytes: self.stats.uploaded_texture_bytes + textures.uploaded_bytes,
            live_textures, live_texture_bytes,
            ..self.stats
        }
    }

    pub fn clear_asset_cache(&mut self) {
        self.asset_cache.clear();
        self.cached_texture_references = HashMap::new();
        self.lru.clear();
        self.instances.clear();
        self.active_scene = None;
        self.action_batches.clear();
        self.context.gpu.material_textures.lock().unwrap().prune();
        self.stats.cached_gpu_bytes = 0;
        self.stats.live_instances = 0;
    }

    /// Fit the AVFX camera to the visible, prepared instances using the same
    /// orbit, roll and viewport as drawing. Call this after setting up the
    /// entities and before advancing camera-dependent documents.
    pub fn camera_view(
        &mut self,
        scene: &Scene,
        assets: &Assets,
        frame: RenderFrame,
    ) -> Result<crate::assets::avfx::VfxCameraViewSnapshot, RenderError> {
        self.prepare_scene(scene, assets, frame)?;
        let instances: Vec<_> = scene.entities().iter()
            .filter(|entity| entity.visible)
            .map(|entity| &self.instances[&(scene.id(), entity.id)].instance)
            .collect();
        let options = frame.options_for_scene(scene)?;
        Ok(self.context.scene_camera_snapshot(
            &instances, frame.viewport, frame.camera.yaw, frame.camera.pitch,
            frame.camera.zoom, frame.camera.pan, options,
        ))
    }

    fn prepare_scene(
        &mut self,
        scene: &Scene,
        assets: &Assets,
        frame: RenderFrame,
    ) -> Result<(), RenderError> {
        if frame.viewport.contains(&0)
            || !frame.camera.yaw.is_finite()
            || !frame.camera.pitch.is_finite()
            || !frame.camera.zoom.is_finite()
            || !frame.camera.roll.is_finite()
            || !frame.camera.pan.iter().all(|v| v.is_finite())
        {
            return Err(RenderError::InvalidFrame);
        }

        if self.active_scene != Some(scene.id()) {
            self.instances.clear();
            self.context.reset_temporal_history();
            self.active_scene = Some(scene.id());
            self.action_batches.clear();
        }
        self.sync_scene(scene, assets)?;
        self.stats.live_instances = self.instances.len() as u64;
        Ok(())
    }

    /// Advance the scene with a camera-dependent view without drawing.
    pub fn step_scene(
        &mut self, scene: &mut Scene, assets: &Assets,
        frame: RenderFrame, delta: f64,
    ) -> Result<(), RenderError> {
        self.prepare_scene(scene, assets, frame)?;
        let options = frame.options_for_scene(scene)?;
        let mut spheres = Vec::with_capacity(scene.entities().len());
        scene.advance_with_view(assets, delta, options.vfx_enabled, |world| {
            spheres.clear();
            for entity in world.entities().iter().filter(|e| e.visible) {
                let gpu = &self.instances[&(world.id(), entity.id)].instance;
                spheres.push(gpu.world_bounds(entity.world_transform, entity.center_on_target_ring, entity.action_offset));
            }
            let (center, radius) = super::model::scene_bounds_from_spheres(&spheres);
            super::model::camera_uniform_and_vfx_view(center, radius, frame.viewport,
                frame.camera.yaw, frame.camera.pitch, frame.camera.zoom, frame.camera.pan, options).1
        })?;
        Ok(())
    }

    /// Sample camera-dependent Documents before drawing the evaluated scene.
    pub fn step_and_render(
        &mut self, target: &wgpu::TextureView, scene: &mut Scene, assets: &Assets,
        frame: RenderFrame, delta: f64,
    ) -> Result<(), RenderError> {
        self.step_scene(scene, assets, frame, delta)?;
        self.render(target, scene, assets, frame)
    }

    pub fn render(
        &mut self,
        target: &wgpu::TextureView,
        scene: &Scene,
        assets: &Assets,
        frame: RenderFrame,
    ) -> Result<(), RenderError> {
        self.prepare_scene(scene, assets, frame)?;

        let mut resident_ids = HashSet::new();
        if frame.options.vfx_enabled {
            for (id, frame) in scene.resident_frames() {
                let key = (scene.id(), id);
                if self.instances[&key].resident.as_ref().is_none_or(|gpu| gpu.surface_version != frame.surface_version) {
                    self.instances.get_mut(&key).unwrap().resident = None;
                    let slots = frame.models.each_ref().map(|ids|
                        ids.iter().map(|id| &self.instances[&(scene.id(), *id)].instance).collect::<Vec<_>>());
                    let host = super::model::ModelSkinHost {
                        targets: &frame.targets, models: slots.each_ref().map(Vec::as_slice),
                    };
                    let batch = ResidentGpuBatch::new(
                        &self.context, host, frame.surface_version, frame.mounts.clone(), &frame.playback, scene.entity(id).unwrap(),
                    );
                    self.instances.get_mut(&key).unwrap().resident = Some(batch);
                }
                self.instances.get_mut(&key).unwrap().resident.as_mut().unwrap()
                    .upload(&self.context, &frame.playback, frame.time, &frame.offsets);
                resident_ids.insert(id);
            }
            for ((_, id), state) in &mut self.instances {
                if !resident_ids.contains(id) {
                    state.resident = None;
                }
            }
        }
        if frame.options.vfx_enabled {
            self.action_batches.retain(|owner, _| scene.action(*owner).is_some());
            for (ordinal, (owner, action)) in scene.actions().enumerate() {
                let surface_generation = action.surfaces.as_ref().map(|p| p.generation);
                let cached = self.action_batches.get_mut(&owner);
                let batch = match cached {
                    Some((generation, surfaces, batch)) if *generation == action.generation
                        && *surfaces == surface_generation => batch,
                    _ => {
                        self.action_batches.remove(&owner);
                        let mut gpu = super::action::ActionGpuBatch::default();
                        gpu.batch = Some(self.context.create_vfx_particles(&action.draw.textures, &action.draw.models));
                        if let Some(plan) = &action.surfaces {
                            let mut notes = Vec::new();
                            (gpu.aura_resources, gpu.dissolve_resources) = action.player.upload_scene_surfaces(plan, &self.context, &mut notes, |id| {
                                self.instances.get(&(scene.id(), id)).map(|state| &state.instance)
                            });
                            gpu.diagnostics = surface_diagnostics(scene.entity(owner).unwrap(), notes);
                        }
                        &mut self.action_batches.entry(owner).insert_entry((action.generation, surface_generation, gpu)).into_mut().2
                    }
                };
                batch.upload(&self.context, &action.player, (ordinal + 1) * 2048);
            }
        }
        let mut batches = Vec::new();
        let mut auras = Vec::new();
        let mut dissolves = Vec::new();
        let mut instances = Vec::with_capacity(scene.entities().len());
        for entity in scene.entities().iter().filter(|entity| entity.visible) {
            if let Some(state) = self.instances.get(&(scene.id(), entity.id)) {
                instances.push(&state.instance);
                if frame.options.vfx_enabled && let Some(resident) = &state.resident {
                    batches.push(&resident.particles);
                    auras.extend(resident.auras());
                    dissolves.extend(resident.dissolves());
                }
                if frame.options.vfx_enabled && let Some((_, _, action)) = self.action_batches.get(&entity.id) {
                    batches.extend(action.batch.as_ref());
                    auras.extend(action.active_auras());
                    dissolves.extend(action.active_dissolves());
                }
            }
        }

        let mut options = frame.options_for_scene(scene)?;
        options.lod_override = options.lod_override.or(self.lod_override);
        options.shadows_enabled |= self.shadows_enabled;
        if self.ssao_enabled && options.ao_mode == super::AoMode::Off {
            options.ao_mode = super::AoMode::Ssao;
        }
        if self.dof_enabled { options.depth_of_field.get_or_insert(self.lens); }
        options.taa_enabled |= self.taa_enabled;
        if options.color_grade_strength == 0. { options.color_grade_strength = self.color_grade_strength; }
        options.uv_scroll_time = scene.clock().material_seconds as f32;
        options.vfx_time = scene.clock().tick as f32 / 60.;
        options.msaa_samples = self.options.msaa_samples;
        let clock = scene.history_clock();
        options.history_cut |= self.history_clock.is_some_and(|(epoch, tick)| {
            // The simulation admits up to 0.1 seconds (six host ticks) per frame.
            epoch != clock.0 || clock.1 < tick || clock.1 - tick > 6
        });
        self.context.set_environment_probes(scene);
        self.context.render_frame(
            &instances,
            target,
            None,
            frame.viewport,
            frame.camera.yaw,
            frame.camera.pitch,
            frame.camera.zoom,
            frame.camera.pan,
            options,
            &batches,
            &auras,
            &dissolves,
        )?;
        self.history_clock = Some(clock);
        Ok(())
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn instance_handle(&self, scene: &Scene, id: InstanceId) -> wgpu::Buffer {
        self.instances[&(scene.id(), id)].instance.joint_handle()
    }

    fn sync_scene(&mut self, scene: &Scene, assets: &Assets) -> Result<(), RenderError> {
        let live_ids: HashSet<InstanceId> = scene.entities().iter().map(|e| e.id).collect();
        self.instances
            .retain(|&(scene_id, instance_id), _| scene_id == scene.id() && live_ids.contains(&instance_id));

        for entity in scene.entities() {
            let key = ModelCacheKey {
                asset: entity.model,
                prepared: entity.prepared_options.clone(),
                skeleton: entity.skeleton,
            };
            let skeleton = entity.skeleton.map(|id| assets.skeleton(id)).transpose()?;
            let state_key = (scene.id(), entity.id);
            if self.instances.get(&state_key).is_some_and(|state| state.key == key) {
                self.stats.asset_cache_hits += 1;
                self.touch(&key);
            } else if self.try_in_place_stain_update(state_key, &key, entity, assets)? {
                // Uniform / ColorTable buffers updated in place via queue.write_buffer.
            } else {
                // An evicted entry may still be in use by another live entity.
                let asset = self.asset_cache.get(&key).cloned()
                    .or_else(|| self.instances.values().find(|state| state.key == key)
                        .map(|state| state.instance.shared_asset().clone()));
                let asset = if let Some(asset) = asset {
                    self.stats.asset_cache_hits += 1;
                    self.touch(&key);
                    asset
                } else {
                    let asset = self.context.create_model_asset_with_texture_ids(
                        assets.model(key.asset)?,
                        key.prepared.clone(),
                        skeleton,
                        assets.model_texture_ids(key.asset),
                    );
                    let bytes = asset.geometry_bytes();
                    self.stats.asset_cache_misses += 1;
                    self.stats.uploaded_bytes += bytes;
                    self.cache_asset(key.clone(), asset.clone());
                    asset
                };
                self.instances.insert(state_key, InstanceState {
                    key,
                    instance: ModelInstance::from_asset(&self.context, asset, skeleton),
                    inverse: Default::default(),
                    world: None,
                    terrain_plate_edges: Default::default(),
                    resident: None,
                    pose_revision: u64::MAX,
                });
            }
            let state = self.instances.get_mut(&state_key).unwrap();
            state.instance.optics = entity.optics;
            let visor = entity.visor_state();
            let scalar = visor.map_or(1., |v| v.scalar);
            for lane in &mut state.instance.optics.dynamic_emissive_multiplier[..3] {
                *lane *= scalar;
            }
            state.instance.optics.visor_enabled &= visor.is_some();
            state.instance.set_surfaces_visible(entity.visible);
            state.instance.set_appearance(&self.context, scene.action_appearance(entity));
            if state.terrain_plate_edges != entity.terrain_plate_edges {
                state.instance.set_terrain_plate_edges(&self.context, entity.terrain_plate_edges);
                state.terrain_plate_edges = entity.terrain_plate_edges;
            }
            let placement = (entity.world_transform, entity.action_offset);
            if state.world != Some(placement) {
                state.world = Some(placement);
                state
                    .instance
                    .set_scene_world(&self.context, entity.world_transform, entity.center_on_target_ring, entity.action_offset);
            }
            if let (Some(skeleton), Some(pose)) = (skeleton, entity.pose.as_ref())
                && state.pose_revision != entity.pose_revision
            {
                let joints = state.instance.joint_names();
                let matrices = entity.actor_joint_matrices(joints)
                    .unwrap_or_else(|| state.inverse.joint_matrices(skeleton, pose, joints));
                state
                    .instance
                    .update_joint_matrices(&self.context, &matrices);
                if let Some(weights) = entity.actor_wrinkle_weights() {
                    state.instance.set_wrinkle_weights(&self.context, weights);
                }
                state.pose_revision = entity.pose_revision;
            }
        }
        Ok(())
    }

    fn try_in_place_stain_update(
        &mut self,
        state_key: (SceneId, InstanceId),
        new_key: &ModelCacheKey,
        entity: &crate::scene::Entity,
        assets: &Assets,
    ) -> Result<bool, RenderError> {
        if entity.in_place_stain_chain.is_empty() || self.asset_cache.contains_key(new_key) {
            return Ok(false);
        }
        let Some(state) = self.instances.get(&state_key) else {
            return Ok(false);
        };
        if state.key.prepared != new_key.prepared || state.key.skeleton != new_key.skeleton {
            return Ok(false);
        }
        let mut cursor = state.key.asset;
        let mut dirty_ranges = Vec::new();
        for (from, to, ranges) in &entity.in_place_stain_chain {
            if *from == cursor {
                dirty_ranges.extend(ranges.iter().cloned());
                cursor = *to;
                if cursor == new_key.asset {
                    break;
                }
            }
        }
        if cursor != new_key.asset || dirty_ranges.is_empty() {
            return Ok(false);
        }
        let shared_with_other_instance = self.instances.iter().any(|(&k, other)| {
            k != state_key
                && std::sync::Arc::ptr_eq(
                    other.instance.shared_asset(),
                    state.instance.shared_asset(),
                )
        });
        if shared_with_other_instance {
            return Ok(false);
        }
        let model = assets.model(new_key.asset)?;
        for range in dirty_ranges {
            state
                .instance
                .update_material_buffers_in_place(&self.context, model, range);
        }
        let old_key = state.key.clone();
        if let Some(cached) = self.asset_cache.remove(&old_key) {
            if let Some(pos) = self.lru.iter().position(|k| k == &old_key) {
                self.lru.remove(pos);
            }
            self.asset_cache.insert(new_key.clone(), cached);
            self.lru.push_back(new_key.clone());
        }
        self.instances.get_mut(&state_key).unwrap().key = new_key.clone();
        self.stats.asset_cache_hits += 1;
        Ok(true)
    }

    fn touch(&mut self, key: &ModelCacheKey) {
        if let Some(index) = self.lru.iter().position(|candidate| candidate == key) {
            self.lru.remove(index);
            self.lru.push_back(key.clone());
        }
    }

    fn cache_asset(&mut self, key: ModelCacheKey, asset: std::sync::Arc<GpuModelAsset>) {
        self.stats.cached_gpu_bytes += asset.geometry_bytes();
        for texture in &asset.textures {
            let address = std::sync::Arc::as_ptr(texture).addr();
            let count = self.cached_texture_references.entry(address).or_default();
            if *count == 0 {
                self.stats.cached_gpu_bytes += texture.bytes;
            }
            *count += 1;
        }
        self.lru.push_back(key.clone());
        self.asset_cache.insert(key, asset);
        self.evict_asset_cache_to_budget();
    }

    fn evict_asset_cache_to_budget(&mut self) {
        let mut evicted = false;
        while self.stats.cached_gpu_bytes > self.options.asset_cache_budget_bytes && self.lru.len() > 1 {
            let oldest = self.lru.pop_front().unwrap();
            let asset = self.asset_cache.remove(&oldest).unwrap();
            self.stats.cached_gpu_bytes -= asset.geometry_bytes();
            for texture in &asset.textures {
                let address = std::sync::Arc::as_ptr(texture).addr();
                let count = self.cached_texture_references.get_mut(&address).unwrap();
                *count -= 1;
                if *count == 0 {
                    self.stats.cached_gpu_bytes -= texture.bytes;
                    self.cached_texture_references.remove(&address);
                }
            }
            self.stats.asset_cache_evictions += 1;
            evicted = true;
        }
        if evicted {
            self.context.gpu.material_textures.lock().unwrap().prune();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scene_background_and_lighting_supply_frame_defaults() {
        use crate::scene::{BackgroundMode, SceneBackground, SceneEnvironment, SceneLighting};

        let mut environment = SceneEnvironment {
            background: SceneBackground { mode: BackgroundMode::Solid, color: "#89a".into() },
            lighting: SceneLighting { yaw: 0.5, key: 1.5, ambient: 0.25, ..Default::default() },
            probe: Default::default(),
        };
        let mut frame = RenderFrame::default();
        let options = frame.scene_options(&environment).unwrap();
        let [r, g, b, a] = options.background_color.unwrap();
        assert!((r - 0.2462).abs() < 0.001 && (g - 0.3185).abs() < 0.001 && (b - 0.4020).abs() < 0.001);
        assert_eq!((a, options.light_yaw, options.key_light_intensity, options.ambient_intensity), (1., 0.5, 1.5, 0.25));
        environment.background.mode = BackgroundMode::Transparent;
        assert_eq!(frame.scene_options(&environment).unwrap().background_color, Some([0.; 4]));
        frame.options.background_color = Some([1.; 4]);
        frame.options.key_light_intensity = 2.;
        let options = frame.scene_options(&environment).unwrap();
        assert_eq!(options.background_color, Some([1.; 4]));
        assert_eq!(options.key_light_intensity, 2.);
    }

    #[test]
    fn surface_warnings_keep_the_owner_and_deduplicate_within_one_batch() {
        let mut scene = Scene::new();
        let id = scene.add_entity(crate::scene::EntitySpec {
            name: Some("offhand".into()),
            ..Default::default()
        }).unwrap();
        let events = surface_diagnostics(scene.entity(id).unwrap(), vec![
            "missing binding".into(), "texture upload".into(), "missing binding".into(),
        ]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].entity.as_deref(), Some("offhand"));
        assert_eq!(events[0].code, crate::diagnostics::DiagnosticCode::RenderFallback);
        assert_eq!(events[1].message, "texture upload");
    }

    #[test]
    fn default_camera_and_options_are_valid() {
        let frame = RenderFrame::default();
        assert!(frame.camera.yaw.is_finite());
        assert_eq!(frame.options.msaa_samples, 1);
        assert!(RendererOptions::default().asset_cache_budget_bytes > 0);
        assert!(!RendererOptions::default().software_fallback);
        assert_eq!(Renderer::capabilities().version, 1);
    }

    #[test]
    fn renderer_options_with_adapter_info_flags_software_adapters() {
        let base = wgpu::AdapterInfo {
            name: String::new(),
            vendor: 0,
            device: 0,
            device_type: wgpu::DeviceType::Other,
            device_pci_bus_id: String::new(),
            driver: String::new(),
            driver_info: String::new(),
            backend: wgpu::Backend::Vulkan,
            subgroup_min_size: 4,
            subgroup_max_size: 128,
            transient_saves_memory: false,
        };
        let discrete = wgpu::AdapterInfo {
            name: "NVIDIA GeForce RTX 4070 Ti SUPER".into(),
            vendor: 0x10de,
            device: 0x2705,
            device_type: wgpu::DeviceType::DiscreteGpu,
            driver: "NVIDIA".into(),
            ..base.clone()
        };
        assert!(!RendererOptions::default().with_adapter_info(&discrete).software_fallback);

        let cpu = wgpu::AdapterInfo {
            device_type: wgpu::DeviceType::Cpu,
            ..base.clone()
        };
        assert!(RendererOptions::default().with_adapter_info(&cpu).software_fallback);

        let llvmpipe = wgpu::AdapterInfo {
            name: "llvmpipe (LLVM 19.1.0, 256 bits)".into(),
            vendor: 0x10005,
            driver: "llvmpipe".into(),
            ..base
        };
        assert!(RendererOptions::default().with_adapter_info(&llvmpipe).software_fallback);
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use super::*;
    use crate::assets::ModelAsset;
    use crate::scene::EntitySpec;

    #[test]
    fn scenes_with_the_same_asset_reuse_gpu_uploads() {
        crate::render::test_support::require_gpu_test_opt_in().unwrap();
        pollster::block_on(async {
            let instance = wgpu::Instance::default();
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions::default())
                .await
                .unwrap();
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    required_limits: ModelRenderContext::required_limits(adapter.limits()),
                    ..Default::default()
                })
                .await
                .unwrap();
            let format = wgpu::TextureFormat::Rgba8UnormSrgb;
            let target = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("renderer cache test target"),
                size: wgpu::Extent3d {
                    width: 64,
                    height: 64,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let target_view = target.create_view(&Default::default());
            let mut renderer = Renderer::new(
                device.clone(),
                queue,
                format,
                RendererOptions {
                    msaa_samples: 4,
                    ..Default::default()
                },
            )
            .unwrap();
            assert_eq!(renderer.context().msaa_samples(), 4);
            assert_eq!(
                renderer.get_setting("msaa").unwrap(),
                RenderSettingValue::Int(4)
            );
            let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
            let mut assets = Assets::default();
            let mut model = ModelAsset::default();
            model.bounds.center = [4., 2., -6.];
            let model_id = assets.insert_model(model);
            let mut first = Scene::new();
            first
                .add_entity(EntitySpec {
                    model: model_id,
                    ..Default::default()
                })
                .unwrap();
            let ring = first
                .add_entity(EntitySpec {
                    model: model_id,
                    transform: glam::Mat4::from_translation(glam::Vec3::X),
                    ..Default::default()
                })
                .unwrap();
            first.entity_mut(ring).unwrap().center_on_target_ring = true;
            let frame = RenderFrame {
                viewport: [64, 64],
                ..Default::default()
            };

            renderer
                .render(&target_view, &first, &assets, frame)
                .unwrap();
            let centered = &renderer.instances[&(first.id(), ring)].instance;
            assert_eq!(centered.bounds_sphere().0, [1., 2., 0.]);
            let after_first = renderer.stats();
            assert_eq!(after_first.asset_cache_misses, 1);
            assert_eq!(after_first.asset_cache_hits, 1);
            assert_eq!(after_first.live_instances, 2);

            renderer
                .render(&target_view, &first, &assets, frame)
                .unwrap();
            let after_second = renderer.stats();
            assert_eq!(after_second.asset_cache_misses, 1);
            assert_eq!(after_second.asset_cache_hits, 3);
            assert_eq!(after_second.uploaded_bytes, after_first.uploaded_bytes);

            let mut second = Scene::new();
            second
                .add_entity(EntitySpec {
                    model: model_id,
                    ..Default::default()
                })
                .unwrap();
            renderer
                .render(&target_view, &second, &assets, frame)
                .unwrap();
            let after_switch = renderer.stats();
            assert_eq!(after_switch.asset_cache_misses, 1);
            assert_eq!(after_switch.asset_cache_hits, 4);
            assert_eq!(after_switch.uploaded_bytes, after_first.uploaded_bytes);
            // Live entities keep using their model when the LRU can only hold one entry.
            renderer.options.asset_cache_budget_bytes = 1;
            let mesh = serde_json::from_value(serde_json::json!({
                "path":"triangle.mdl#0", "partIndex":0, "materialIndex":0,
                "materialName":"", "color":[1,1,1], "indices":[0,1,2],
                "vertices":[
                    {"position":[0,0,0],"normal":[0,0,1]},
                    {"position":[0,1,0],"normal":[0,0,1]},
                    {"position":[1,0,0],"normal":[0,0,1]}
                ]
            })).unwrap();
            let other = assets.insert_model(ModelAsset { meshes: vec![mesh], ..Default::default() });
            second.add_entity(EntitySpec { model: other, ..Default::default() }).unwrap();
            renderer.render(&target_view, &second, &assets, frame).unwrap();
            assert_eq!(renderer.stats().asset_cache_evictions, 1);
            let before = renderer.stats();
            second.add_entity(EntitySpec { model: model_id, ..Default::default() }).unwrap();
            renderer.render(&target_view, &second, &assets, frame).unwrap();
            assert_eq!(renderer.stats().uploaded_bytes, before.uploaded_bytes);
            assert_eq!(renderer.stats().asset_cache_misses, before.asset_cache_misses);
            // Different mesh assets and lookup paths bind the same immutable material bytes.
            renderer.clear_asset_cache();
            renderer.options.asset_cache_budget_bytes = u64::MAX;
            let mut textured = assets.model(other).unwrap().clone();
            textured.materials.push(serde_json::from_value(serde_json::json!({
                "slot":0, "materialIndex":0, "name":"shared skin", "shaderPackageName":"skin.shpk",
                "fallbackColor":[1,1,1], "diffuseColor":[1,1,1], "specularColor":[0,0,0],
                "emissiveColor":[0,0,0], "roughness":1, "metalness":0, "baseColorTexture":0
            })).unwrap());
            textured.textures.push(serde_json::from_value(serde_json::json!({
                "kind":"baseColor", "path":"first/common.tex", "width":4, "height":4,
                "rgba":vec![127_u8;64]
            })).unwrap());
            let first_model = assets.insert_model(textured.clone());
            textured.textures[0].path = "second/common.tex".into();
            textured.meshes[0].vertices[0].position[1] += 0.25;
            let second_model = assets.insert_model(textured);
            assert_ne!(first_model, second_model);
            let mut scene = Scene::new();
            let first_entity = scene.add_entity(EntitySpec { model: first_model, ..Default::default() }).unwrap();
            renderer.render(&target_view, &scene, &assets, frame).unwrap();
            let one = renderer.stats();
            assert!(one.live_texture_bytes >= (16 + 4 + 1) * 4);
            let geometry = renderer.instances[&(scene.id(), first_entity)].instance.shared_asset().geometry_bytes();
            assert_eq!(one.cached_gpu_bytes, geometry + one.live_texture_bytes);

            // Two geometries fit exactly when their shared texture allocation is counted once.
            renderer.options.asset_cache_budget_bytes = one.cached_gpu_bytes + geometry;
            scene.add_entity(EntitySpec { model: second_model, ..Default::default() }).unwrap();
            renderer.render(&target_view, &scene, &assets, frame).unwrap();
            let two = renderer.stats();
            assert_eq!(two.asset_cache_evictions, one.asset_cache_evictions);
            assert_eq!(two.texture_cache_misses, one.texture_cache_misses);
            assert!(two.texture_cache_hits > one.texture_cache_hits);
            assert_eq!(two.live_texture_bytes, one.live_texture_bytes);
            assert_eq!(two.uploaded_texture_bytes, one.uploaded_texture_bytes);
            assert_eq!(two.uploaded_bytes - one.uploaded_bytes, geometry);
            assert_eq!(two.cached_gpu_bytes, one.cached_gpu_bytes + geometry);
            renderer.options.asset_cache_budget_bytes = 1;
            scene.add_entity(EntitySpec { model: other, ..Default::default() }).unwrap();
            renderer.render(&target_view, &scene, &assets, frame).unwrap();
            let evicted = renderer.stats();
            assert_eq!(evicted.asset_cache_evictions, two.asset_cache_evictions + 2);
            assert!(evicted.cached_gpu_bytes < geometry + evicted.live_texture_bytes);
            assert!(evicted.live_texture_bytes >= two.live_texture_bytes);
            assert_eq!(evicted.live_instances, 3);

            renderer.clear_asset_cache();
            let empty = renderer.stats();
            assert_eq!((empty.cached_gpu_bytes, empty.live_texture_bytes, empty.live_textures), (0,0,0));
            assert_eq!(empty.uploaded_bytes, evicted.uploaded_bytes);
            let error = validation.pop().await;
            assert!(error.is_none(), "renderer GPU validation failed: {error:?}");
        });
    }
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
mod retail_effects;
