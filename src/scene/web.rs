use crate::render::{RenderFrame, Renderer, RendererOptions};
use crate::scene::diagnostics::DiagnosticErrorLog;
use crate::scene::protocol::CameraState;
use serde::Deserialize;
use serde_json::json;
mod assembly;
mod commands;
use assembly::ViewportScene;
use wasm_bindgen::prelude::*;
use web_sys::OffscreenCanvas;
use wgpu as w;
pub(in crate::scene) mod resource;

fn js_error(value: JsValue) -> JsError {
    let message = js_sys::Reflect::get(&value, &"message".into())
        .ok()
        .and_then(|message| message.as_string())
        .or_else(|| value.as_string());
    err(message.unwrap_or_else(|| format!("{value:?}")))
}

fn err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

static WASM_PANICS: std::sync::Mutex<DiagnosticErrorLog> =
    std::sync::Mutex::new(DiagnosticErrorLog::new());

fn push_diagnostic_error(log: &std::sync::Mutex<DiagnosticErrorLog>, msg: String) {
    if let Ok(mut guard) = log.lock() {
        guard.push(msg);
    }
}

#[wasm_bindgen(start)]
pub fn diagnostics() {
    std::panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        push_diagnostic_error(&WASM_PANICS, text.clone());
        web_sys::console::error_1(&text.into());
    }));
}

#[wasm_bindgen]
pub fn wasm_panics() -> Vec<String> {
    WASM_PANICS
        .lock()
        .map(|g| g.snapshot())
        .unwrap_or_default()
}

/// Renderer-owned settings schema for host UIs. Hosts should render controls from
/// this document and apply values through `setRenderSetting`, not duplicate the
/// supported values or defaults in application code.
#[wasm_bindgen]
pub fn render_capabilities() -> String {
    serde_json::to_string(&crate::render::default_render_capabilities())
        .expect("render capabilities are serializable")
}

/// Validate and compile a declarative `SceneDocument` JSON payload using the
/// canonical Rust scene graph compiler.
#[wasm_bindgen]
pub fn compile_scene_document(
    scene_json: &str,
    selection_json: Option<String>,
) -> Result<String, JsError> {
    let scene: crate::scene::SceneDocument = parse(scene_json)?;
    let selection: Option<crate::scene::SceneSelection> =
        selection_json.as_deref().map(parse).transpose()?;
    let compiled = crate::scene::compile_scene_document(&scene, selection.as_ref()).map_err(err)?;
    serde_json::to_string(&compiled).map_err(err)
}

#[wasm_bindgen]
pub fn c198_windows(chains: &str, preview: &str) -> Result<String, JsError> {
    let windows = crate::scene::timeline::prop_windows(
        serde_json::from_str(chains).map_err(err)?,
        &serde_json::from_str(preview).map_err(err)?,
    )
    .map_err(err)?;
    serde_json::to_string(&windows).map_err(err)
}
#[wasm_bindgen]
pub fn c010_windows(
    clips: &str,
    preview: &str,
    all_layers: Option<bool>,
) -> Result<String, JsError> {
    if clips.len() > 4 << 20 || preview.len() > 1 << 20 {
        return Err(err("action manifest too large"));
    }
    let clips: Vec<_> = serde_json::from_str(clips).map_err(err)?;
    let preview = serde_json::from_str(preview).map_err(err)?;
    let result = if all_layers == Some(true) {
        crate::scene::timeline::reachable_clip_windows(clips.iter(), &preview)
    } else {
        crate::scene::timeline::clip_windows(clips, &preview)
    }
    .map_err(err)?;
    serde_json::to_string(&result).map_err(err)
}
struct OpenedWebGpu {
    surface: w::Surface<'static>,
    device: w::Device,
    queue: w::Queue,
    config: w::SurfaceConfiguration,
    format: w::TextureFormat,
    adapter_info: w::AdapterInfo,
    adapter_features: w::Features,
    adapter_limits: w::Limits,
    uncaptured_errors: std::sync::Arc<std::sync::Mutex<DiagnosticErrorLog>>,
}

