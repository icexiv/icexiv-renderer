#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QualityTier {
    /// Start with the requested settings and resolve against the device and budget.
    #[default]
    Auto,
    /// Preserve requested features and MSAA when affordable.
    High,
    /// Single sampling and half the usual AO width and height.
    Medium,
    /// Single sampling without optional diffusion, bloom, AO, shadows, planar reflections, OIT or DOF.
    Low,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FurBlurMode {
    Off,
    Directional,
    #[default]
    TwoPass,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StarBlurMode {
    /// Original preview in LegacySrgb, chromatic rays in GameSqrtUnorm.
    #[default]
    Auto,
    /// Keep Gaussian bloom only.
    Off,
    Preview,
    Chromatic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OutputColorMode {
    #[default]
    LegacySrgb,
    GameSqrtUnorm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ColorVisionFilter {
    Protanopia,
    #[default]
    Deuteranopia,
    Tritanopia,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProbeMode {
    #[default]
    Scene,
    Studio,
    World,
}

/// Per-instance preview policy. These controls do not claim a client event mapping.
/// Strength and linear RGB are normalized and packed to eight bits per channel.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CombatStatusOverride {
    HitFlash { strength: f32, color: [f32; 3] },
    Frozen { strength: f32 },
    Petrified { strength: f32 },
    Stealth { strength: f32 },
    Metallize { strength: f32 },
}

/// Host-side instance state. It is deliberately separate from the immutable
/// material cache and the v0.4 GPU uniform layout.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InstanceOptics {
    #[serde(skip_serializing_if="Option::is_none")]
    pub combat_status: Option<CombatStatusOverride>,
    /// Raw Customize byte 0, not the combined race/gender model code.
    pub race_id: Option<u8>,
    pub rain_wetness: f32,
    pub water_wetness: f32,
    pub waterline_height: f32,
    pub waterline_enabled: bool,
    /// Override the frame wetness even when the instance is completely dry.
    pub override_wetness: bool,
    /// Client instance scale product k and the independent model-space Y scale.
    pub wetness_scale: f32,
    pub model_scale: f32,
    /// Instance[2] xy = character diffuse/specular, zw = skin diffuse/specular.
    /// None retains the old studio fill. The client construction seed is [0.1; 4].
    pub camera_light: Option<[f32; 4]>,
    /// Camera-relative light displacement in world axes.
    pub camera_light_offset: [f32; 3],
    pub iris_sphere_gain: Option<f32>,
    pub iris_sphere_inverse_rotation: bool,
    pub visor_enabled: bool,
    /// Head slot, selector 0. RGB is multiplied by the GMP scalar before
    /// squaring and applying A. A does not affect geometry opacity.
    pub dynamic_emissive_multiplier: [f32; 4],
    /// Linear RGB and intensity. None follows the scene.
    pub camera_fill: Option<[f32; 4]>,
    /// Instance[0].w written to G2.a. A value of one excludes this surface from pass two.
    pub fur_composite_alpha: f32,
    pub probe_mode: ProbeMode,
}

impl Default for InstanceOptics {
    fn default() -> Self {
        Self {
            combat_status: None,
            race_id: None,
            rain_wetness: 0.,
            water_wetness: 0.,
            waterline_height: 0.,
            waterline_enabled: false,
            override_wetness: false,
            wetness_scale: 1.,
            model_scale: 1.,
            camera_light: None,
            camera_light_offset: [0., 0.2, 0.],
            iris_sphere_gain: None,
            iris_sphere_inverse_rotation: false,
            visor_enabled: false,
            dynamic_emissive_multiplier: [1.; 4],
            camera_fill: None,
            fur_composite_alpha: 1.,
            probe_mode: ProbeMode::Scene,
        }
    }
}

pub(crate) const DEFAULT_BLOOM_STRENGTH: f32 = 0.68;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelDebugMode {
    #[default]
    Final,
    BaseColor,
    Normal,
    Mask,
    MaterialProperties,
    Specular,
    Emissive,
    Alpha,
    Uv0,
    Uv1,
    Uv2,
    Uv3,
    VertexColor,
    MeshRole,
    ColorTableIndex,
    MultiMap,
    TileProperties,
    SheenProperties,
    SphereProperties,
    TileMatrix,
    TileNormalArray,
    TileOrbArray,
    DetailDiffuseArray,
    DetailNormalArray,
    VertexColor1,
    SecondaryNormal,
    Flow0,
    Flow1,
    /// Paints each material with a diagnostic color derived from
    /// `PreparedMaterialUnsupportedInputs`, so known-incomplete shader
    /// families stop passing silently as fully supported renders.
    UnsupportedInputs,
    /// Encodes the per-fragment world-space direction to the camera as
    /// `view * 0.5 + 0.5`, useful for auditing perspective Fresnel/normals.
    ViewDirection,
    /// Isolate lit specular contributions, including the environment and camera light.
    LitSpecular,
}

impl ModelDebugMode {
    pub(crate) fn shader_value(self) -> f32 {
        match self {
            ModelDebugMode::Final => 0.0,
            ModelDebugMode::BaseColor => 1.0,
            ModelDebugMode::Normal => 2.0,
            ModelDebugMode::Mask => 3.0,
            ModelDebugMode::MaterialProperties => 4.0,
            ModelDebugMode::Specular => 5.0,
            ModelDebugMode::Emissive => 6.0,
            ModelDebugMode::Alpha => 7.0,
            ModelDebugMode::Uv0 => 8.0,
            ModelDebugMode::Uv1 => 9.0,
            ModelDebugMode::Uv2 => 10.0,
            ModelDebugMode::Uv3 => 11.0,
            ModelDebugMode::VertexColor => 12.0,
            ModelDebugMode::MeshRole => 13.0,
            ModelDebugMode::ColorTableIndex => 14.0,
            ModelDebugMode::MultiMap => 15.0,
            ModelDebugMode::TileProperties => 16.0,
            ModelDebugMode::SheenProperties => 17.0,
            ModelDebugMode::SphereProperties => 18.0,
            ModelDebugMode::TileMatrix => 19.0,
            ModelDebugMode::TileNormalArray => 20.0,
            ModelDebugMode::TileOrbArray => 21.0,
            ModelDebugMode::DetailDiffuseArray => 22.0,
            ModelDebugMode::DetailNormalArray => 23.0,
            ModelDebugMode::VertexColor1 => 24.0,
            ModelDebugMode::SecondaryNormal => 25.0,
            ModelDebugMode::Flow0 => 26.0,
            ModelDebugMode::Flow1 => 27.0,
            ModelDebugMode::UnsupportedInputs => 28.0,
            ModelDebugMode::ViewDirection => 29.0,
            ModelDebugMode::LitSpecular => 30.0,
        }
    }
}

pub(crate) fn lightshaft_uses_dedicated_pipeline(debug_mode: ModelDebugMode) -> bool {
    matches!(debug_mode, ModelDebugMode::Final)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ModelGlassBlendMode {
    #[default]
    Alpha,
    Additive,
}

/// Lens controls in scene units and full-resolution pixels.
#[derive(Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DepthOfField {
    /// Camera-axis distance. Zero focuses on the orbit target.
    pub focus_distance: f32,
    /// Half width of the sharp band, in world units.
    pub focus_range: f32,
    /// Blur radius multiplier for relative near/far defocus, in pixels.
    pub near_radius: f32,
    pub far_radius: f32,
}

impl DepthOfField {
    pub(crate) fn valid(&self) -> bool {
        [self.focus_distance, self.focus_range, self.near_radius, self.far_radius]
            .iter().all(|v| v.is_finite() && *v >= 0.)
    }
}

impl Default for DepthOfField {
    fn default() -> Self {
        Self { focus_distance: 0., focus_range: 0.02, near_radius: 12., far_radius: 12. }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AoMode {
    #[default]
    Off,
    Ssao,
    Gtao,
}

/// Focus is a preview policy. Supply a world-space bounding sphere for the subject.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShadowCascades {
    #[default]
    Two,
    Three,
    Four,
    Focus { center: [f32; 3], radius: f32 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShadowFilter {
    #[default]
    Pcf,
    Rotated20,
    Pcss,
}

/// Retail `ShadowTextureSizeType_DX11` resolution tier (`512² / 1024² / 2048²`).
/// Both CSM cascades and the character-focused `sSpShadowMap` (`ShadowCascades::Focus`)
/// follow `W × W`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShadowResolution {
    /// Follows `QualityTier` (`High` -> `1024²`, `Medium` -> `512²`).
    #[default]
    Auto,
    /// `ShadowTextureSizeType_DX11 = 0`: `512 × 512`.
    Low512,
    /// `ShadowTextureSizeType_DX11 = 1`: `1024 × 1024`.
    Normal1024,
    /// `ShadowTextureSizeType_DX11 = 2`: `2048 × 2048` (clamped to `1024²` on `Medium`).
    High2048,
}

/// Retail `g_ShadowBiasParameter` (16 B) and caster depth bias defaults
/// (`ffxiv_dx11.exe` `2c3713–2c372e`, `2d3ba0–2d3da5`). Overridable for calibration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowBiasParams {
    /// `cb.x`: local light Chara receiver normal bias (default `0.0`).
    pub local_chara_normal_bias: f32,
    /// `cb.y`: directional light & local light BG receiver normal bias (default `0.05`; hair/fur `0.025`).
    pub normal_bias: f32,
    /// `cb.z`: grazing angle cosine threshold `1.0 - angle_deg / 90.0` (default `1.0` for `0°`).
    pub grazing_cos_threshold: f32,
    /// Orthographic depth bias `[rbx+0x9a8]` (default `0.007`).
    pub ortho_depth_bias: f32,
    /// Perspective cascade / spot depth bias table (`[0.01, 0.01, 0.02, 0.04]`).
    pub perspective_depth_bias: [f32; 4],
}

impl Default for ShadowBiasParams {
    fn default() -> Self {
        Self {
            local_chara_normal_bias: 0.0,
            normal_bias: 0.05,
            grazing_cos_threshold: 1.0,
            ortho_depth_bias: 0.007,
            perspective_depth_bias: [0.01, 0.01, 0.02, 0.04],
        }
    }
}

impl ShadowBiasParams {
    pub(crate) fn normalized(self) -> Self {
        let non_neg = |v: f32, fallback: f32| {
            if v.is_finite() { v.max(0.0) } else { fallback }
        };
        Self {
            local_chara_normal_bias: non_neg(self.local_chara_normal_bias, 0.0),
            normal_bias: non_neg(self.normal_bias, 0.05),
            grazing_cos_threshold: if self.grazing_cos_threshold.is_finite() {
                self.grazing_cos_threshold.clamp(1e-4, 1.0)
            } else {
                1.0
            },
            ortho_depth_bias: non_neg(self.ortho_depth_bias, 0.007),
            perspective_depth_bias: [
                non_neg(self.perspective_depth_bias[0], 0.01),
                non_neg(self.perspective_depth_bias[1], 0.01),
                non_neg(self.perspective_depth_bias[2], 0.02),
                non_neg(self.perspective_depth_bias[3], 0.04),
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelRenderOptions {
    pub quality_tier: QualityTier,
    /// Deterministic offscreen policy cap. WebGPU limits do not report VRAM.
    pub offscreen_budget_bytes: u64,
    /// Final encoding. LegacySrgb keeps the studio toe and standard sRGB transfer.
    pub output_color_mode: OutputColorMode,
    /// Game ToneAdjust slider. 50 bypasses the power curve.
    pub gamma_slider: u8,
    /// Return unassociated display RGB for transparent PNGs in GameSqrtUnorm.
    /// Leave false for premultiplied canvases. Alpha always represents coverage.
    pub straight_alpha: bool,
    pub color_vision_filter: Option<ColorVisionFilter>,
    pub auto_exposure: bool,
    /// Uniform wetness before material-specific attenuation.
    pub wetness: f32,
    /// Common[2].x gain applied only to specular glare. Client seed is 0.5.
    pub specular_glare_gain: f32,
    /// PbrParameterCommon[0].z limits occlusion for positive-P8 types.
    pub subsurface_ao: f32,
    /// Explicit cut/seek signal for hosts that own their own timeline.
    pub history_cut: bool,
    /// Force a mesh detail level (0–2). By default each MDL uses its distance ranges.
    pub lod_override: Option<u8>,
    /// Optional frame override for the scene’s sampled world lighting.
    pub weather: Option<crate::scene::world_environment::WeatherLighting>,
    /// Legacy uses a display-linear cube. Game mode samples an explicit cube
    /// after sqrt/Gamma and never applies the weather grade. Zero bypasses both.
    pub color_grade_strength: f32,
    /// Signed CoC is zero in the focus band and grows independently on either side.
    pub depth_of_field: Option<DepthOfField>,
    pub taa_enabled: bool,
    /// Reproject through camera depth only, for comparison with the previous resolve.
    pub taa_camera_only: bool,
    /// Accumulate GTAO independently of color history. Requests single sampling.
    pub ao_temporal: bool,
    pub normal_mapping: bool,
    /// Cast cascades from the active preview or weather key light.
    pub shadows_enabled: bool,
    pub shadow_cascades: ShadowCascades,
    pub shadow_filter: ShadowFilter,
    pub shadow_resolution: ShadowResolution,
    pub shadow_bias: ShadowBiasParams,
    /// Apply screen-space occlusion to ambient diffuse and environment reflections.
    pub ao_mode: AoMode,
    pub normal_y_sign: f32,
    pub bloom: bool,
    pub bloom_strength: f32,
    pub star_blur: StarBlurMode,
    /// Two passes for the light preset, three for the full client kernel.
    pub star_blur_rounds: u8,
    /// Clockwise from vertical in texture coordinates, in degrees.
    pub star_angle_degrees: f32,
    /// Destination attenuation in the RGB-only GlareComposite blend.
    pub soft_focus_weight: f32,
    /// Constant view-space distance for bright-pass tests. None is the far limit.
    pub glare_depth: Option<f32>,
    /// Constant packed geometry A approximation. Independent of scene coverage.
    pub glare_occlusion: f32,
    pub uv_scroll_time: f32,
    /// World-space character wind vector. Zero selects the default no-movement permutation.
    pub material_wind: [f32; 3],
    /// Angular speed (radians/second) of the BG waving phase.
    pub bg_wind_speed: f32,
    /// Secondary world-space displacement vector, weighted by COLOR1.b.
    pub bg_wind_secondary: [f32; 3],
    /// Already adapted luminance for g_CommonParameter[3].x. None disables adaptation.
    pub adapted_luminance: Option<f32>,
    /// VerticalFog base and auxiliary layer instance strengths (g_Parameter[1,2].w).
    pub vertical_fog_opacity: [f32; 2],
    /// Use ENVB sky and distance weights on vertical fog surfaces.
    pub vertical_fog_sky: bool,
    /// VerticalFog near and far instance color multipliers.
    pub vertical_fog_tints: [[f32; 3]; 2],
    /// Ambient visibility supplied by the caller (1 = unoccluded).
    pub ambient_visibility: f32,
    /// Camera roll around the view direction, in radians.
    pub camera_roll: f32,
    /// Optional custom scene background in linear RGB + alpha (`[0.0..=1.0; 4]`).
    /// `None` preserves the default studio HDR clear color.
    pub background_color: Option<[f32; 4]>,
    /// Trace near-field water reflections against the captured opaque scene.
    pub water_screen_reflections: bool,
    /// Render a mirrored scene for the dominant water plane when reflections are enabled.
    pub water_planar_reflections: bool,
    /// Apply the two-pass diffusion filter to visible skin.
    pub skin_screen_diffusion: bool,
    /// Pre-albedo diffusion for modern ColorTable rows with positive P8 and P60.
    pub material_diffusion: bool,
    /// Directional scene-color filtering, optionally followed by the main-view four-tap pass.
    pub fur_blur: FurBlurMode,
    /// Strength of the broad dermal diffusion lobe (zero to one).
    pub skin_diffusion_strength: f32,
    /// World-to-environment orientation applied to the crystal reflection vector.
    pub env_rotation: glam::Quat,
    /// Horizontal rotation offset (radians) applied to the camera-relative key light.
    pub light_yaw: f32,
    /// Direct key light intensity multiplier (`1.0` = default studio key light).
    pub key_light_intensity: f32,
    /// Hemisphere ambient + studio environment intensity multiplier (`1.0` = default).
    pub ambient_intensity: f32,
    /// VFX 粒子采样时钟（秒）；web 循环每帧写入，快照路径固定值保证确定性。
    pub vfx_time: f32,
    /// 是否绘制常驻 VFX 粒子批次（页面「武器特效」开关）。
    pub vfx_enabled: bool,
    /// Apricot forward scene inputs: ToneMapParameter[0].x, .w and
    /// ToneMapSampler red sampled at (0.5, 0.5). Neutral preview by default.
    pub particle_tone: [f32; 3],
    /// Runtime material dynamic emissive multiplier. The preview default is
    /// the identity; the shader consumes it only for ColorTable emissive.
    pub dynamic_emissive_color: [f32; 3],
    /// Runtime `InstanceParameter.m_EnvParameter.w` for the Aura emissive gate.
    /// SqPack does not contain this per-instance value, so the default is off.
    pub instance_env_parameter_w: f32,
    /// Frame override. None inherits scene lights, Some(empty) clears them.
    pub local_lights: Option<crate::scene::LocalLights>,
    /// Legacy input for up to two AVFX `Efct` point lights. xyz is world position and w is the
    /// attenuation exponent; color.w is the reach distance.
    pub vfx_point_position: [[f32; 4]; 2],
    pub vfx_point_color: [[f32; 4]; 2],
    pub debug_mode: ModelDebugMode,
    pub glass_blend_mode: ModelGlassBlendMode,
    /// 场景 HDR 目标的 MSAA 采样数：1 = 关闭，4 = 4x 多重采样（resolve 后进
    /// bloom/compose）。属于渲染上下文创建参数，切换需要重建管线与场景纹理。
    pub msaa_samples: u32,
    /// Enable weighted blended OIT for intersecting ordinary translucent surfaces.
    /// Opt in only where needed. Refraction, multiply and dither remain ordered.
    pub weighted_oit: bool,
    /// 透明材质的 Dither 深度预通道。游戏使用它做深度覆盖，但在没有 MSAA
    /// 的离线预览中会产生 screen-door 黑洞，因此默认关闭；需要审计时可显式开启。
    pub dither_depth_prepass: bool,
}

impl Default for ModelRenderOptions {
    fn default() -> Self {
        Self {
            quality_tier: QualityTier::Auto,
            offscreen_budget_bytes: 256 * 1024 * 1024,
            output_color_mode: OutputColorMode::LegacySrgb,
            gamma_slider: 50,
            straight_alpha: false,
            color_vision_filter: None,
            auto_exposure: false,
            wetness: 0.,
            specular_glare_gain: 1.,
            subsurface_ao: 1.,
            history_cut: false,
            lod_override: None,
            weather: None,
            color_grade_strength: 0.,
            depth_of_field: None,
            taa_enabled: false,
            taa_camera_only: false,
            ao_temporal: false,
            normal_mapping: true,
            shadows_enabled: false,
            shadow_cascades: Default::default(),
            shadow_filter: Default::default(),
            shadow_resolution: ShadowResolution::default(),
            shadow_bias: ShadowBiasParams::default(),
            ao_mode: AoMode::Off,
            normal_y_sign: 1.0,
            bloom: true,
            bloom_strength: DEFAULT_BLOOM_STRENGTH,
            star_blur: StarBlurMode::Auto,
            star_blur_rounds: 3,
            star_angle_degrees: f32::from_bits(0x3edf66f3).to_degrees(),
            soft_focus_weight: 0.,
            glare_depth: None,
            glare_occlusion: 0.,
            uv_scroll_time: 0.0,
            material_wind: [0.; 3],
            bg_wind_speed: 1.,
            bg_wind_secondary: [0.; 3],
            adapted_luminance: None,
            vertical_fog_opacity: [1., 0.],
            vertical_fog_sky: true,
            vertical_fog_tints: [[1.; 3]; 2],
            ambient_visibility: 1.0,
            camera_roll: 0.0,
            background_color: None,
            water_screen_reflections: true,
            water_planar_reflections: true,
            skin_screen_diffusion: true,
            material_diffusion: true,
            fur_blur: FurBlurMode::default(),
            skin_diffusion_strength: 1.,
            env_rotation: glam::Quat::IDENTITY,
            light_yaw: 0.0,
            key_light_intensity: 1.0,
            ambient_intensity: 1.0,
            vfx_time: 0.0,
            vfx_enabled: true,
            particle_tone: [0., 1., 1.],
            dynamic_emissive_color: [1.0; 3],
            instance_env_parameter_w: 0.0,
            local_lights: None,
            vfx_point_position: [[0.0; 4]; 2],
            vfx_point_color: [[0.0; 4]; 2],
            debug_mode: ModelDebugMode::Final,
            glass_blend_mode: ModelGlassBlendMode::Alpha,
            msaa_samples: 1,
            weighted_oit: false,
            dither_depth_prepass: false,
        }
    }
}

impl ModelRenderOptions {
    pub(crate) fn temporal_ao(self) -> bool {
        self.ao_temporal && self.ao_mode == AoMode::Gtao
    }

    pub(crate) fn needs_motion(self) -> bool {
        (self.taa_enabled && !self.taa_camera_only) || self.temporal_ao()
    }

    pub(crate) fn normalized(self) -> Self {
        Self {
            lod_override: self.lod_override.map(|level| level.min(2)),
            color_grade_strength: if self.color_grade_strength.is_finite() { self.color_grade_strength.clamp(0., 1.) } else { 0. },
            depth_of_field: self.depth_of_field.filter(DepthOfField::valid),
            taa_enabled: self.taa_enabled,
            normal_mapping: self.normal_mapping,
            shadows_enabled: self.shadows_enabled,
            shadow_resolution: self.shadow_resolution,
            shadow_bias: self.shadow_bias.normalized(),
            weather: self.weather,
            normal_y_sign: if self.normal_y_sign < 0.0 { -1.0 } else { 1.0 },
            bloom: self.bloom,
            bloom_strength: self.bloom_strength.clamp(0.0, 2.0),
            star_blur_rounds: self.star_blur_rounds.clamp(2, 3),
            star_angle_degrees: if self.star_angle_degrees.is_finite() {
                self.star_angle_degrees.rem_euclid(360.)
            } else {
                f32::from_bits(0x3edf66f3).to_degrees()
            },
            soft_focus_weight: super::finite_or(self.soft_focus_weight, 0.).clamp(0., 1.),
            glare_depth: self.glare_depth.filter(|d| d.is_finite()).map(|d| d.max(0.)),
            glare_occlusion: super::finite_or(self.glare_occlusion, 0.).clamp(0., 1.),
            bg_wind_secondary: self.bg_wind_secondary.map(|v| if v.is_finite() { v } else { 0. }),
            bg_wind_speed: if self.bg_wind_speed.is_finite() { self.bg_wind_speed } else { 1. },
            adapted_luminance: self.adapted_luminance.filter(|x| x.is_finite() && *x >= 0.),
            vertical_fog_opacity: self.vertical_fog_opacity.map(|v| if v.is_finite() { v.clamp(0., 1.) } else { 0. }),
            vertical_fog_sky: self.vertical_fog_sky,
            vertical_fog_tints: self.vertical_fog_tints.map(|rgb| rgb.map(|v| if v.is_finite() { v.max(0.) } else { 1. })),
            material_wind: self
                .material_wind
                .map(|v| if v.is_finite() { v } else { 0. }),
            ambient_visibility: if self.ambient_visibility.is_finite() {
                self.ambient_visibility.clamp(0., 1.)
            } else {
                1.
            },
            uv_scroll_time: if self.uv_scroll_time.is_finite() {
                self.uv_scroll_time
            } else {
                0.0
            },
            camera_roll: if self.camera_roll.is_finite() {
                self.camera_roll
            } else {
                0.0
            },
            background_color: self.background_color.map(|rgba| {
                rgba.map(|v| if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 })
            }),
            water_screen_reflections: self.water_screen_reflections,
            water_planar_reflections: self.water_planar_reflections,
            skin_screen_diffusion: self.skin_screen_diffusion,
            material_diffusion: self.material_diffusion,
            fur_blur: self.fur_blur,
            skin_diffusion_strength: if self.skin_diffusion_strength.is_finite() { self.skin_diffusion_strength.clamp(0., 1.) } else { 1. },
            env_rotation: if self.env_rotation.is_finite() && self.env_rotation.length_squared() > 1e-8 && self.env_rotation.length_squared().is_finite() {
                self.env_rotation.normalize()
            } else { glam::Quat::IDENTITY },
            light_yaw: if self.light_yaw.is_finite() {
                self.light_yaw
            } else {
                0.0
            },
            key_light_intensity: if self.key_light_intensity.is_finite() {
                self.key_light_intensity.clamp(0.0, 4.0)
            } else {
                1.0
            },
            ambient_intensity: if self.ambient_intensity.is_finite() {
                self.ambient_intensity.clamp(0.0, 4.0)
            } else {
                1.0
            },
            vfx_time: if self.vfx_time.is_finite() {
                self.vfx_time
            } else {
                0.0
            },
            vfx_enabled: self.vfx_enabled,
            particle_tone: self.particle_tone,
            dynamic_emissive_color: self
                .dynamic_emissive_color
                .map(|value| if value.is_finite() { value } else { 1.0 }),
            instance_env_parameter_w: if self.instance_env_parameter_w.is_finite() {
                self.instance_env_parameter_w
            } else {
                0.0
            },
            vfx_point_position: self.vfx_point_position.map(|light| {
                light.map(|value| if value.is_finite() { value } else { 0.0 })
            }),
            vfx_point_color: self.vfx_point_color.map(|light| {
                light.map(|value| if value.is_finite() { value } else { 0.0 })
            }),
            debug_mode: self.debug_mode,
            glass_blend_mode: self.glass_blend_mode,
            msaa_samples: self.msaa_samples,
            weighted_oit: self.weighted_oit,
            wetness: if self.wetness.is_finite() { self.wetness.clamp(0., 1.) } else { 0. },
            specular_glare_gain: if self.specular_glare_gain.is_finite() { self.specular_glare_gain.max(0.) } else { 1. },
            subsurface_ao: if self.subsurface_ao.is_finite() { self.subsurface_ao.clamp(0.,1.) } else { 1. },
            gamma_slider: self.gamma_slider.min(100),
            ..self
        }
    }

    /// MSAA 采样数归一：仅支持 1（关闭）与 4（4x），其余值就近归入。
    pub fn msaa_samples(self) -> u32 {
        if self.msaa_samples >= 3
            && !self.taa_enabled && !self.temporal_ao()
            && matches!(self.quality_tier, QualityTier::Auto | QualityTier::High)
        {
            4
        } else {
            1
        }
    }

    pub(crate) fn star_mode(self) -> StarBlurMode {
        use StarBlurMode::*;
        if !self.bloom || self.bloom_strength <= 0. || self.quality_tier == QualityTier::Low {
            return Off;
        }
        match (self.star_blur, self.output_color_mode) {
            (Auto, OutputColorMode::GameSqrtUnorm) => Chromatic,
            (Auto, OutputColorMode::LegacySrgb) => Preview,
            (mode, _) => mode,
        }
    }

    pub(crate) fn chromatic_stars(self) -> bool {
        self.star_mode() == StarBlurMode::Chromatic
    }

    pub(crate) fn bright_pass_weight(self) -> f32 {
        self.glare_depth.map_or(1., |d| 1. - 1. / (d + 2.))
            * (1. - self.glare_occlusion * self.glare_occlusion)
    }

    pub(crate) fn output_gamma(self) -> f32 {
        match self.output_color_mode {
            OutputColorMode::LegacySrgb => 0.,
            OutputColorMode::GameSqrtUnorm => {
                0.8 + 0.4 * (1. - f32::from(self.gamma_slider.min(100)) / 100.)
            }
        }
    }

    pub(crate) fn bloom_strength(self) -> f32 {
        let normalized = self.normalized();
        if normalized.bloom {
            normalized.bloom_strength
        } else {
            0.0
        }
    }
}
