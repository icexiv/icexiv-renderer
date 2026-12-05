//! CPU scene runtime, declarative Native/Web scene protocol, and animation/effect scheduling.
#[allow(unused_imports)]
pub(crate) use crate::assets::resource;
use crate::assets::{
    WeaponModelData, WeaponModelLoadRequest, WeaponVfxAttachments,
    load_weapon_model_from_resource_request, load_weapon_vfx_attachments_from_resource,
};
use crate::render::{ModelRenderOptions, PreparedModelOptions, WeaponVfxParticles};
use anyhow::{Result, bail};
pub mod actor;
use crate::render::ModelRenderer;
pub mod clock;
mod composite;
pub mod cutscene;
mod damage_circle;
mod diagnostics;
pub mod eid;
pub mod entities;
pub mod error;
mod frame;
pub mod item_vfx;
pub mod offhand;
mod particles;
mod pose;
pub mod prop;
pub mod protocol;
pub mod protocol_ts;
pub mod runtime;
pub mod standalone;
mod territory;
pub mod timeline;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(all(target_arch = "wasm32", feature = "assembly-audit"))]
mod assembly_audit;

pub use clock::SceneClock;
pub use error::SceneError;
pub use protocol::{
    ActorAppearanceSpec, AttachmentKind, BackgroundMode, CameraState, CompiledInstance,
    CompiledLink, CompiledSceneGraph, EntityAssetSpec, EntityMotionClip, EntityMotionSpec,
    EntityVariantSpec, EquipmentPieceSpec, FurnitureKindSpec, Matrix4, MeshAnimationSpec,
    MotionClockMode, ObjectAssetSpec, RecordSelector, SceneAttachmentDoc, SceneBackground,
    SceneDocument, SceneEntityDoc, SceneEnvironment, SceneLighting, SceneSelection,
    StandaloneAnimationSpec, compile_scene_document,
};
pub use runtime::{
    AnimationBinding, AnimationState, Entity, EntitySpec, InstanceId, Scene, SceneId,
};

pub struct EffectAssets {
    model: WeaponModelData,
    options: PreparedModelOptions,
    mounts: WeaponVfxAttachments,
    standalone_rig: Option<crate::assets::ModelSkeleton>,
    weapon_bounds: Option<damage_circle::DamageCircleRig>,
    standalone_points: Vec<crate::assets::avfx::VfxBindPoint>,
}