async fn open_webgpu(canvas: &OffscreenCanvas) -> Result<OpenedWebGpu, JsError> {
    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::BROWSER_WEBGPU,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let surface = instance
        .create_surface(w::SurfaceTarget::OffscreenCanvas(canvas.clone()))
        .map_err(err)?;
    let adapter = instance
        .request_adapter(&w::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        })
        .await
        .map_err(err)?;
    let adapter_info = adapter.get_info();
    let adapter_features = adapter.features();
    let adapter_limits = adapter.limits();
    let required_features = adapter_features & w::Features::TEXTURE_COMPRESSION_BC;
    let (device, queue) = adapter
        .request_device(&w::DeviceDescriptor {
            required_features,
            required_limits: Renderer::required_limits(adapter_limits.clone()),
            ..Default::default()
        })
        .await
        .map_err(err)?;
    let uncaptured_errors =
        std::sync::Arc::new(std::sync::Mutex::new(DiagnosticErrorLog::new()));
    let errs_sink = std::sync::Arc::clone(&uncaptured_errors);
    device.on_uncaptured_error(std::sync::Arc::new(move |error: w::Error| {
        let msg = format!("WebGPU uncaptured error: {error}");
        push_diagnostic_error(&errs_sink, msg.clone());
        web_sys::console::error_1(&msg.into());
    }));
    let mut config = surface
        .get_default_config(&adapter, canvas.width().max(1), canvas.height().max(1))
        .ok_or_else(|| err("no WebGPU surface"))?;
    // Browser WebGPU supports GPUCanvasConfiguration.alphaMode = "premultiplied".
    // wgpu's browser capability list advertises only Opaque even for this context.
    config.alpha_mode = w::CompositeAlphaMode::PreMultiplied;
    let format = config.format.add_srgb_suffix();
    if format != config.format {
        config.view_formats.push(format);
    }
    surface.configure(&device, &config);
    Ok(OpenedWebGpu {
        surface,
        device,
        queue,
        config,
        format,
        adapter_info,
        adapter_features,
        adapter_limits,
        uncaptured_errors,
    })
}

#[derive(Default, Clone, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct WebGpuAdapterInfoHint {
    #[serde(default)]
    vendor: String,
    #[serde(default)]
    architecture: String,
    #[serde(default)]
    device: String,
    #[serde(default)]
    description: String,
    #[serde(default, skip_serializing)]
    is_fallback_adapter: Option<bool>,
}

/// Bounded WebGPU GPU model/texture cache default for long-lived single-instance
/// browser viewports (256 MiB). Can be tuned at creation or runtime via
/// `assetCacheBudgetBytes` / `setCacheBudgets`.
const DEFAULT_WEB_ASSET_CACHE_BUDGET_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebEngineOptions {
    msaa_samples: Option<u32>,
    #[serde(default)]
    asset_cache_budget_bytes: Option<u64>,
    #[serde(default)]
    is_fallback_adapter: Option<bool>,
    #[serde(default)]
    software_fallback: Option<bool>,
    #[serde(default)]
    adapter_info: Option<WebGpuAdapterInfoHint>,
}

#[wasm_bindgen]
pub struct SceneViewportEngine {
    canvas: OffscreenCanvas,
    surface: w::Surface<'static>,
    config: w::SurfaceConfiguration,
    device: w::Device,
    adapter_info: w::AdapterInfo,
    webgpu_adapter_info: Option<WebGpuAdapterInfoHint>,
    is_fallback_adapter: bool,
    software_fallback: bool,
    adapter_features: w::Features,
    adapter_limits: w::Limits,
    uncaptured_errors: std::sync::Arc<std::sync::Mutex<DiagnosticErrorLog>>,
    renderer: Renderer,
    world: ViewportScene,
    frame: RenderFrame,
    playing: bool,
    parked: bool,
    staining_templates: Option<crate::assets::StainingTemplates>,
}

