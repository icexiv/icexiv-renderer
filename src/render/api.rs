//! Public CPU/GPU boundary: `Scene` owns runtime state, `Assets` owns immutable
//! CPU content, and `Renderer` owns the device plus reusable GPU caches.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::Mat4;

use crate::assets::formats::havok::skeleton::SkeletonInverseBindCache;
use crate::assets::{AssetError, Assets};
use crate::scene::{InstanceId, Scene, SceneId};

use super::capabilities::{RenderCapabilities, RenderSettingValue, default_render_capabilities};
use super::model::{
    GpuModelAsset, ModelCacheKey, ModelInstance, ModelRenderContext, ModelRenderOptions,
};

pub use crate::scene::protocol::CameraState as Camera;

/// Typed error returned by [`Renderer`].
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("MSAA sample count must be 1 or 4 (got {0})")]
    UnsupportedMsaa(u32),
    #[error("asset cache budget must be non-zero")]
    InvalidCacheBudget,
    #[error("invalid render frame (zero viewport or non-finite camera parameter)")]
    InvalidFrame,
    #[error("unknown render setting: {0}")]
    UnknownSetting(String),
    #[error("invalid value for render setting `{id}`: {reason}")]
    InvalidSettingValue { id: String, reason: String },
    #[error(transparent)]
    Asset(#[from] AssetError),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RendererOptions {
    pub msaa_samples: u32,
    pub asset_cache_budget_bytes: u64,
}