impl EffectAssets {
    /// Load in original owner coordinates (ElementId and skeleton transforms use that space).
    pub fn load<R: crate::assets::resource::Resource>(source: &mut R, main: u64) -> Result<Self> {
        let (model, options) = Self::owner(source, main)?;
        let Some(mut mounts) = load_weapon_vfx_attachments_from_resource(source, &model)? else {
            bail!("no mounted VFX on this weapon variant")
        };
        item_vfx::refine_attachments(&mut mounts);
        let weapon_bounds = pose::owner_skeleton(&mounts)
            .map(|s| damage_circle::DamageCircleRig::load(source, &model.loaded_paths, s))
            .transpose()?;
        Ok(Self {
            model,
            options,
            mounts,
            standalone_rig: None,
            weapon_bounds,
            standalone_points: Vec::new(),
        })
    }
    /// Load the host for a hand action without requiring any IMC-resident AVFX.
    pub fn load_owner<R: crate::assets::resource::Resource>(
        source: &mut R,
        main: u64,
    ) -> Result<Self> {
        Self::rigged(source, main, false)
    }
    fn rigged<R: crate::assets::resource::Resource>(
        source: &mut R,
        main: u64,
        include_mounts: bool,
    ) -> Result<Self> {
        let (model, options) = Self::owner(source, main)?;
        let mut mounts = if include_mounts {
            load_weapon_vfx_attachments_from_resource(source, &model)?.unwrap_or_default()
        } else {
            Default::default()
        };
        mounts.model_skin_targets = crate::assets::loaded_weapon_aura_targets(&model)?;
        item_vfx::refine_attachments(&mut mounts);
        let standalone_rig = if mounts.attachments.is_empty() {
            let path = crate::assets::weapon_skeleton_path(model.model_main.model_id);
            let bytes = source
                .read(&path)
                .map_err(|e| anyhow::anyhow!("{path}: {e}"))?;
            Some(crate::assets::load_skeleton_from_sklb_bytes(&bytes)?)
        } else {
            anyhow::ensure!(
                pose::owner_skeleton(&mounts).is_some(),
                "no unique held-weapon skeleton"
            );
            None
        };
        let standalone_points = if standalone_rig.is_some() {
            let path = model
                .loaded_paths
                .iter()
                .find(|p| p.ends_with(".mdl"))
                .ok_or_else(|| anyhow::anyhow!("missing weapon MDL"))?;
            pose::mdl_points(&source.read(path)?)?
        } else {
            Vec::new()
        };
        let weapon_bounds = standalone_rig
            .as_ref()
            .or_else(|| pose::owner_skeleton(&mounts))
            .map(|s| damage_circle::DamageCircleRig::load(source, &model.loaded_paths, s))
            .transpose()?;
        Ok(Self {
            model,
            options,
            mounts,
            standalone_rig,
            weapon_bounds,
            standalone_points,
        })
    }
    pub fn owner_path(&self) -> Option<&str> {
        self.model
            .loaded_paths
            .iter()
            .find(|p| p.ends_with(".mdl"))
            .map(String::as_str)
    }
    fn owner<R: crate::assets::resource::Resource>(
        source: &mut R,
        main: u64,
    ) -> Result<(WeaponModelData, PreparedModelOptions)> {
        let model = load_weapon_model_from_resource_request(
            source,
            &WeaponModelLoadRequest {
                item_id: 0,
                item_name: String::new(),
                model_main: main,
                model_sub: 0,
                stain_ids: [0; 2],
            },
        )?;
        let mut options = PreparedModelOptions::default().with_component_preview_layout(false);
        if model.meshes.iter().any(|m| {
            m.submesh
                .as_ref()
                .is_some_and(|s| s.attribute_index_mask != 0)
        }) {
            // The loaded MDL may be a fallback body. Use its actual b#### directory.
            let body = model
                .loaded_paths
                .iter()
                .filter(|p| p.ends_with(".mdl"))
                .find_map(|p| {
                    p.split_once("/obj/body/b")?
                        .1
                        .split('/')
                        .next()?
                        .parse::<u16>()
                        .ok()
                });
            if let Some(body) = body {
                let path = crate::assets::weapon_vfx_imc_path(model.model_main.model_id, body);
                match source.read(&path) {
                    Ok(bytes) => {
                        let imc = crate::assets::ImcFile::parse(&bytes)?;
                        if let Some(entry) =
                            imc.subset_for_variant(model.model_main.variant_id).first()
                        {
                            options = options
                                .with_enabled_attribute_mask(u32::from(entry.attribute_mask()));
                        }
                    }
                    Err(crate::assets::resource::Error::FileNotFound { .. }) => (),
                    Err(e) => return Err(e.into()),
                }
            }
        }
        Ok((model, options))
    }
    pub fn mounts(&self) -> &WeaponVfxAttachments {
        &self.mounts
    }
    pub fn diagnostics(&self) -> Vec<String> {
        self.mounts
            .diagnostic_groups()
            .into_iter()
            .map(|g| scene_note(&g.message))
            .collect()
    }

    pub fn diagnostic_events(&self) -> Vec<crate::diagnostics::DiagnosticEvent> {
        self.diagnostics()
            .into_iter()
            .map(|msg| crate::diagnostics::DiagnosticEvent::from_avfx_warning(msg, None))
            .collect()
    }
}

// The asset parser describes its upstream draw backend, not this scene fork.
fn scene_note(note: &str) -> String {
    note.replace("bATM=1 tone-map application is parsed but the VFX forward target has no per-particle tone-map stage",
        "bATM=1 requests scene exposure for forward particles and projected decals; setParticleTone supplies the exposure inputs")
}