fn deserialize_some<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FrameInput {
    #[serde(default)]
    quality_tier: crate::render::QualityTier,
    offscreen_budget_bytes: Option<u64>,
    #[serde(default)]
    output_color_mode: crate::render::OutputColorMode,
    gamma_slider: Option<u8>,
    color_vision_filter: Option<crate::render::ColorVisionFilter>,
    #[serde(default)]
    auto_exposure: bool,
    #[serde(default)]
    wetness: f32,
    specular_glare_gain: Option<f32>,
    subsurface_ao: Option<f32>,
    material_diffusion: Option<bool>,
    #[serde(default)]
    fur_blur: crate::render::FurBlurMode,
    #[serde(default)]
    shadow_cascades: crate::render::ShadowCascades,
    #[serde(default)]
    shadow_filter: crate::render::ShadowFilter,
    local_lights: Option<crate::scene::LocalLights>,
    #[serde(default)]
    ao_mode: crate::render::AoMode,
    #[serde(default)]
    ao_temporal: bool,
    #[serde(default)]
    taa_camera_only: bool,
    #[serde(default)]
    star_blur: crate::render::StarBlurMode,
    star_blur_rounds: Option<u8>,
    star_angle_degrees: Option<f32>,
    soft_focus_weight: Option<f32>,
    glare_depth: Option<f32>,
    glare_occlusion: Option<f32>,
    w: u32,
    h: u32,
    yaw: f32,
    pitch: f32,
    #[serde(default)]
    roll: f32,
    distance: f32,
    #[serde(default)]
    pan: [f32; 2],
    dt: f64,
    #[serde(default)]
    visor_dt: f32,
    enabled: bool,
    #[serde(default)]
    playing: bool,
    entity: Option<String>,
    transport: Option<String>,
    #[serde(default)]
    since: usize,
    #[serde(default, deserialize_with = "deserialize_some")]
    background: Option<Option<[f32; 4]>>,
}

#[wasm_bindgen]
impl SceneViewportEngine {
    pub async fn create_with_options(
        canvas: OffscreenCanvas,
        options: Option<String>,
    ) -> Result<Self, JsError> {
        let opts: WebEngineOptions = options
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(err)?
            .unwrap_or_default();
        let gpu = open_webgpu(&canvas).await?;
        let js_is_fallback = match (
            opts.is_fallback_adapter,
            opts.adapter_info
                .as_ref()
                .and_then(|info| info.is_fallback_adapter),
        ) {
            (Some(a), Some(b)) => Some(a || b),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        };
        let js_fields = opts.adapter_info.as_ref().map(|info| {
            [
                info.vendor.as_str(),
                info.architecture.as_str(),
                info.device.as_str(),
                info.description.as_str(),
            ]
        });
        let (is_fallback_adapter, software_fallback) =
            crate::render::DeviceCapabilities::classify_software_adapter(
                &gpu.adapter_info,
                js_is_fallback,
                opts.software_fallback.unwrap_or(false),
                js_fields.as_ref().map_or(&[], |fields| fields.as_slice()),
            );
        let renderer = Renderer::new(
            gpu.device.clone(),
            gpu.queue,
            gpu.format,
            RendererOptions {
                msaa_samples: opts.msaa_samples.unwrap_or(4),
                asset_cache_budget_bytes: opts
                    .asset_cache_budget_bytes
                    .unwrap_or(DEFAULT_WEB_ASSET_CACHE_BUDGET_BYTES),
                software_fallback,
            },
        )
        .map_err(err)?;
        Ok(Self {
            canvas,
            renderer,
            world: Default::default(),
            frame: Default::default(),
            playing: false,
            parked: false,
            staining_templates: None,
            surface: gpu.surface,
            device: gpu.device,
            config: gpu.config,
            adapter_info: gpu.adapter_info,
            webgpu_adapter_info: opts.adapter_info,
            is_fallback_adapter,
            software_fallback,
            adapter_features: gpu.adapter_features,
            adapter_limits: gpu.adapter_limits,
            uncaptured_errors: gpu.uncaptured_errors,
        })
    }

