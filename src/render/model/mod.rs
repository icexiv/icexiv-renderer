//! Model renderer: GPU context, per-frame passes, material data pipeline,
//! and the shader regression tests. The WGSL/WESL shader sources live in
//! `../shaders/` and are compiled to `OUT_DIR` artifacts by `build.rs`.

use std::collections::HashMap;

use half::f16;
use wgpu::util::DeviceExt;
use crate::assets::MaterialSpecularType;

use crate::render::{
    MaterialAlphaMode, MaterialDrawDepthMode, MaterialFlowMode, MaterialLightingMode,
    MaterialRenderMode, MaterialShaderFamily, MaterialSkinValueMode, MaterialValueMode,
    ModelMaterial, ModelMeshDrawRole, ModelRenderData, ModelTexture, ModelTextureKind,
    PreparedAlphaSource, PreparedMaterial, PreparedMaterialUnsupportedInputs, PreparedModelOptions,
    PreparedRenderPass, PreparedTextureAddressMode, PreparedTextureColorSpace,
    PreparedTextureFilter, PreparedTextureSampling, PreparedUvSource, material_shader_family,
    model_mesh_vertices_with_shape_mask, prepare_model_for_render_with_options,
};

mod context;
mod instance;
pub(crate) use context::{GpuModelAsset, ModelCacheKey};
pub(crate) use instance::{flatten_model_with_options_and_skeleton, scene_bounds_from_spheres};
mod material;
#[cfg(test)]
pub(crate) use material::fallback_material;
mod options;
mod grading;
pub use grading::ColorLut;
mod pipelines;
mod postprocess;
pub(crate) mod shaders;
pub(crate) mod document;
mod scene_effects;
mod vfx;
mod vfx_attachments;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod wgsl_audit;

pub use context::{
    DeviceCapabilities, FramePass, FrameResourceLedger, FrameTargetCost,
    BatchInspection, FrameAttachments, ModelInstance, ModelRenderContext, ModelRenderer, SurfaceDraw, VfxDissolveResource,
};
pub use options::{
    AoMode, ColorVisionFilter, CombatStatusOverride, DepthOfField, FurBlurMode, InstanceOptics, ModelDebugMode,
    ModelGlassBlendMode, ModelRenderOptions, OutputColorMode, ProbeMode, QualityTier, ShadowBiasParams, ShadowCascades, ShadowFilter, ShadowResolution, StarBlurMode,
};
pub use pipelines::PipelineInspection;
pub use vfx::{
    GpuVfxDecalInstance, GpuVfxQuad, VfxAuraGpuTexture, VfxAuraTextureUploadError, VfxParticleStyle,
    VfxParticles, VfxTextureCubeMipInput, VfxTextureInput, VfxTextureMipInput,
    VfxTextureMipRgba16fInput,
};
pub(crate) use vfx_attachments::{prepare_file_aura_inputs, ModelSkinHost, PreparedDissolve, ResidentGpuBatch};
pub use vfx_attachments::{
    ParticleMaterials,
    ModelVfxAuraBindings, ModelVfxAuraInput, ModelVfxAuraInstance, ModelVfxAuraResource,
    ModelVfxParticles, ModelVfxPlayback, prepare_model_vfx_aura_inputs,
};

use context::*;
use instance::*;
pub(crate) use material::camera_uniform_and_vfx_view;
#[cfg(all(feature = "inspector", not(target_arch = "wasm32")))]
pub(crate) use material::screen_orbit_delta;
use material::*;
use options::*;
use pipelines::*;
use postprocess::*;
use scene_effects::*;
use vfx::*;
