use crate::scene::{EffectAssets, EffectPlayer};
use crate::assets::resource::MemoryResource;
use std::collections::HashMap;
use wasm_bindgen::prelude::*;
use web_sys::OffscreenCanvas;
use wgpu as w;
#[path = "web_dependencies.rs"]
mod dependencies;
#[cfg(feature = "assembly-audit")]
pub(super) use dependencies::Probe;

fn err(e: impl std::fmt::Display) -> JsError {
    JsError::new(&e.to_string())
}

const MAX_RING_ENTRIES: usize = 64;
static WASM_PANICS: std::sync::Mutex<std::collections::VecDeque<String>> =
    std::sync::Mutex::new(std::collections::VecDeque::new());

fn push_ring(ring: &std::sync::Mutex<std::collections::VecDeque<String>>, msg: String) {
    if let Ok(mut guard) = ring.lock() {
        if guard.len() >= MAX_RING_ENTRIES {
            guard.pop_front();
        }
        guard.push_back(msg);
    }
}

#[wasm_bindgen(start)]
pub fn diagnostics() {
    std::panic::set_hook(Box::new(|info| {
        let text = info.to_string();
        push_ring(&WASM_PANICS, text.clone());
        web_sys::console::error_1(&text.into());
    }));
}

#[wasm_bindgen]
pub fn wasm_panics() -> Vec<String> {
    WASM_PANICS
        .lock()
        .map(|g| g.iter().cloned().collect())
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
    if scene_json.len() > 8 << 20 {
        return Err(err("scene document too large"));
    }
    let scene: crate::scene::SceneDocument = serde_json::from_str(scene_json).map_err(err)?;
    let selection: Option<crate::scene::SceneSelection> = selection_json
        .as_deref()
        .map(serde_json::from_str)
        .transpose()
        .map_err(err)?;
    let compiled = crate::scene::compile_scene_document(&scene, selection.as_ref()).map_err(err)?;
    serde_json::to_string(&compiled).map_err(err)
}

/// Logical files of one owner + its effect closure, filled by a host's asset resolver.
#[wasm_bindgen]
#[derive(Default)]
pub struct EffectFiles {
    files: HashMap<String, Vec<u8>>,
    bytes: usize,
}
#[wasm_bindgen]
impl EffectFiles {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self::default()
    }
    pub fn add(&mut self, path: String, bytes: Vec<u8>) -> Result<(), JsError> {
        if self.files.len() >= crate::scene::actor::MAX_FILES
            || bytes.len() > crate::scene::actor::MAX_FILE_BYTES
            || self.bytes + bytes.len() > crate::scene::actor::MAX_BUNDLE_BYTES
            || self.files.contains_key(&path)
        {
            return Err(err("duplicate or oversized effect bundle"));
        }
        self.bytes += bytes.len();
        self.files.insert(path, bytes);
        Ok(())
    }
}

#[wasm_bindgen]
pub struct DressedActor(crate::scene::actor::ActorAssets);

#[wasm_bindgen]
impl DressedActor {
    /// `customize` is the 26-byte ActorCustomize. Equipment uses decimal strings
    /// for the packed IDs, so the JS number representation cannot lose bits.
    pub fn load(
        files: EffectFiles,
        customize: &[u8],
        equipment: &str,
    ) -> Result<DressedActor, JsError> {
        if equipment.len() > 65536 {
            return Err(err("oversized equipment list"));
        }
        let req = crate::scene::actor::ActorRequest {
            customize: customize
                .try_into()
                .map_err(|_| err("expected 26 ActorCustomize bytes"))?,
            equipment: serde_json::from_str(equipment).map_err(err)?,
        }
        .dressed()
        .map_err(err)?;
        crate::scene::actor::ActorAssets::load(&mut MemoryResource::new(files.files), &req)
            .map(Self)
            .map_err(err)
    }
    pub fn bone_names(&self) -> Vec<String> {
        self.0.skeleton.bone_names.clone()
    }
    pub fn rest_locals(&self) -> Vec<f32> {
        self.0
            .skeleton
            .rest_pose
            .iter()
            .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
            .collect()
    }
}

pub(crate) fn actor_locals(
    sample: &js_sys::Function,
    seconds: f64,
    count: usize,
) -> Result<Vec<f32>, JsError> {
    let v = sample
        .call1(&JsValue::UNDEFINED, &seconds.into())
        .map_err(|e| err(format!("actor sampler: {e:?}")))?
        .dyn_into::<js_sys::Float32Array>()
        .map_err(|_| err("expected Float32Array actor pose"))?;
    if v.length() as usize != count * 10 {
        return Err(err("actor pose length mismatch"));
    }
    Ok(v.to_vec())
}