    /// Install a document and its selected actions as a single transaction.
    pub async fn apply_scene(
        &mut self,
        plan: &str,
        read: js_sys::Function,
        action_read: Option<js_sys::Function>,
        prepare_sampler: Option<js_sys::Function>,
    ) -> Result<String, JsError> {
        let mut plan: assembly::ScenePlan = parse(plan)?;
        let actions = std::mem::take(&mut plan.actions);
        let next = ViewportScene::build(plan, &read, self.staining_templates.as_ref())
            .await
            .map_err(err)?;
        if self.staining_templates.is_none()
            && let Some(staining) = next.cached_staining_templates()
        {
            self.staining_templates = Some(staining.clone());
        }
        let snapshot = next.snapshot().map_err(err)?;
        let old_frame = self.frame;
        let old_world = std::mem::replace(&mut self.world, next);
        let result = async {
            for mut action in actions {
                let sample = if let Some(prepare) = &prepare_sampler {
                    let rig = self.world.rig(&action.entity).ok();
                    let result = prepare
                        .call2(
                            &JsValue::UNDEFINED,
                            &action.entity.as_str().into(),
                            &rig.map(|rig| JsValue::from_str(&rig.to_string()))
                                .unwrap_or(JsValue::NULL),
                        )
                        .map_err(js_error)?;
                    let result =
                        wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&result))
                            .await
                            .map_err(js_error)?;
                    if result.is_undefined() || result.is_null() {
                        None
                    } else if let Ok(sample) = result.clone().dyn_into::<js_sys::Function>() {
                        Some(sample)
                    } else {
                        let sample = js_sys::Reflect::get(&result, &"sample".into())
                            .map_err(js_error)?
                            .dyn_into::<js_sys::Function>()
                            .map_err(|_| err("expected C010 sampler function"))?;
                        let timing = js_sys::Reflect::get(&result, &"timing".into())
                            .map_err(js_error)?;
                        if let Some(timing_json) = timing.as_string() {
                            action.apply_timing(parse(&timing_json)?);
                        }
                        Some(sample)
                    }
                } else {
                    None
                };
                self.play_action(action, action_read.as_ref().unwrap_or(&read), sample)
                    .await
                    .map_err(err)?;
            }
            self.frame
                .scene_options(self.world.scene.environment())
                .map_err(err)?;
            self.world
                .scene
                .advance(&self.world.assets, 0.)
                .map_err(err)?;
            resource::GroupResource::new("", &read)
                .confirm()
                .await
                .map_err(err)?;
            Ok::<_, JsError>(())
        }
        .await;
        if let Err(error) = result {
            self.world = old_world;
            self.frame = old_frame;
            return Err(error);
        }
        Ok(snapshot.to_string())
    }

    pub async fn dispatch(
        &mut self,
        command: &str,
        read: Option<js_sys::Function>,
        sample: Option<js_sys::Function>,
        bytes: Option<Vec<u8>>,
    ) -> Result<String, JsError> {
        let result = self
            .run_command(parse(command)?, read, sample, bytes)
            .await
            .map_err(err)?;
        Ok(result.to_string())
    }

    /// Release regenerable transient offscreen RenderTargets (MSAA, history,
    /// shadow/AO, post-process) while preserving compiled GPU pipelines, WASM
    /// state, and bounded asset caches.
    pub fn park(&mut self) -> Result<String, JsError> {
        let released = self.renderer.park();
        self.parked = true;
        Ok(json!({
            "parked": true,
            "releasedTransientBytes": released,
            "offscreenPeakBytes": self.renderer.frame_ledger().peak_bytes,
        })
        .to_string())
    }

    /// Exit parked mode and reconfigure the surface cleanly so the next frame
    /// rebuilds transient targets on demand without black frames or validation
    /// errors.
    pub fn resume(&mut self) -> Result<String, JsError> {
        self.parked = false;
        self.surface.configure(&self.device, &self.config);
        self.renderer.reset_temporal_history();
        Ok(json!({ "parked": false }).to_string())
    }

    pub fn step_and_render(&mut self, frame: &str) -> Result<String, JsError> {
        if self.parked {
            self.parked = false;
            self.surface.configure(&self.device, &self.config);
            self.renderer.reset_temporal_history();
        }
        let input: FrameInput = parse(frame)?;
        let viewport = [input.w.max(1), input.h.max(1)];
        if viewport != [self.config.width, self.config.height] {
            self.canvas.set_width(viewport[0]);
            self.canvas.set_height(viewport[1]);
            self.config.width = viewport[0];
            self.config.height = viewport[1];
            self.surface.configure(&self.device, &self.config);
        }
        self.frame.viewport = viewport;
        self.frame.camera = CameraState {
            yaw: input.yaw,
            pitch: input.pitch,
            roll: input.roll,
            zoom: input.distance,
            pan: input.pan,
        };
        self.frame.options.vfx_enabled = input.enabled;
        let mut frame = self.frame;
        frame.options.quality_tier = input.quality_tier;
        if let Some(bytes) = input.offscreen_budget_bytes {
            frame.options.offscreen_budget_bytes = bytes;
        }
        frame.options.output_color_mode = input.output_color_mode;
        frame.options.gamma_slider = input.gamma_slider.unwrap_or(50);
        frame.options.auto_exposure = input.auto_exposure;
        frame.options.color_vision_filter = input.color_vision_filter;
        frame.options.wetness = input.wetness;
        frame.options.specular_glare_gain = input.specular_glare_gain.unwrap_or(1.);
        frame.options.subsurface_ao = input.subsurface_ao.unwrap_or(1.);
        frame.options.material_diffusion = input.material_diffusion.unwrap_or(true);
        frame.options.fur_blur = input.fur_blur;
        frame.options.shadow_cascades = input.shadow_cascades;
        frame.options.shadow_filter = input.shadow_filter;
        frame.options.local_lights = input.local_lights;
        frame.options.ao_mode = input.ao_mode;
        frame.options.ao_temporal = input.ao_temporal;
        frame.options.taa_camera_only = input.taa_camera_only;
        frame.options.star_blur = input.star_blur;
        frame.options.star_blur_rounds = input.star_blur_rounds.unwrap_or(3);
        if let Some(angle) = input.star_angle_degrees {
            frame.options.star_angle_degrees = angle;
        }
        frame.options.soft_focus_weight = input.soft_focus_weight.unwrap_or(0.);
        frame.options.glare_depth = input.glare_depth;
        frame.options.glare_occlusion = input.glare_occlusion.unwrap_or(0.);
        frame.options.history_cut = input.playing != self.playing;
        let mut saved_environment = None;
        match input.background {
            Some(None) => {
                let mut env = self.world.scene.environment().clone();
                saved_environment = Some(env.clone());
                env.background = Default::default();
                self.world.scene.set_environment(env);
            }
            Some(Some(color)) => frame.options.background_color = Some(color),
            None => {}
        }
        let result = self.draw(frame, &input);
        if let Some(env) = saved_environment {
            self.world.scene.set_environment(env);
        }
        result?;
        self.playing = input.playing;
        self.world
            .finish_frame(&input)
            .map(|status| status.to_string())
            .map_err(err)
    }

    pub fn diagnostics(&self) -> Result<String, JsError> {
        let info = &self.adapter_info;
        let lim = &self.adapter_limits;
        let uncaptured: Vec<String> = self
            .uncaptured_errors
            .lock()
            .map(|g| g.snapshot())
            .unwrap_or_default();
        let stats = self.renderer.stats();
        let report = serde_json::json!({
            "assetCacheHits": stats.asset_cache_hits,
            "assetCacheMisses": stats.asset_cache_misses,
            "assetCacheEvictions": stats.asset_cache_evictions,
            "assetCacheBudgetBytes": self.renderer.options().asset_cache_budget_bytes,
            "cachedGpuBytes": stats.cached_gpu_bytes,
            "uploadedBytes": stats.uploaded_bytes,
            "liveInstances": stats.live_instances,
            "parked": self.parked,
            "uploadedTextureBytes": stats.uploaded_texture_bytes,
            "textureCacheHits": stats.texture_cache_hits,
            "textureCacheMisses": stats.texture_cache_misses,
            "liveTextures": stats.live_textures,
            "liveTextureBytes": stats.live_texture_bytes,
            "adapter": {
                "name": info.name,
                "vendor": info.vendor,
                "device": info.device,
                "deviceType": format!("{:?}", info.device_type),
                "driver": info.driver,
                "driverInfo": info.driver_info,
                "backend": format!("{:?}", info.backend),
                "isFallbackAdapter": self.is_fallback_adapter,
                "softwareFallback": self.software_fallback,
                "webgpuInfo": self.webgpu_adapter_info,
            },
            "isFallbackAdapter": self.is_fallback_adapter,
            "softwareFallback": self.software_fallback,
            "surfaceFormat": format!("{:?}", self.config.format),
            "canvasSize": [self.config.width, self.config.height],
            "msaaSamples": self.renderer.msaa_samples(),
            "deviceCapabilities": self.renderer.device_capabilities(),
            "effectiveSamples": self.renderer.frame_ledger().effective_samples,
            "effectiveTier": self.renderer.frame_ledger().tier,
            "offscreenPeakBytes": self.renderer.frame_ledger().peak_bytes,
            "bcCompression": self.device.features().contains(w::Features::TEXTURE_COMPRESSION_BC),
            "enabledFeatures": format!("{:?}", self.device.features()),
            "adapterFeatures": format!("{:?}", self.adapter_features),
            "limits": {
                "maxTextureDimension2D": lim.max_texture_dimension_2d,
                "maxBufferSize": lim.max_buffer_size,
                "maxStorageBufferBindingSize": lim.max_storage_buffer_binding_size,
                "maxUniformBufferBindingSize": lim.max_uniform_buffer_binding_size,
                "maxSampledTexturesPerShaderStage": lim.max_sampled_textures_per_shader_stage,
                "maxColorAttachments": lim.max_color_attachments,
            },
            "uncapturedErrors": uncaptured,
            "panics": wasm_panics(),
        });
        let events: Vec<_> = self
            .world
            .scene
            .diagnostics()
            .iter()
            .chain(self.renderer.diagnostics())
            .collect();
        Ok(json!({"gpu":report, "events":events}).to_string())
    }
    pub fn device_lost(&self) -> js_sys::Promise {
        let (tx, rx) = futures_channel::oneshot::channel::<String>();
        let sender = std::sync::Mutex::new(Some(tx));
        self.device
            .set_device_lost_callback(move |reason, message| {
                if let Some(tx) = sender.lock().unwrap().take() {
                    let _ = tx.send(format!("WebGPU device lost ({reason:?}): {message}"));
                }
            });
        wasm_bindgen_futures::future_to_promise(async move {
            Ok(JsValue::from_str(&rx.await.map_err(err)?))
        })
    }

    /// Backpressure the worker's frame loop on GPU completion, not just submission.
    pub fn submitted(&self) -> js_sys::Promise {
        let (tx, rx) = futures_channel::oneshot::channel();
        self.renderer
            .context()
            .queue()
            .on_submitted_work_done(move || {
                let _ = tx.send(());
            });
        wasm_bindgen_futures::future_to_promise(async move {
            rx.await.map_err(err)?;
            Ok(JsValue::UNDEFINED)
        })
    }
}