#[doc(hidden)]
pub struct EffectPlayer {
    instances: entities::Instances,
    random: particles::ParticleEnvironment,
    offhand: Option<offhand::Offhand>,
    actor: Option<actor::Actor>,
    props: Vec<prop::Prop>,
    standalone: Vec<crate::render::ModelInstance>,
    standalone_collision: Option<crate::assets::furniture::collision::CollisionMesh>,
    scene_ground: std::sync::Arc<timeline::ground::SceneGround>,
    standalone_motion: Option<standalone::StandaloneMotion>,
    standalone_anchors: std::collections::HashMap<String, Option<[f32; 16]>>,
    actor_anchor: Option<(String, glam::Mat4)>,
    action: Option<(timeline::ActionPlayer, u64)>,
    renderer: ModelRenderer,
    pose: Option<pose::OwnerPose>,
    standalone_points: Vec<crate::assets::avfx::VfxBindPoint>,
    standalone_elements: Vec<crate::assets::VfxBinderTargetSnapshot>,
    owner_damage_circle: Option<damage_circle::DamageCircleRig>,
    standalone_damage_circle: Option<damage_circle::PosedDamageCircle>,
    mounts: WeaponVfxAttachments,
    standalone_mounts: WeaponVfxAttachments,
    particles: Option<WeaponVfxParticles>,
    composite: composite::Composite,
    resident_visible: bool,
    owner_visible: bool,
    pan: [f32; 2],
    camera_roll: f32,
    background_color: Option<[f32; 4]>,
    light_yaw: f32,
    key_light_intensity: f32,
    ambient_intensity: f32,
    depth: Option<([u32; 2], wgpu::TextureView)>,
    clock: SceneClock,
    resident_origin: u64,
    particle_tone: [f32; 3],
}

pub(crate) fn empty_model_data() -> WeaponModelData {
    WeaponModelData {
        item_id: 0,
        item_name: String::new(),
        model_main: crate::assets::PackedModelId::from_raw(0),
        model_sub: None,
        stain_ids: [0; 2],
        load_diagnostics: Vec::new(),
        loaded_paths: Vec::new(),
        bounds: crate::assets::ModelBounds {
            min: [0.; 3],
            max: [0.; 3],
            center: [0.; 3],
            radius: 1.,
        },
        materials: Vec::new(),
        textures: Vec::new(),
        meshes: Vec::new(),
    }
}