#[wasm_bindgen]
pub struct SceneViewportEngine {
    actor_motion: Option<js_sys::Function>,
    actor_uses_parent_clock: bool,
    canvas: OffscreenCanvas,
    owner: crate::assets::LoadedModel,
    options: crate::render::PreparedModelOptions,
    surface: w::Surface<'static>,
    device: w::Device,
    config: w::SurfaceConfiguration,
    adapter_info: w::AdapterInfo,
    adapter_features: w::Features,
    adapter_limits: w::Limits,
    uncaptured_errors: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<String>>>,
    player: EffectPlayer,
    hand: Option<(js_sys::Function, [f32; 16])>,
    action_hand: Option<(
        js_sys::Function,
        Option<[f32; 16]>,
        Option<crate::scene::timeline::BindTarget>,
    )>,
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
pub fn c010_windows(clips: &str, preview: &str) -> Result<String, JsError> {
    if clips.len() > 4 << 20 || preview.len() > 1 << 20 {
        return Err(err("action manifest too large"));
    }
    let result = crate::scene::timeline::clip_windows(
        serde_json::from_str(clips).map_err(err)?,
        &serde_json::from_str(preview).map_err(err)?,
    )
    .map_err(err)?;
    serde_json::to_string(&result).map_err(err)
}
impl SceneViewportEngine {
    fn action_for_endpoint(&mut self, entity: Option<&str>) -> Result<&mut super::timeline::ActionPlayer, JsError> {
        match entity {
            Some(id) => self.player.entity_program(id).map_err(err),
            None => self.player.action_player_mut().ok_or_else(|| err("no active action")),
        }
    }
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
    uncaptured_errors: std::sync::Arc<std::sync::Mutex<std::collections::VecDeque<String>>>,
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
            required_limits: crate::render::ModelRenderContext::required_limits(adapter_limits.clone()),
            ..Default::default()
        })
        .await
        .map_err(err)?;
    let uncaptured_errors = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::new()));
    let errs_sink = std::sync::Arc::clone(&uncaptured_errors);
    device.on_uncaptured_error(std::sync::Arc::new(move |error: w::Error| {
        let msg = format!("WebGPU uncaptured error: {error}");
        push_ring(&errs_sink, msg.clone());
        web_sys::console::error_1(&msg.into());
    }));
    let mut config = surface
        .get_default_config(&adapter, canvas.width().max(1), canvas.height().max(1))
        .ok_or_else(|| err("no WebGPU surface"))?;
    let caps = surface.get_capabilities(&adapter);
    if caps.alpha_modes.contains(&w::CompositeAlphaMode::PreMultiplied) {
        config.alpha_mode = w::CompositeAlphaMode::PreMultiplied;
    }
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

#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebEngineOptions {
    msaa_samples: Option<u32>,
}

#[wasm_bindgen]
impl SceneViewportEngine {
    /// Open an empty unified PBR + VFX scene configured by an optional JSON options object
    /// (`{ "msaaSamples": 1 | 4 }`).
    pub async fn create_with_options(
        canvas: OffscreenCanvas,
        options_json: Option<String>,
    ) -> Result<Self, JsError> {
        let parsed: WebEngineOptions = options_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(err)?
            .unwrap_or_default();
        let msaa_samples = parsed.msaa_samples.unwrap_or(4);
        if !matches!(msaa_samples, 1 | 4) {
            return Err(err("MSAA sample count must be 1 or 4"));
        }
        Self::create_scene_with_msaa(canvas, msaa_samples).await
    }

    /// Open an empty unified PBR + VFX scene with no mandatory weapon owner.
    pub async fn create_scene(canvas: OffscreenCanvas) -> Result<Self, JsError> {
        Self::create_scene_with_msaa(canvas, 1).await
    }

    /// Empty scene 的 MSAA 变体；浏览器预览默认使用 4x。
    pub async fn create_scene_with_msaa(
        canvas: OffscreenCanvas,
        msaa_samples: u32,
    ) -> Result<Self, JsError> {
        let gpu = open_webgpu(&canvas).await?;
        let player = EffectPlayer::new_empty_with_msaa(
            gpu.device.clone(),
            gpu.queue,
            gpu.format,
            msaa_samples,
        );
        Ok(Self {
            actor_motion: None,
            actor_uses_parent_clock: false,
            canvas,
            owner: crate::scene::empty_model_data(),
            options: crate::render::PreparedModelOptions::default().with_component_preview_layout(false),
            surface: gpu.surface,
            device: gpu.device,
            config: gpu.config,
            adapter_info: gpu.adapter_info,
            adapter_features: gpu.adapter_features,
            adapter_limits: gpu.adapter_limits,
            uncaptured_errors: gpu.uncaptured_errors,
            player,
            hand: None,
            action_hand: None,
        })
    }
    pub async fn create(
        canvas: OffscreenCanvas,
        main: u64,
        files: EffectFiles,
    ) -> Result<Self, JsError> {
        Self::create_with_msaa(canvas, main, files, 1).await
    }

    /// Weapon scene 的 MSAA 变体；浏览器预览默认使用 4x。
    pub async fn create_with_msaa(
        canvas: OffscreenCanvas,
        main: u64,
        files: EffectFiles,
        msaa_samples: u32,
    ) -> Result<Self, JsError> {
        let mut source = MemoryResource::new(files.files);
        let (owner, options) = crate::scene::prop::load_weapon_geometry(&mut source, main).map_err(err)?;
        use crate::assets::resource::Resource;
        let owner_path = owner
            .loaded_paths
            .iter()
            .find(|p| p.ends_with(".mdl"))
            .ok_or_else(|| err("missing owner MDL"))?;
        let points =
            crate::scene::pose::mdl_points(&source.read(owner_path).map_err(err)?).map_err(err)?;
        let gpu = open_webgpu(&canvas).await?;
        let renderer = crate::render::ModelRenderer::new_with_skeleton_and_prepared_options_and_msaa(
            gpu.device.clone(),
            gpu.queue,
            gpu.format,
            &owner,
            options.clone(),
            None,
            msaa_samples,
        );
        let mut player = EffectPlayer::from_renderer(renderer, Default::default());
        player.standalone_points = points;
        Ok(Self {
            actor_motion: None,
            actor_uses_parent_clock: false,
            canvas,
            owner,
            options,
            surface: gpu.surface,
            device: gpu.device,
            config: gpu.config,
            adapter_info: gpu.adapter_info,
            adapter_features: gpu.adapter_features,
            adapter_limits: gpu.adapter_limits,
            uncaptured_errors: gpu.uncaptured_errors,
            player,
            hand: None,
            action_hand: None,
        })
    }
    pub fn attach(&mut self, files: EffectFiles) -> Result<(), JsError> {
        let mut mounts = crate::assets::load_weapon_vfx_attachments_from_resource(
            &mut MemoryResource::new(files.files),
            &self.owner,
        )
        .map_err(err)?
        .ok_or_else(|| err("no mounted VFX"))?;
        crate::scene::item_vfx::refine_attachments(&mut mounts);
        self.player.renderer.set_model_with_skeleton(
            &self.owner,
            self.options.clone(),
            crate::scene::pose::owner_skeleton(&mounts),
        );
        self.player.set_mounts(mounts);
        Ok(())
    }
    /// Fit the owner's skinning buffer without constructing a resident AVFX.
    pub fn prepare_skeleton(&mut self, files: EffectFiles) -> Result<(), JsError> {
        if self.player.pose.is_some() {
            return Ok(());
        }
        let path = crate::assets::weapon_skeleton_path(self.owner.model_main.model_id);
        let bytes = files
            .files
            .get(&path)
            .ok_or_else(|| err(format!("missing {path}")))?;
        let skeleton = crate::assets::load_skeleton_from_sklb_bytes(bytes).map_err(err)?;
        self.player.renderer.set_model_with_skeleton(
            &self.owner,
            self.options.clone(),
            Some(&skeleton),
        );
        self.player.pose = Some(crate::scene::pose::OwnerPose::from_bind(skeleton));
        Ok(())
    }
    pub fn has_bc_compression(&self) -> bool {
        self.device
            .features()
            .contains(w::Features::TEXTURE_COMPRESSION_BC)
    }