impl SceneViewportEngine {
    fn draw(&mut self, frame: RenderFrame, input: &FrameInput) -> Result<(), JsError> {
        if input.dt == 0. && input.visor_dt > 0. {
            self.world
                .scene
                .advance_visors(&self.world.assets, input.visor_dt)
                .map_err(err)?;
        }
        self.renderer
            .step_scene(&mut self.world.scene, &self.world.assets, frame, input.dt)
            .map_err(err)?;
        self.world.wrap_actions(input).map_err(err)?;
        let surface = match self.surface.get_current_texture() {
            w::CurrentSurfaceTexture::Success(v) | w::CurrentSurfaceTexture::Suboptimal(v) => v,
            other => return Err(err(format!("scene surface: {other:?}"))),
        };
        let target = surface.texture.create_view(&w::TextureViewDescriptor {
            format: Some(self.config.format.add_srgb_suffix()),
            ..Default::default()
        });
        self.renderer
            .render(&target, &self.world.scene, &self.world.assets, frame)
            .map_err(err)?;
        surface.present();
        Ok(())
    }
}

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, JsError> {
    if json.len() > 8 << 20 {
        return Err(err("scene request exceeds 8 MiB"));
    }
    serde_json::from_str(json).map_err(err)
}

/// A standalone pose sampler; no DOM, canvas or GPU device is required.
#[wasm_bindgen]
pub struct SkeletonClip(crate::animation::PapPose);

