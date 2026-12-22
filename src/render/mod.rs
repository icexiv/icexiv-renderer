//! Unified WebGPU model, material, post-process, and AVFX particle renderer.
//!
//! New hosts should use [`Renderer`], [`RendererOptions`], [`RenderFrame`],
//! [`Camera`], and [`RenderCapabilities`]. Lower-level GPU context and
//! prepared-material primitives are available under [`low_level`] and [`prepared`].

pub(crate) mod action;
pub mod api;
pub mod capabilities;
pub mod model;
pub mod prepared;
#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
pub mod test_support;

// ---- Stable public surface ----

pub use api::{Camera, RenderError, RenderFrame, Renderer, RendererOptions, RendererStats};
pub use capabilities::{
    RenderCapabilities, RenderSetting, RenderSettingOption, RenderSettingType, RenderSettingValue,
    default_render_capabilities,
};
pub use model::{DeviceCapabilities, FramePass, FrameResourceLedger, FrameTargetCost};
pub use model::{
    ColorLut, AoMode, ColorVisionFilter, CombatStatusOverride, DepthOfField, FurBlurMode, InstanceOptics, ModelDebugMode,
    ModelGlassBlendMode, ModelRenderOptions, OutputColorMode, ProbeMode, QualityTier, ShadowCascades, ShadowFilter, StarBlurMode,
};

/// Advanced/low-level GPU rendering primitives for custom passes and inspectors.
pub mod low_level {
    pub use super::model::{
        BatchInspection, FrameAttachments, GpuVfxDecalInstance, GpuVfxQuad, ModelInstance,
        ModelRenderContext, ModelRenderer, ParticleMaterials, PipelineInspection, SurfaceDraw,
        VfxAuraGpuTexture, VfxAuraTextureUploadError, VfxDissolveResource, VfxParticleStyle,
        VfxParticles, VfxTextureCubeMipInput, VfxTextureInput, VfxTextureMipInput,
        VfxTextureMipRgba16fInput, ModelVfxAuraBindings, ModelVfxAuraInput,
        ModelVfxAuraInstance, ModelVfxAuraResource, ModelVfxParticles, ModelVfxPlayback,
        prepare_model_vfx_aura_inputs,
    };
}

// ---- Internal crate-only convenience re-exports ----

#[allow(unused_imports)]
pub(crate) use model::{
    GpuVfxQuad, ModelInstance, ModelRenderContext, ModelRenderer, ParticleMaterials,
    VfxAuraGpuTexture, VfxAuraTextureUploadError, VfxDissolveResource, VfxParticles,
    VfxTextureCubeMipInput, VfxTextureInput, VfxTextureMipInput, VfxTextureMipRgba16fInput,
    ModelVfxAuraBindings, ModelVfxAuraInput, ModelVfxAuraInstance, ModelVfxAuraResource,
    ModelVfxParticles, ModelVfxPlayback, prepare_model_vfx_aura_inputs,
};
#[allow(unused_imports)]
pub(crate) use prepared::*;