    pub fn set_pan(&mut self, x: f32, y: f32) -> Result<(), JsError> {
        self.player.set_pan([x, y]).map_err(err)
    }
    pub fn set_camera_roll(&mut self, roll: f32) -> Result<(), JsError> {
        self.player.set_camera_roll(roll).map_err(err)
    }
    pub fn set_background(&mut self, r: f32, g: f32, b: f32, a: f32) -> Result<(), JsError> {
        self.player
            .set_background_color(Some([r, g, b, a]))
            .map_err(err)
    }
    pub fn clear_background(&mut self) {
        let _ = self.player.set_background_color(None);
    }
    pub fn set_lighting(
        &mut self,
        yaw: f32,
        key_intensity: f32,
        ambient_intensity: f32,
    ) -> Result<(), JsError> {
        self.player
            .set_lighting(yaw, key_intensity, ambient_intensity)
            .map_err(err)
    }
    pub fn graph_object(
        &mut self,
        node: &str,
        spec: &str,
        animation: Option<String>,
        files: EffectFiles,
    ) -> Result<String, JsError> {
        let spec = serde_json::from_str(spec).map_err(err)?;
        let anim = animation
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(err)?;
        let node: crate::scene::entities::NodeSpec = serde_json::from_str(node).map_err(err)?;
        let id = node.id.clone();
        self.player
            .add_scene_object(
                node,
                &mut MemoryResource::new(files.files),
                &spec,
                anim.as_ref(),
            )
            .map_err(err)?;
        serde_json::to_string(&self.player.entity_playback(&id)).map_err(err)
    }
    pub fn graph_weapon(
        &mut self,
        node: &str,
        main: u64,
        resident: bool,
        animation: Option<String>,
        files: EffectFiles,
    ) -> Result<String, JsError> {
        let node: crate::scene::entities::NodeSpec = serde_json::from_str(node).map_err(err)?;
        let id = node.id.clone();
        let anim = animation
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(err)?;
        self.player
            .add_scene_weapon(
                node,
                &mut MemoryResource::new(files.files),
                main,
                resident,
                anim.as_ref(),
            )
            .map_err(err)?;
        serde_json::to_string(&self.player.entity_playback(&id)).map_err(err)
    }
    pub fn graph_actor(
        &mut self,
        node: &str,
        data: DressedActor,
        sample: js_sys::Function,
    ) -> Result<(), JsError> {
        let count = data.0.skeleton.bone_count();
        self.player
            .add_scene_actor(serde_json::from_str(node).map_err(err)?, data.0, move |t| {
                actor_locals(&sample, t, count).map_err(|e| anyhow::anyhow!("{e:?}"))
            })
            .map_err(err)
    }
    pub fn entity_action_pose(
        &mut self,
        id: &str,
        sample: Option<js_sys::Function>,
    ) -> Result<(), JsError> {
        self.player
            .set_entity_action_pose(
                id,
                sample.map(|f| {
                    Box::new(move |t: f64| {
                        let v = f
                            .call1(&JsValue::UNDEFINED, &t.into())
                            .map_err(|e| anyhow::anyhow!("{e:?}"))?
                            .dyn_into::<js_sys::Float32Array>()
                            .map_err(|_| anyhow::anyhow!("invalid action pose"))?;
                        Ok(v.to_vec())
                    }) as Box<dyn FnMut(f64) -> anyhow::Result<Vec<f32>>>
                }),
            )
            .map_err(err)
    }
    pub fn graph_evaluate(&mut self) -> Result<(), JsError> {
        self.player.evaluate_entities().map_err(err)
    }
    pub fn graph_reparent(
        &mut self,
        id: &str,
        parent: Option<String>,
        anchor: Option<String>,
        offset: Option<Vec<f32>>,
        rigid: bool,
    ) -> Result<(), JsError> {
        let matrix = offset
            .map(|v| v.try_into().map_err(|_| err("expected 4x4 transform")))
            .transpose()?;
        self.player
            .set_entity_attachment(id, parent.as_deref(), anchor.as_deref(), matrix, rigid)
            .map_err(err)
    }
    pub fn entity_world(&self, id: &str, bone: Option<String>) -> Result<Vec<f32>, JsError> {
        self.player
            .entity_world(id, bone.as_deref())
            .map(|x| x.to_vec())
            .map_err(err)
    }
    pub fn graph_clock(&self, id: &str) -> Option<f64> {
        self.player.instances.clock(id)
    }
    pub fn graph_visible(&self, id: &str) -> Option<bool> {
        self.player.instances.visible(id)
    }
    pub fn graph_seek(&mut self, t: f64) {
        self.player
            .instances
            .seek(self.player.clock.host_tick as f64 / 60., t);
    }
    pub fn graph_select(
        &mut self,
        id: &str,
        name: &str,
        duration: Option<f64>,
        synced: bool,
    ) -> Result<(), JsError> {
        self.player
            .instances
            .select(id, name, duration, synced)
            .map_err(err)
    }
    pub fn graph_enabled(&mut self, id: &str, on: bool) -> Result<(), JsError> {
        self.player.instances.enable(id, on).map_err(err)
    }
    pub fn graph_clear(&mut self) {
        self.player.clear_entities();
    }
    pub fn graph_remove(&mut self, id: &str) -> Result<(), JsError> {
        self.player.instances.remove(id).map_err(err)
    }
    pub fn graph_residents(&self) -> Result<String, JsError> {
        serde_json::to_string(&self.player.instances.residents()).map_err(err)
    }
    pub fn graph_resident_enabled(&mut self, id: &str, on: bool) -> Result<(), JsError> {
        self.player
            .instances
            .set_resident_enabled(id, on)
            .map_err(err)
    }
    pub fn graph_resident_replay(&mut self, id: Option<String>) -> Result<(), JsError> {
        self.player
            .instances
            .replay_resident(id.as_deref())
            .map_err(err)
    }
    pub fn bind_actor_to_object(&mut self, anchor: &str, offset: &[f32]) -> Result<(), JsError> {
        self.player
            .bind_actor_to_object(
                anchor,
                offset
                    .try_into()
                    .map_err(|_| err("expected 4x4 attachment offset"))?,
            )
            .map_err(err)
    }
    pub fn set_object_motion(&mut self, time: f64, paused: bool) -> Result<(), JsError> {
        self.player.set_object_motion(time, paused).map_err(err)
    }
    /// Frames actually sampled for object→actor attachments, in scene space.
    pub fn attachment_frames(&self) -> Result<Vec<f32>, JsError> {
        let (name, _) = self
            .player
            .actor_anchor
            .as_ref()
            .ok_or_else(|| err("no object-to-actor attachment"))?;
        let parent = self.player.object_anchor_world(name).map_err(err)?;
        let actor = self.player.actor.as_ref().ok_or_else(|| err("no actor"))?;
        let mut frames = [parent.to_cols_array(), actor.placement.to_cols_array()].concat();
        if let Some(frame) = self.player.pose.as_ref().and_then(|p| p.sampled_root) {
            frames.extend(actor.grip_bone_world());
            frames.extend(frame.to_cols_array());
        }
        Ok(frames)
    }
    pub fn set_standalone(
        &mut self,
        spec_json: &str,
        files: EffectFiles,
        animation_json: Option<String>,
    ) -> Result<String, JsError> {
        let spec: crate::scene::standalone::StandaloneSpec =
            serde_json::from_str(spec_json).map_err(err)?;
        let animation = animation_json
            .as_deref()
            .map(serde_json::from_str)
            .transpose()
            .map_err(err)?;
        self.player
            .set_standalone_animated(
                &mut MemoryResource::new(files.files),
                &spec,
                animation.as_ref(),
            )
            .map_err(err)?;
        serde_json::to_string(&self.player.standalone_playback()).map_err(err)
    }
    pub fn select_standalone_animation(&mut self, record: &str) -> Result<(), JsError> {
        self.player.select_standalone_animation(record).map_err(err)
    }
    pub fn seek_standalone_animation(&mut self, seconds: f64) -> Result<(), JsError> {
        self.player.seek_standalone_animation(seconds).map_err(err)
    }
    pub fn standalone_seconds(&self) -> Option<f64> {
        self.player.standalone_seconds()
    }
    pub fn set_territory(&mut self, id: u32, read: js_sys::Function) -> Result<(), JsError> {
        self.player.set_territory(id, &mut dependencies::Probe(read)).map_err(err)
    }