/// Names in PAP record order, including additive records. The index can be
/// passed directly to SkeletonClip.load, loadLayered or setAnimatedModel.
#[wasm_bindgen(js_name = animationRecords)]
pub fn animation_records(bytes: &[u8]) -> Result<Vec<String>, JsError> {
    let pap = crate::animation::parse_pap(bytes).map_err(err)?;
    Ok(pap
        .records()
        .map(|r| String::from_utf8_lossy(r.name).into_owned())
        .collect())
}

#[wasm_bindgen]
impl SkeletonClip {
    #[wasm_bindgen(js_name = loadNamed)]
    pub fn load_named(sklb: &[u8], pap: Vec<u8>, name: &str) -> Result<SkeletonClip, JsError> {
        crate::animation::PapPose::named(sklb, pap, name.as_bytes())
            .map(Self)
            .map_err(err)
    }
    pub fn load(sklb: &[u8], pap: Vec<u8>, record: usize) -> Result<SkeletonClip, JsError> {
        crate::animation::PapPose::new(sklb, pap, record)
            .map(Self)
            .map_err(err)
    }

    /// Normal base plus one additive record, both driven by boneWorld's seconds.
    #[wasm_bindgen(js_name = loadLayered)]
    pub fn load_layered(
        sklb: &[u8],
        base: Vec<u8>,
        record: usize,
        overlay: Vec<u8>,
        overlay_record: usize,
        weight: f32,
    ) -> Result<SkeletonClip, JsError> {
        crate::animation::PapPose::with_additive(
            sklb,
            base,
            record,
            overlay,
            overlay_record,
            weight,
        )
        .map(Self)
        .map_err(err)
    }