impl EffectPlayer {
    /// Open an empty unified PBR + VFX scene with no mandatory weapon owner.
    pub fn new_empty(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Self {
        Self::new_empty_with_msaa(device, queue, format, 1)
    }

    /// Empty scene 的 MSAA 变体（1x 或 4x）。
    pub fn new_empty_with_msaa(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        msaa_samples: u32,
    ) -> Self {
        let empty = empty_model_data();
        let renderer = ModelRenderer::new_with_skeleton_and_prepared_options_and_msaa(
            device,
            queue,
            format,
            &empty,
            PreparedModelOptions::default().with_component_preview_layout(false),
            None,
            msaa_samples,
        );
        let mut player = Self::from_renderer(renderer, Default::default());
        player.owner_visible = false;
        player
    }
    pub fn set_pan(&mut self, pan: [f32; 2]) -> Result<()> {
        if !pan.into_iter().all(f32::is_finite) {
            bail!("invalid camera pan");
        }
        self.pan = pan;
        Ok(())
    }
    pub fn set_camera_roll(&mut self, roll: f32) -> Result<()> {
        if !roll.is_finite() {
            bail!("invalid camera roll");
        }
        self.camera_roll = roll;
        Ok(())
    }
    /// Set a custom background color in sRGB `[0.0..=1.0]` plus alpha `[0.0..=1.0]`,
    /// or `None` to restore the default studio HDR clear color.
    pub fn set_background_color(&mut self, srgb_rgba: Option<[f32; 4]>) -> Result<()> {
        fn srgb_to_linear(c: f32) -> f32 {
            let c = c.clamp(0.0, 1.0);
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        match srgb_rgba {
            None => self.background_color = None,
            Some(rgba) => {
                if !rgba.into_iter().all(f32::is_finite) {
                    bail!("invalid background color");
                }
                self.background_color = Some([
                    srgb_to_linear(rgba[0]),
                    srgb_to_linear(rgba[1]),
                    srgb_to_linear(rgba[2]),
                    rgba[3].clamp(0.0, 1.0),
                ]);
            }
        }
        Ok(())
    }
    pub fn set_lighting(
        &mut self,
        yaw: f32,
        key_intensity: f32,
        ambient_intensity: f32,
    ) -> Result<()> {
        if !yaw.is_finite() || !key_intensity.is_finite() || !ambient_intensity.is_finite() {
            bail!("invalid lighting parameters");
        }
        self.light_yaw = yaw;
        self.key_light_intensity = key_intensity.clamp(0.0, 4.0);
        self.ambient_intensity = ambient_intensity.clamp(0.0, 4.0);
        Ok(())
    }
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        assets: EffectAssets,
    ) -> Self {
        Self::new_with_msaa(device, queue, format, assets, 1)
    }

    /// 武器与特效场景的 MSAA 变体（1x 或 4x）。
    pub fn new_with_msaa(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        assets: EffectAssets,
        msaa_samples: u32,
    ) -> Self {
        let renderer = ModelRenderer::new_with_skeleton_and_prepared_options_and_msaa(
            device,
            queue,
            format,
            &assets.model,
            assets.options,
            pose::owner_skeleton(&assets.mounts).or(assets.standalone_rig.as_ref()),
            msaa_samples,
        );
        let mut player = Self::from_renderer(renderer, assets.mounts);
        player.owner_damage_circle = assets.weapon_bounds;
        if let Some(rig) = assets.standalone_rig {
            player.pose = Some(pose::OwnerPose::from_bind(rig));
            player.standalone_points = assets.standalone_points;
        }
        player
    }
    /// Keep the prepared owner rig but stop drawing the weapon itself.
    pub fn set_owner_visible(&mut self, visible: bool) {
        self.owner_visible = visible;
    }
    fn from_renderer(renderer: ModelRenderer, mounts: WeaponVfxAttachments) -> Self {
        Self {
            random: Default::default(),
            actor: None,
            offhand: None,
            props: Vec::new(),
            standalone: Vec::new(),
            standalone_collision: None,
            scene_ground: Default::default(),
            standalone_motion: None,
            instances: Default::default(),
            standalone_anchors: Default::default(),
            actor_anchor: None,
            action: None,
            renderer,
            pose: pose::OwnerPose::new(&mounts),
            standalone_points: vec![],
            standalone_elements: vec![],
            owner_damage_circle: None,
            standalone_damage_circle: None,
            mounts: Self::forward_depth_mounts(mounts),
            standalone_mounts: Default::default(),
            particles: None,
            composite: Default::default(),
            resident_visible: true,
            owner_visible: true,
            pan: [0.; 2],
            camera_roll: 0.,
            background_color: None,
            light_yaw: 0.,
            key_light_intensity: 1.,
            ambient_intensity: 1.,
            depth: None,
            clock: Default::default(),
            resident_origin: 0,
            particle_tone: [0., 1., 1.],
        }
    }
    // The pinned scene shader adds DpOf to clip Z. Its projection is forward-Z
    // (LessEqual), so a positive authored pull toward the camera needs a minus.
    // Convert only the consumed playback copy, once per attachment, never on reset.
    fn forward_depth_mounts(mut mounts: WeaponVfxAttachments) -> WeaponVfxAttachments {
        for mount in &mut mounts.attachments {
            particles::prepare_forward_depth(&mut mount.data.file);
        }
        mounts
    }
    /// Resident mounts owned by the standalone model(s) currently displayed.
    pub fn set_standalone_mounts(&mut self, mounts: WeaponVfxAttachments) {
        self.standalone_mounts = Self::forward_depth_mounts(mounts);
        self.particles = None;
        self.resident_origin = self.clock.tick;
    }
    pub fn standalone_mounts(&self) -> &WeaponVfxAttachments {
        &self.standalone_mounts
    }
    fn aura_targets(&self) -> crate::assets::WeaponVfxModelTargets {
        let mut targets = self.mounts.model_skin_targets.clone();
        if !self.standalone_mounts.model_skin_targets.body.is_empty() {
            targets
                .body
                .clone_from(&self.standalone_mounts.model_skin_targets.body);
        }
        if targets.weapon.is_none() {
            targets
                .weapon
                .clone_from(&self.standalone_mounts.model_skin_targets.weapon);
        }
        if targets.off_hand.is_none() {
            targets
                .off_hand
                .clone_from(&self.standalone_mounts.model_skin_targets.off_hand);
        }
        if let Some(offhand) = &self.offhand {
            targets.off_hand = Some(offhand.owner_path().to_owned());
        }
        if let Some(actor) = &self.actor {
            targets
                .body
                .clone_from(&actor.vfx_mounts.model_skin_targets.body);
        }
        targets
    }
    /// All resident mount groups in one playback table. Weapon and standalone
    /// attachments use the same AVFX core; each keeps its own owner skeleton.
    fn all_mounts(&self) -> WeaponVfxAttachments {
        let mut all = self.mounts.clone();
        all.model_skin_targets = self.aura_targets();
        all.attachments
            .extend(self.standalone_mounts.attachments.iter().cloned());
        all.diagnostics
            .extend(self.standalone_mounts.diagnostics.iter().cloned());
        if let Some(actor) = &self.actor {
            all.attachments
                .extend(actor.vfx_mounts.attachments.iter().cloned());
            all.diagnostics
                .extend(actor.vfx_mounts.diagnostics.iter().cloned());
        }
        for prop in self.props.iter().filter(|prop| prop.visible) {
            all.attachments
                .extend(prop.mounts.attachments.iter().cloned());
            all.diagnostics
                .extend(prop.mounts.diagnostics.iter().cloned());
        }
        // Diagnostics for hidden props still describe resources that were
        // loaded but intentionally omitted from the active attachment table.
        for prop in self.props.iter().filter(|prop| !prop.visible) {
            all.diagnostics
                .extend(prop.mounts.diagnostics.iter().cloned());
        }
        all
    }
    pub fn reset(&mut self) {
        self.random.reset();
        self.rewind_actor_partials();
        if let Some(offhand) = &mut self.offhand {
            offhand.reset();
        }
        if let Some((action, start)) = &mut self.action {
            action.reset();
            *start = 0;
        }
        self.particles = None;
        self.resident_origin = 0;
        if let Some(motion) = &mut self.standalone_motion {
            motion.rebase_clock(self.clock.host_tick);
        }
        self.clock.reset();
    }
    /// Install a scene RNG snapshot and replay from its initial state.
    pub fn replay_with_random_seed(&mut self, words: [u32; 4]) {
        self.random = particles::ParticleEnvironment::seeded(words);
        if let Some((a, _)) = &mut self.action {
            a.environment = self.random.borrowed();
        }
        self.reset();
    }
    pub fn random_state(&self) -> [u32; 4] {
        self.random.streams.rng.snapshot().words()
    }
    /// Solo an action without rewinding resident births or the weapon's pose.
    pub fn set_resident_visible(&mut self, visible: bool) {
        self.resident_visible = visible;
    }
    /// Restart only the resident documents. Host motion and running C012
    /// occurrences keep both their local time and constructor history.
    pub fn replay_residents(&mut self) {
        self.particles = None;
        self.resident_origin = self.clock.tick;
        if let Some(o) = &mut self.offhand {
            o.restart_at(self.clock.tick);
        }
    }
    /// Actual playback fallbacks are distinct from build-time resource diagnostics.
    pub fn diagnostics(&self) -> Vec<String> {
        let mut result = Vec::new();
        for mounts in std::iter::once(&self.mounts)
            .chain(std::iter::once(&self.standalone_mounts))
            .chain(self.actor.as_ref().map(|actor| &actor.vfx_mounts))
            .chain(self.props.iter().map(|prop| &prop.mounts))
        {
            result.extend(
                mounts
                    .diagnostic_groups()
                    .into_iter()
                    .map(|g| scene_note(&g.message)),
            );
        }
        if let Some(offhand) = &self.offhand {
            result.extend(offhand.diagnostics());
        }
        if let Some(p) = &self.particles {
            result.extend(
                p.binding_diagnostics()
                    .into_iter()
                    .map(|(path, reason)| format!("{path}: {reason}")),
            );
            result.extend(p.aura_diagnostics().iter().cloned());
        }
        if let Some((action, _)) = &self.action {
            result.extend(action.diagnostics.iter().cloned());
        }
        result.extend(self.instances.diagnostics());
        result
    }
    /// Set the scene's Apricot exposure inputs for subsequent frames. The
    /// sampler value is red at (0.5, 0.5), resolved by the host for this scene.
    pub fn set_particle_tone(&mut self, t_x: f32, t_w: f32, center_red: f32) -> Result<()> {
        let radicand = t_x.mul_add(center_red - 1., 1.);
        if !t_x.is_finite()
            || !t_w.is_finite()
            || !center_red.is_finite()
            || !radicand.is_finite()
            || radicand <= 0.
        {
            bail!("particle tone requires finite inputs and a positive finite rsqrt argument");
        }
        self.particle_tone = [t_x, t_w, center_red];
        Ok(())
    }

    fn camera_view(
        &mut self,
        size: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        options: ModelRenderOptions,
    ) -> crate::assets::VfxCameraViewSnapshot {
        let (ctx, weapon) = self.renderer.scene_parts();
        let mut models = scene_models(
            weapon,
            self.actor.as_ref(),
            self.offhand.as_ref(),
            &self.props,
            &self.standalone,
            self.owner_visible,
        );
        models.extend(self.instances.meshes());
        ctx.scene_camera_snapshot(&models, size, yaw, pitch, zoom, self.pan, options)
    }

    pub fn frame(
        &mut self,
        target: &wgpu::TextureView,
        size: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        delta: f64,
        enabled: bool,
    ) -> Result<()> {
        self.frame_with_host(
            target,
            size,
            yaw,
            pitch,
            zoom,
            delta,
            enabled,
            |_, _| Ok(()),
        )
    }

    /// Write the host pose before birth and before each fixed simulation step.
    /// The callback's clock is in seconds and may repeat on a zero-delta redraw.
    pub fn frame_with_host(
        &mut self,
        target: &wgpu::TextureView,
        size: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        delta: f64,
        enabled: bool,
        host: impl FnMut(&mut Self, f64) -> Result<()>,
    ) -> Result<()> {
        self.frame_with_input(
            target,
            frame::FrameInput {
                viewport: size,
                yaw,
                pitch,
                zoom,
                delta,
                enabled,
            },
            host,
        )
    }

    pub(crate) fn frame_with_input(
        &mut self,
        target: &wgpu::TextureView,
        input: frame::FrameInput,
        host: impl FnMut(&mut Self, f64) -> Result<()>,
    ) -> Result<()> {
        input.validate()?;
        self.update_with_host(input, host)?;
        self.render(target, input);
        Ok(())
    }

    fn render_options(&self, input: frame::FrameInput) -> ModelRenderOptions {
        let mut options = ModelRenderOptions {
            uv_scroll_time: self.clock.material_seconds as f32,
            camera_roll: self.camera_roll,
            background_color: self.background_color,
            light_yaw: self.light_yaw,
            key_light_intensity: self.key_light_intensity,
            ambient_intensity: self.ambient_intensity,
            vfx_enabled: input.enabled,
            particle_tone: self.particle_tone,
            ..Default::default()
        };
        if input.enabled {
            options.vfx_time = self.clock.tick as f32 / 60.;
        }
        options
    }

    fn update_with_host(
        &mut self,
        input: frame::FrameInput,
        mut host: impl FnMut(&mut Self, f64) -> Result<()>,
    ) -> Result<()> {
        // MTRL scroll is measured in seconds and runs even with AVFX hidden.
        self.clock.advance_material(input.clamped_delta());
        let opts = self.render_options(input);
        self.sample_standalone_motion(false)?;
        self.place_attached_actor()?;
        self.entities_with_host(&mut host)?;
        let advance = |player: &mut Self| -> Result<()> {
            let cam = player.camera_view(input.viewport, input.yaw, input.pitch, input.zoom, opts);
            player.instances.advance(
                player.renderer.context(),
                cam,
                (player.clock.tick - player.resident_origin) as f32 / 60.,
                player.clock.host_tick,
                &player.random,
            )?;
            player.prepare_playback(cam)?;
            if let Some(o) = &mut player.offhand {
                o.advance(
                    player.renderer.context(),
                    cam,
                    player.clock.tick,
                    &player.random,
                    player.actor.as_ref(),
                )?;
            }
            player.advance_documents()
        };
        if input.enabled {
            advance(self)?;
        }
        self.clock.push_delta(input.clamped_delta());
        while self.clock.has_step() {
            self.clock.next_step(input.enabled);
            self.sample_standalone_motion(false)?;
            self.place_attached_actor()?;
            self.entities_with_host(&mut host)?;
            if input.enabled {
                advance(self)?;
            }
        }
        self.sample_actor_partials()?;
        if input.enabled {
            self.upload_documents((self.clock.tick - self.resident_origin) as f32 / 60.);
            self.instances.upload(
                self.renderer.context(),
                (self.clock.tick - self.resident_origin) as f32 / 60.,
            );
            if let Some(o) = &mut self.offhand {
                o.upload(
                    self.renderer.context(),
                    self.clock.tick,
                    self.actor.as_ref(),
                );
            }
        }
        Ok(())
    }

    fn render(&mut self, target: &wgpu::TextureView, input: frame::FrameInput) {
        let size = input.viewport;
        let enabled = input.enabled;
        let opts = self.render_options(input);
        if self.depth.as_ref().map(|v| v.0) != Some(size) {
            let tex = self
                .renderer
                .device()
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("weapon and effect shared depth"),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: self.renderer.msaa_samples(),
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Depth24Plus,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                });
            self.depth = Some((size, tex.create_view(&Default::default())));
        }
        let p = self
            .particles
            .as_ref()
            .filter(|_| enabled && self.resident_visible);
        let offhand_particles = self
            .offhand
            .as_ref()
            .filter(|o| o.visible)
            .and_then(|o| o.playback.as_ref())
            .filter(|_| enabled && self.resident_visible);
        let mut dissolves = Vec::new();
        if let Some(particles) = p {
            dissolves.extend(particles.active_dissolves());
        }
        let mut auras = p
            .map(|v| v.unambiguous_active_aura_resources())
            .unwrap_or_default();
        if let Some(o) = offhand_particles {
            auras.extend(o.unambiguous_active_aura_resources());
            dissolves.extend(o.active_dissolves());
        }
        if enabled && self.resident_visible {
            for p in self.instances.playbacks() {
                auras.extend(p.unambiguous_active_aura_resources());
                dissolves.extend(p.active_dissolves());
            }
        }
        if enabled {
            dissolves.extend(self.composite.active_dissolves());
            dissolves.extend(self.instances.action_dissolves());
            auras.extend(self.composite.active_auras());
            auras.extend(self.instances.action_auras());
        }
        let (ctx, weapon) = self.renderer.scene_parts();
        let mut instances = scene_models(
            weapon,
            self.actor.as_ref(),
            self.offhand.as_ref(),
            &self.props,
            &self.standalone,
            self.owner_visible,
        );
        let mut batches = Vec::with_capacity(3);
        instances.extend(self.instances.meshes());
        if enabled && self.resident_visible {
            batches.extend(self.instances.batches());
        }
        batches.extend(p.map(|v| v.particles()));
        batches.extend(offhand_particles.map(|v| v.particles()));
        batches.extend(self.composite.batch.as_ref().filter(|_| enabled));
        if enabled {
            batches.extend(self.instances.action_batches());
        }
        ctx.render_scene_with_vfx_batches(
            &instances,
            target,
            &self.depth.as_ref().unwrap().1,
            size,
            input.yaw,
            input.pitch,
            input.zoom,
            self.pan,
            opts,
            &batches,
            &auras,
            &dissolves,
        );
    }
}

fn scene_models<'a>(
    weapon: &'a crate::render::ModelInstance,
    actor: Option<&'a actor::Actor>,
    offhand: Option<&'a offhand::Offhand>,
    props: &'a [prop::Prop],
    standalone: &'a [crate::render::ModelInstance],
    owner_visible: bool,
) -> Vec<&'a crate::render::ModelInstance> {
    weapon_instances(weapon, owner_visible)
        .chain(actor.map(|a| &a.mesh))
        .chain(offhand.map(|o| &o.mesh))
        .chain(props.iter().filter(|p| p.visible).map(|p| &p.mesh))
        .chain(standalone.iter())
        .collect()
}

fn weapon_instances(
    weapon: &crate::render::ModelInstance,
    owner_visible: bool,
) -> impl Iterator<Item = &crate::render::ModelInstance> {
    std::iter::once(weapon).filter(move |_| owner_visible)
}