    pub fn clear_territory(&mut self) {
        self.player.clear_territory();
    }

    pub fn clear_standalone(&mut self) {
        self.player.clear_standalone();
    }
    pub fn add_prop(
        &mut self,
        id: String,
        main: u64,
        bone: String,
        grip: &[f32],
        files: EffectFiles,
        timeline: Option<String>,
    ) -> Result<(), JsError> {
        let timeline = timeline.map(|v| serde_json::from_str(&v)).transpose().map_err(err)?;
        let grip: [f32; 16] = grip
            .try_into()
            .map_err(|_| err("expected 16-element prop grip matrix"))?;
        let data = crate::scene::prop::PropAssets::load(&mut MemoryResource::new(files.files), main, true)
            .map_err(err)?;
        self.player.add_prop(id, data, bone, grip, timeline).map_err(err)
    }
    pub fn set_prop_visible(&mut self, id: &str, visible: bool) -> Result<(), JsError> {
        self.player.set_prop_visible(id, visible).map_err(err)
    }
    pub fn clear_props(&mut self) {
        self.player.clear_props();
    }
    pub fn set_action_occurrence_enabled(
        &mut self,
        occurrence: usize,
        enabled: bool,
    ) -> Result<(), JsError> {
        self.player
            .action_player_mut()
            .ok_or_else(|| err("no active action"))?
            .set_occurrence_enabled(occurrence, enabled);
        Ok(())
    }
    pub fn seek_action(&mut self, seconds: f64) -> Result<(), JsError> {
        let action_hand = self.action_hand.clone();
        self.player
            .seek_action_with_host(seconds, |player, age| {
                if let Some((sample, grip, target)) = &action_hand {
                    if let Some(grip) = grip {
                        sample_grip(player, sample, grip, age)?;
                    } else {
                        let n = player
                            .actor_skeleton()
                            .ok_or_else(|| anyhow::anyhow!("actor removed"))?
                            .bone_count();
                        player.set_actor_locals(
                            &actor_locals(sample, age, n).map_err(|e| anyhow::anyhow!("{e:?}"))?,
                        )?;
                    }
                    if let Some(target) = target {
                        refresh_action_weapon(player, *target)?;
                    } else if grip.is_none() {
                        player.refresh_equipped_action_weapons()?;
                    }
                }
                Ok(())
            })
            .map_err(err)
    }
    pub fn reset(&mut self) {
        self.player.reset();
    }
    pub fn replay_with_random_seed(&mut self, words: &[u32]) -> Result<(), JsError> {
        self.player.replay_with_random_seed(
            words
                .try_into()
                .map_err(|_| err("expected four RNG words"))?,
        );
        Ok(())
    }
    pub fn random_state(&self) -> Vec<u32> {
        self.player.random_state().to_vec()
    }
    pub fn set_actor_placement(
        &mut self,
        position: &[f32],
        rotation: &[f32],
    ) -> Result<(), JsError> {
        self.player
            .set_actor_placement(
                position.try_into().map_err(|_| err("expected xyz"))?,
                rotation.try_into().map_err(|_| err("expected xyzw"))?,
            )
            .map_err(err)
    }
    pub fn show_residents(&mut self, visible: bool, replay: bool) {
        self.player.set_resident_visible(visible);
        if visible && replay {
            self.player.replay_residents();
            self.player.instances.reset_effects();
        }
    }