    #[wasm_bindgen(js_name = durationSeconds)]
    pub fn duration_seconds(&self) -> f64 {
        self.0.duration_seconds()
    }
    /// Evaluate once, mix as needed, then read multiple bones without seeking.
    pub fn sample(&mut self, seconds: f64) -> Result<(), JsError> {
        if !(0. ..=self.0.duration_seconds()).contains(&seconds) {
            return Err(err("time outside clip duration"));
        }
        self.0.sample(seconds).map_err(err)
    }
    #[wasm_bindgen(js_name=blendCurrent)]
    pub fn blend_current(
        &mut self,
        other: &SkeletonClip,
        weight: f32,
        subtree: Option<String>,
    ) -> Result<(), JsError> {
        self.0
            .blend_current(&other.0, weight, subtree.as_deref().map(str::as_bytes))
            .map_err(err)
    }
    #[wasm_bindgen(js_name=currentBoneWorld)]
    pub fn current_bone_world(&self, name: &str) -> Result<Vec<f32>, JsError> {
        self.0
            .bone_world(name.as_bytes())
            .map(|m| m.to_cols_array().to_vec())
            .ok_or_else(|| err(format!("unknown bone: {name}")))
    }
    #[wasm_bindgen(js_name=currentLocalPose)]
    pub fn current_local_pose(&self, names: Vec<String>) -> Result<Vec<f32>, JsError> {
        self.0
            .local_pose(names.iter().map(String::as_bytes))
            .map_err(err)
    }
    #[wasm_bindgen(js_name=currentRetargetedLocalPose)]
    pub fn current_retargeted_local_pose(
        &self,
        names: Vec<String>,
        target_rest: &[f32],
    ) -> Result<Vec<f32>, JsError> {
        self.0
            .retargeted_local_pose(names.iter().map(String::as_bytes), target_rest)
            .map_err(err)
    }
    #[wasm_bindgen(js_name = restBoneWorld)]
    pub fn rest_bone_world(&self, name: &str) -> Result<Vec<f32>, JsError> {
        self.0
            .rest_bone_world(name.as_bytes())
            .map(|m| m.to_cols_array().to_vec())
            .ok_or_else(|| err(format!("unknown bone: {name}")))
    }
    #[wasm_bindgen(js_name = localPose)]
    pub fn local_pose(&mut self, names: Vec<String>, seconds: f64) -> Result<Vec<f32>, JsError> {
        self.sample(seconds)?;
        self.current_local_pose(names)
    }
    #[wasm_bindgen(js_name = retargetedLocalPose)]
    pub fn retargeted_local_pose(
        &mut self,
        names: Vec<String>,
        target_rest: &[f32],
        seconds: f64,
    ) -> Result<Vec<f32>, JsError> {
        self.sample(seconds)?;
        self.current_retargeted_local_pose(names, target_rest)
    }

    #[wasm_bindgen(js_name = boneWorld)]
    pub fn bone_world(&mut self, name: &str, seconds: f64) -> Result<Vec<f32>, JsError> {
        self.sample(seconds)?;
        self.current_bone_world(name)
    }
}