impl Default for RendererOptions {
    fn default() -> Self {
        Self {
            msaa_samples: 1,
            // Sampled weapon items are roughly 200-450 MiB of textures each.
            // 2 GiB keeps several recent items resident without making Web
            // hosts accept an unnecessarily large default.
            asset_cache_budget_bytes: 2 * 1024 * 1024 * 1024,
        }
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

/// Cache and upload counters. Byte counts include uploaded vertex/index
/// buffers and a conservative texture estimate (BC mips when available,
/// otherwise RGBA/F32 plus the mip chain).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RendererStats {
    pub asset_cache_hits: u64,
    pub asset_cache_misses: u64,
    pub asset_cache_evictions: u64,
    pub uploaded_bytes: u64,
    pub cached_gpu_bytes: u64,
    pub live_instances: u64,
}

struct CacheEntry {
    asset: std::sync::Arc<GpuModelAsset>,
    bytes: u64,
}

struct InstanceState {
    key: ModelCacheKey,
    instance: ModelInstance,
    inverse: SkeletonInverseBindCache,
    world: Mat4,
    pose_revision: u64,
}

/// Long-lived GPU renderer. It borrows a CPU scene for each frame and caches
/// immutable model assets by content identity across scene switches.
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    context: ModelRenderContext,
    options: RendererOptions,
    asset_cache: HashMap<ModelCacheKey, CacheEntry>,
    lru: VecDeque<ModelCacheKey>,
    instances: HashMap<(SceneId, InstanceId), InstanceState>,
    active_scene: Option<SceneId>,
    depth: Option<([u32; 2], wgpu::TextureView)>,
    stats: RendererStats,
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
        let context = ModelRenderContext::new_with_msaa(
            device.clone(),
            queue.clone(),
            format,
            options.msaa_samples,
        );
        Ok(Self {
            device,
            queue,
            format,
            context,
            options,
            asset_cache: HashMap::new(),
            lru: VecDeque::new(),
            instances: HashMap::new(),
            active_scene: None,
            depth: None,
            stats: RendererStats::default(),
        })
    }

    pub fn capabilities() -> RenderCapabilities {
        default_render_capabilities()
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
        self.context = ModelRenderContext::new_with_msaa(
            self.device.clone(),
            self.queue.clone(),
            self.format,
            samples,
        );
        self.depth = None;
        self.clear_asset_cache();
        Ok(())
    }

    /// Read a renderer-owned runtime setting advertised by [`Renderer::capabilities`].
    pub fn get_setting(&self, id: &str) -> Result<RenderSettingValue, RenderError> {
        match id {
            "msaa" => Ok(RenderSettingValue::Int(i64::from(self.options.msaa_samples))),
            other => Err(RenderError::UnknownSetting(other.to_owned())),
        }
    }

    /// Validate and apply a renderer-owned runtime setting advertised by [`Renderer::capabilities`].
    pub fn set_setting(&mut self, id: &str, value: RenderSettingValue) -> Result<(), RenderError> {
        match id {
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

    pub fn context(&self) -> &ModelRenderContext {
        &self.context
    }

    pub fn stats(&self) -> RendererStats {
        self.stats
    }

    pub fn clear_asset_cache(&mut self) {
        self.asset_cache.clear();
        self.lru.clear();
        self.instances.clear();
        self.active_scene = None;
        self.stats.cached_gpu_bytes = 0;
        self.stats.live_instances = 0;
    }

    pub fn render(
        &mut self,
        target: &wgpu::TextureView,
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
            self.active_scene = Some(scene.id());
        }
        self.sync_scene(scene, assets)?;
        self.stats.live_instances = self.instances.len() as u64;
        self.ensure_depth(frame.viewport);

        let mut instances = Vec::with_capacity(scene.entities().len());
        for entity in scene.entities().iter().filter(|entity| entity.visible) {
            if let Some(state) = self.instances.get(&(scene.id(), entity.id)) {
                instances.push(&state.instance);
            }
        }

        let mut options = frame.options;
        options.camera_roll = frame.camera.roll;
        options.uv_scroll_time = scene.clock().material_seconds as f32;
        options.vfx_time = scene.clock().tick as f32 / 60.;
        options.msaa_samples = self.options.msaa_samples;
        self.context.render_scene_with_vfx_batches(
            &instances,
            target,
            &self.depth.as_ref().unwrap().1,
            frame.viewport,
            frame.camera.yaw,
            frame.camera.pitch,
            frame.camera.zoom,
            frame.camera.pan,
            options,
            &[],
            &[],
            &[],
        );
        Ok(())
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
            if !self.asset_cache.contains_key(&key) {
                let model = assets.model(entity.model)?;
                let asset = self.context.create_model_asset(
                    model,
                    entity.prepared_options.clone(),
                    skeleton,
                );
                let bytes = asset.estimated_gpu_bytes();
                self.stats.asset_cache_misses += 1;
                self.stats.uploaded_bytes += bytes;
                self.stats.cached_gpu_bytes += bytes;
                self.asset_cache
                    .insert(key.clone(), CacheEntry { asset, bytes });
                self.lru.push_back(key.clone());
                self.evict_overflow();
            } else {
                self.stats.asset_cache_hits += 1;
                self.touch(&key);
            }

            let state_key = (scene.id(), entity.id);
            if !self.instances.contains_key(&state_key) {
                let asset = self.asset_cache.get(&key).unwrap().asset.clone();
                let instance = ModelInstance::from_asset(&self.context, asset, skeleton);
                self.instances.insert(
                    state_key,
                    InstanceState {
                        key: key.clone(),
                        instance,
                        inverse: SkeletonInverseBindCache::default(),
                        world: entity.world_transform,
                        pose_revision: u64::MAX,
                    },
                );
                self.stats.live_instances += 1;
            }

            let state = self.instances.get_mut(&state_key).unwrap();
            if state.key != key {
                let asset = self.asset_cache.get(&key).unwrap().asset.clone();
                state.instance = ModelInstance::from_asset(&self.context, asset, skeleton);
                state.key = key;
                state.pose_revision = u64::MAX;
            }
            state.instance.set_surfaces_visible(entity.visible);
            if state.world != entity.world_transform {
                state.world = entity.world_transform;
                state
                    .instance
                    .set_world(&self.context, &entity.world_transform.to_cols_array());
            }
            if let (Some(skeleton), Some(pose)) = (skeleton, entity.pose.as_ref())
                && state.pose_revision != entity.pose_revision
            {
                let matrices =
                    state
                        .inverse
                        .joint_matrices(skeleton, pose, state.instance.joint_names());
                state
                    .instance
                    .update_joint_matrices(&self.context, &matrices);
                state.pose_revision = entity.pose_revision;
            }
        }
        Ok(())
    }

    fn touch(&mut self, key: &ModelCacheKey) {
        if let Some(index) = self.lru.iter().position(|candidate| candidate == key) {
            self.lru.remove(index);
            self.lru.push_back(key.clone());
        }
    }

    fn evict_overflow(&mut self) {
        while self.stats.cached_gpu_bytes > self.options.asset_cache_budget_bytes
            && self.lru.len() > 1
        {
            let key = self.lru.pop_front().unwrap();
            if let Some(entry) = self.asset_cache.remove(&key) {
                self.stats.cached_gpu_bytes -= entry.bytes;
                self.stats.asset_cache_evictions += 1;
            }
        }
    }

    fn ensure_depth(&mut self, viewport: [u32; 2]) {
        if self.depth.as_ref().map(|entry| entry.0) == Some(viewport) {
            return;
        }
        let texture = self
            .context
            .device()
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("scene shared depth"),
                size: wgpu::Extent3d {
                    width: viewport[0],
                    height: viewport[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: self.options.msaa_samples,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth24Plus,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
        self.depth = Some((viewport, texture.create_view(&Default::default())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_camera_and_options_are_valid() {
        let frame = RenderFrame::default();
        assert!(frame.camera.yaw.is_finite());
        assert_eq!(frame.options.msaa_samples, 1);
        assert!(RendererOptions::default().asset_cache_budget_bytes > 0);
        assert_eq!(Renderer::capabilities().version, 1);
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
            let model = ModelAsset::default();
            let model_id = assets.insert_model(model);
            let mut first = Scene::new();
            first
                .add_entity(EntitySpec {
                    model: model_id,
                    ..Default::default()
                })
                .unwrap();
            first
                .add_entity(EntitySpec {
                    model: model_id,
                    transform: glam::Mat4::from_translation(glam::Vec3::X),
                    ..Default::default()
                })
                .unwrap();
            let frame = RenderFrame {
                viewport: [64, 64],
                ..Default::default()
            };

            renderer
                .render(&target_view, &first, &assets, frame)
                .unwrap();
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
            pollster::block_on(validation.pop())
                .expect("4x MSAA scene and depth attachments must have matching sample counts");
        });
    }
}