    /// Inspect the mounted instances, not the list of files in an input bundle.
    pub fn has_residents(&self) -> bool {
        let p = &self.player;
        p.instances.has_residents()
            || !p.mounts.attachments.is_empty()
            || !p.standalone_mounts.attachments.is_empty()
            || p.actor
                .as_ref()
                .is_some_and(|a| !a.vfx_mounts.attachments.is_empty())
            || p.props
                .iter()
                .any(|prop| prop.visible && !prop.mounts.attachments.is_empty())
    }
    pub fn set_offhand(
        &mut self,
        main: u64,
        owner: &str,
        mounts: &str,
        files: EffectFiles,
        grip: &[f32],
    ) -> Result<(), JsError> {
        let mounts: Vec<String> = serde_json::from_str(mounts).map_err(err)?;
        self.player
            .install_offhand(
                &mut MemoryResource::new(files.files),
                main,
                !mounts.is_empty(),
                crate::scene::offhand::OffhandOptions {
                    grip: grip
                        .try_into()
                        .map_err(|_| err("expected 4x4 offhand grip"))?,
                },
                Some((owner, &mounts)),
            )
            .map_err(err)
    }
    pub fn clear_offhand(&mut self) {
        self.player.clear_offhand();
    }
    pub fn offhand_diagnostics(&self) -> Vec<String> {
        self.player
            .offhand
            .as_ref()
            .map_or_else(Vec::new, |o| o.diagnostics())
    }
    pub fn set_owner_visible(&mut self, visible: bool) {
        self.player.set_owner_visible(visible);
    }
    pub fn set_offhand_visible(&mut self, visible: bool) -> Result<(), JsError> {
        self.player.set_offhand_visible(visible).map_err(err)
    }
    pub fn trigger_offhand(&mut self, scheduler: i32, trigger: i32) -> Result<bool, JsError> {
        self.player.trigger_offhand(scheduler, trigger).map_err(err)
    }

    /// Optional actor track; the existing weapon-only API does not need this.
    pub fn set_actor(
        &mut self,
        actor: DressedActor,
        bone: &str,
        grip: &[f32],
        sample: js_sys::Function,
    ) -> Result<(), JsError> {
        let grip = grip
            .try_into()
            .map_err(|_| err("expected 4x4 actor grip"))?;
        let initial = actor_locals(&sample, 0., actor.0.skeleton.bone_count())?;
        self.player
            .install_actor_locals(actor.0, bone, grip, &initial)
            .map_err(err)?;
        self.hand = None;
        self.actor_motion = Some(sample);
        self.actor_uses_parent_clock = false;
        Ok(())
    }
    pub fn set_actor_parent_clock(&mut self, enabled: bool) -> Result<(), JsError> {
        if enabled && self.player.standalone_motion.is_none() {
            return Err(err("parent has no motion clock"));
        }
        self.actor_uses_parent_clock = enabled;
        Ok(())
    }
    pub fn clear_actor(&mut self) -> Result<(), JsError> {
        self.player.clear_actor().map_err(err)?;
        self.actor_motion = None;
        Ok(())
    }
    pub fn update_actor(&mut self, actor: DressedActor) -> Result<(), JsError> {
        self.player.update_actor(actor.0).map_err(err)
    }
    pub fn actor_partial_rigs(&self) -> Vec<String> {
        self.player.actor_partial_rigs()
    }
    pub fn actor_partial_names(&self, path: &str) -> Result<Vec<String>, JsError> {
        self.player
            .actor_partial_skeleton(path)
            .map(|s| s.bone_names.clone())
            .ok_or_else(|| err("unknown partial rig"))
    }
    pub fn actor_partial_rest(&self, path: &str) -> Result<Vec<f32>, JsError> {
        Ok(self
            .player
            .actor_partial_skeleton(path)
            .ok_or_else(|| err("unknown partial rig"))?
            .rest_pose
            .iter()
            .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
            .collect())
    }
    pub fn set_actor_partial_pose(&mut self, path: &str, locals: &[f32]) -> Result<(), JsError> {
        self.player
            .set_actor_partial_locals(path, locals)
            .map_err(err)
    }
    pub fn clear_actor_partial(&mut self, path: &str) -> Result<(), JsError> {
        self.player.clear_actor_partial(path).map_err(err)
    }
    pub fn set_actor_partial_clip(
        &mut self,
        path: &str,
        pap: &[u8],
        name: &str,
        looping: bool,
    ) -> Result<f32, JsError> {
        self.player
            .set_actor_partial_clip(path, pap, name, looping)
            .map_err(err)
    }
    pub fn play_action(
        &mut self,
        events: &str,
        preview: &str,
        files: EffectFiles,
    ) -> Result<(), JsError> {
        self.install_action(None, events, preview, files)
    }
    pub fn install_action(
        &mut self,
        entity: Option<String>,
        events: &str,
        preview: &str,
        files: EffectFiles,
    ) -> Result<(), JsError> {
        if events.len() > 4 << 20 || preview.len() > 1 << 20 {
            return Err(err("action manifest too large"));
        }
        use crate::assets::resource::Resource;
        let mut source = MemoryResource::new(files.files);
        let (action, draw) = crate::scene::timeline::ActionPlayer::load(
            serde_json::from_str(events).map_err(err)?,
            serde_json::from_str(preview).map_err(err)?,
            |path| source.read(path).map_err(anyhow::Error::from),
        )
        .map_err(err)?;
        if let Some(id) = entity {
            self.player
                .play_entity_action(&id, action, draw)
                .map_err(err)?;
        } else {
            self.player.play_action(action, draw);
        }
        Ok(())
    }
    pub fn entity_action_time(&self, id: &str) -> Option<f64> {
        self.player.entity_action_age(id)
    }
    /// Install the displayed camera before a host can seek the newly loaded action.
    pub fn prime_action_camera(
        &mut self,
        entity: Option<String>,
        w: u32,
        h: u32,
        yaw: f32,
        pitch: f32,
        zoom: f32,
    ) -> Result<(), JsError> {
        self.player.evaluate_entities().map_err(err)?;
        let view = self.player.camera_view(
            [w.max(1), h.max(1)],
            yaw,
            pitch,
            zoom,
            crate::render::ModelRenderOptions {
                camera_roll: self.player.camera_roll,
                ..Default::default()
            },
        );
        self.action_for_endpoint(entity.as_deref())?
            .set_camera_view(view)
            .map_err(err)
    }
    pub fn seek_entity_action(&mut self, id: &str, t: f64) -> Result<(), JsError> {
        self.player.seek_entity_action(id, t).map_err(err)
    }
    pub fn stop_entity_action(&mut self, id: &str) -> Result<(), JsError> {
        self.player.stop_entity_action(id).map_err(err)
    }
    pub fn entity_endpoint(&mut self, id: &str, e: &str) -> Result<(), JsError> {
        self.player
            .bind_entity_endpoint(id, serde_json::from_str(e).map_err(err)?)
            .map_err(err)
    }
    pub fn entity_occurrence_enabled(
        &mut self,
        id: &str,
        i: usize,
        on: bool,
    ) -> Result<(), JsError> {
        self.player
            .entity_program(id)
            .map_err(err)?
            .set_occurrence_enabled(i, on);
        Ok(())
    }
    pub fn entity_action_status(&mut self, id: &str, since: usize) -> Result<String, JsError> {
        let p = self.player.entity_program(id).map_err(err)?;
        serde_json::to_string(&(
            p.finished(),
            p.diagnostics.len(),
            p.diagnostics.get(since..).unwrap_or_default(),
        ))
        .map_err(err)
    }
    pub fn stop_action(&mut self) {
        self.player.clear_action();
    }
    pub fn trigger_action(
        &mut self,
        occurrence: usize,
        scheduler: i32,
        trigger: i32,
    ) -> Result<bool, JsError> {
        let Some(p) = self.player.action_player_mut() else {
            return Ok(false);
        };
        p.trigger(occurrence, scheduler, trigger).map_err(err)
    }
    pub fn fade_action(
        &mut self,
        occurrence: usize,
        scheduler: i32,
        frames: i32,
        mode: u32,
        keep: bool,
    ) -> Result<bool, JsError> {
        let Some(p) = self.player.action_player_mut() else {
            return Ok(false);
        };
        p.fade(occurrence, scheduler, frames, mode, keep)
            .map_err(err)
    }
    pub fn trigger_resident(
        &mut self,
        owner_mdl: &str,
        scheduler: i32,
        trigger: i32,
    ) -> Result<bool, JsError> {
        self.player
            .trigger_resident(owner_mdl, scheduler, trigger)
            .map_err(err)
    }
    pub fn action_warning_count(&self) -> usize {
        self.player
            .action
            .as_ref()
            .map_or(0, |(action, _)| action.diagnostics.len())
    }
    pub fn action_finished(&self) -> bool {
        self.player
            .action
            .as_ref()
            .is_some_and(|(action, _)| action.finished())
    }
    pub fn set_controller_input(&mut self, input: &str) -> Result<(), JsError> {
        if input.len() > 4096 {
            return Err(err("oversized C012 controller input"));
        }
        self.player
            .action_player_mut()
            .ok_or_else(|| err("no active action"))?
            .set_controller_input(serde_json::from_str(input).map_err(err)?)
            .map_err(err)
    }
    pub fn controller_status(&self, occurrence: usize) -> Result<String, JsError> {
        serde_json::to_string(
            &self
                .player
                .action
                .as_ref()
                .and_then(|(a, _)| a.controller_status(occurrence)),
        )
        .map_err(err)
    }
    pub fn end_action_commands(&mut self) {
        if let Some(a) = self.player.action_player_mut() {
            a.end_commands();
        }
    }
    pub fn action_warnings_since(&self, count: usize) -> Vec<String> {
        self.player
            .action
            .as_ref()
            .and_then(|(action, _)| action.diagnostics.get(count..))
            .unwrap_or_default()
            .to_vec()
    }
    pub fn preview_seconds(&self) -> f64 {
        action_seconds(&self.player)
    }
    /// Start sampling the action-local clock without rewinding resident or hand clocks.
    pub fn follow_action_hand(
        &mut self,
        sample: js_sys::Function,
        grip: &[f32],
        weapon_selector: &str,
    ) -> Result<(), JsError> {
        let selector = serde_json::from_str(weapon_selector).map_err(err)?;
        let grip: [f32; 16] = grip
            .try_into()
            .map_err(|_| err("expected 4x4 grip matrix"))?;
        sample_grip(&mut self.player, &sample, &grip, 0.).map_err(err)?;
        if let Some(target) = selector {
            refresh_action_weapon(&mut self.player, target).map_err(err)?;
        }
        self.action_hand = Some((sample, Some(grip), selector));
        Ok(())
    }
    pub fn actor_bone_names(&self) -> Vec<String> {
        self.player
            .actor_skeleton()
            .map(|s| s.bone_names.clone())
            .unwrap_or_default()
    }
    pub fn actor_rest_locals(&self) -> Vec<f32> {
        self.player
            .actor_skeleton()
            .into_iter()
            .flat_map(|s| s.rest_pose.iter())
            .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
            .collect()
    }
    pub fn follow_action_actor(
        &mut self,
        sample: js_sys::Function,
        weapon_selector: &str,
    ) -> Result<(), JsError> {
        let selector = serde_json::from_str(weapon_selector).map_err(err)?;
        let n = self
            .player
            .actor_skeleton()
            .ok_or_else(|| err("no actor attached"))?
            .bone_count();
        self.player
            .set_actor_locals(&actor_locals(&sample, 0., n)?)
            .map_err(err)?;
        if let Some(target) = selector {
            refresh_action_weapon(&mut self.player, target).map_err(err)?;
        }
        self.action_hand = Some((sample, None, selector));
        if selector.is_none() {
            self.player.refresh_equipped_action_weapons().map_err(err)?;
        }
        Ok(())
    }
    pub fn set_action_target(&mut self, binding: &str, entity: Option<String>) -> Result<(), JsError> {
        if binding.len() > 1 << 20 {
            return Err(err("target binding too large"));
        }
        self.action_for_endpoint(entity.as_deref())?
            .set_target_binding(serde_json::from_str(binding).map_err(err)?)
            .map_err(err)
    }
    pub fn set_action_elements(&mut self, selector: &str, elements: &str, entity: Option<String>) -> Result<(), JsError> {
        if elements.len() > 1 << 20 {
            return Err(err("ElementId input too large"));
        }
        let target = serde_json::from_str(selector).map_err(err)?;
        let elements: Vec<crate::scene::timeline::Element> =
            serde_json::from_str(elements).map_err(err)?;
        self.action_for_endpoint(entity.as_deref())?
            .set_caster_elements(
                target,
                elements
                    .into_iter()
                    .map(|e| crate::assets::VfxBinderTargetSnapshot {
                        id: e.id,
                        matrix: crate::assets::VfxBinderMatrix {
                            basis: e.basis,
                            position: e.position,
                        },
                    })
                    .collect(),
            )
            .map_err(err)
    }
    pub fn set_directional_goal(&mut self, frame: &str, entity: Option<String>) -> Result<(), JsError> {
        if frame.len() > 4096 {
            return Err(err("directional goal input too large"));
        }
        self.action_for_endpoint(entity.as_deref())?
            .set_directional_goal(serde_json::from_str(frame).map_err(err)?)
            .map_err(err)
    }
    pub fn clear_action_hand(&mut self) -> Result<(), JsError> {
        if self.action_hand.take().is_some() {
            let t = self.player.clock.host_tick as f64 / 60.;
            if let (Some(actor), Some(sample)) = (self.player.actor_skeleton(), &self.actor_motion)
            {
                let t = if self.actor_uses_parent_clock {
                    self.player.standalone_seconds().unwrap_or(t)
                } else {
                    t
                };
                self.player
                    .set_actor_locals(&actor_locals(sample, t, actor.bone_count())?)
                    .map_err(err)?;
            } else if let Some((sample, grip)) = &self.hand {
                sample_grip(&mut self.player, sample, grip, t).map_err(err)?;
            } else {
                self.player
                    .set_local_pose(&self.player.rest_local_pose())
                    .map_err(err)?;
            }
        }
        Ok(())
    }
    pub fn bone_names(&self) -> Vec<String> {
        self.player.bone_names().to_vec()
    }
    pub fn rest_local_pose(&self) -> Vec<f32> {
        self.player.rest_local_pose()
    }
    pub fn set_local_pose(&mut self, trs: &[f32]) -> Result<(), JsError> {
        self.player.set_local_pose(trs).map_err(err)?;
        self.hand = None;
        self.action_hand = None;
        Ok(())
    }
    /// The callback samples the actor skeleton in the worker's own WASM instance.
    pub fn follow_hand(&mut self, sample: js_sys::Function, grip: &[f32]) -> Result<(), JsError> {
        let grip: [f32; 16] = grip
            .try_into()
            .map_err(|_| err("expected 4x4 grip matrix"))?;
        sample_grip(&mut self.player, &sample, &grip, 0.).map_err(err)?;
        self.hand = Some((sample, grip));
        self.action_hand = None;
        self.player.reset();
        Ok(())
    }
    /// Resolve once when the browser reports this device has been lost.
    pub fn device_lost(&self) -> js_sys::Promise {
        let (tx, rx) = futures_channel::oneshot::channel::<String>();
        let sender = std::sync::Mutex::new(Some(tx));
        self.device.set_device_lost_callback(move |reason, message| {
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
        self.player
            .renderer
            .queue()
            .on_submitted_work_done(move || {
                let _ = tx.send(());
            });
        wasm_bindgen_futures::future_to_promise(async move {
            rx.await.map_err(err)?;
            Ok(JsValue::UNDEFINED)
        })
    }
    pub fn diagnostics(&self) -> Vec<String> {
        self.player.diagnostics()
    }
    pub fn gpu_diagnostics(&self) -> Result<String, JsError> {
        let info = &self.adapter_info;
        let lim = &self.adapter_limits;
        let uncaptured: Vec<String> = self
            .uncaptured_errors
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default();
        let report = serde_json::json!({
            "adapter": {
                "name": info.name,
                "vendor": info.vendor,
                "device": info.device,
                "deviceType": format!("{:?}", info.device_type),
                "driver": info.driver,
                "driverInfo": info.driver_info,
                "backend": format!("{:?}", info.backend),
            },
            "surfaceFormat": format!("{:?}", self.config.format),
            "canvasSize": [self.config.width, self.config.height],
            "msaaSamples": self.player.renderer.msaa_samples(),
            "bcCompression": self.has_bc_compression(),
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
            "diagnostics": self.diagnostics(),
            "offhandDiagnostics": self.offhand_diagnostics(),
            "panics": wasm_panics(),
        });
        serde_json::to_string(&report).map_err(err)
    }
    pub fn set_particle_tone(
        &mut self,
        t_x: f32,
        t_w: f32,
        center_red: f32,
    ) -> Result<(), JsError> {
        self.player
            .set_particle_tone(t_x, t_w, center_red)
            .map_err(err)
    }
    pub fn frame(
        &mut self,
        yaw: f32,
        pitch: f32,
        zoom: f32,
        delta: f64,
        enabled: bool,
    ) -> Result<(), JsError> {
        let [w, h] = [self.canvas.width().max(1), self.canvas.height().max(1)];
        if w != self.config.width || h != self.config.height {
            self.config.width = w;
            self.config.height = h;
            self.surface.configure(&self.device, &self.config);
        }
        let frame = match self.surface.get_current_texture() {
            w::CurrentSurfaceTexture::Success(v) | w::CurrentSurfaceTexture::Suboptimal(v) => v,
            other => return Err(err(format!("effect surface: {other:?}"))),
        };
        self.player
            .frame_with_host(
                &frame.texture.create_view(&w::TextureViewDescriptor {
                    format: Some(self.config.format.add_srgb_suffix()),
                    ..Default::default()
                }),
                [w, h],
                yaw,
                pitch,
                zoom,
                delta,
                enabled,
                |player, t| {
                    if !matches!(self.action_hand, Some((_, None, _)))
                        && let Some(sample) = &self.actor_motion
                    {
                        let n = player
                            .actor_skeleton()
                            .ok_or_else(|| anyhow::anyhow!("actor removed"))?
                            .bone_count();
                        let t = if self.actor_uses_parent_clock {
                            player.standalone_seconds().unwrap_or(t)
                        } else {
                            t
                        };
                        player.set_actor_locals(
                            &actor_locals(sample, t, n).map_err(|e| anyhow::anyhow!("{e:?}"))?,
                        )?;
                    }
                    if let Some((sample, grip, target)) = &self.action_hand {
                        let age = action_seconds(player);
                        if let Some(grip) = grip {
                            sample_grip(player, sample, grip, age)?;
                        } else {
                            let n = player
                                .actor_skeleton()
                                .ok_or_else(|| anyhow::anyhow!("actor removed"))?
                                .bone_count();
                            player.set_actor_locals(
                                &actor_locals(sample, age, n)
                                    .map_err(|e| anyhow::anyhow!("{e:?}"))?,
                            )?;
                        }
                        if let Some(target) = target {
                            refresh_action_weapon(player, *target)?;
                        } else if grip.is_none() {
                            player.refresh_equipped_action_weapons()?;
                        }
                    } else if let Some((sample, grip)) = &self.hand {
                        sample_grip(player, sample, grip, t)?;
                    }
                    Ok(())
                },
            )
            .map_err(err)?;
        frame.present();
        Ok(())
    }
}
fn refresh_action_weapon(
    player: &mut EffectPlayer,
    target: crate::scene::timeline::BindTarget,
) -> anyhow::Result<()> {
    player.refresh_action_weapon(target)
}
fn action_seconds(player: &EffectPlayer) -> f64 {
    player
        .action
        .as_ref()
        .map_or(0., |(_, origin)| (player.clock.tick - *origin) as f64 / 60.)
}

fn sample_grip(
    player: &mut EffectPlayer,
    sample: &js_sys::Function,
    grip: &[f32; 16],
    t: f64,
) -> anyhow::Result<()> {
    let value = sample
        .call1(&JsValue::UNDEFINED, &t.into())
        .map_err(|e| anyhow::anyhow!("hand sampling failed: {e:?}"))?;
    let value = value
        .dyn_into::<js_sys::Float32Array>()
        .map_err(|_| anyhow::anyhow!("expected Float32Array hand frame"))?;
    let n = value.length() as usize;
    anyhow::ensure!(
        n == 16 || n == 16 + player.bone_names().len() * 10,
        "invalid hand frame length"
    );
    let packet = value.to_vec();
    let hand = (&packet[..16]).try_into().unwrap();
    if n == 16 {
        player.set_weapon_grip(hand, grip)
    } else {
        player.set_posed_weapon_grip(hand, grip, &packet[16..])
    }
}

// ---------------------------------------------------------------------------
// Standalone PAP pose sampling and cross-race retargeting
// ---------------------------------------------------------------------------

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
        crate::animation::PapPose::with_additive(sklb, base, record, overlay, overlay_record, weight)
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

