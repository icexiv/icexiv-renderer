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
#[cfg(all(target_arch = "wasm32", feature = "assembly-audit"))]
pub(crate) use instance::flatten_model_with_options_and_skeleton;
mod material;
mod options;
mod pipelines;
mod postprocess;
pub(crate) mod document;
mod scene_effects;
mod vfx;
mod vfx_attachments;

#[cfg(test)]
mod tests;

pub use context::{
    BatchInspection, FrameAttachments, ModelInstance, ModelRenderContext, ModelRenderer, SurfaceDraw, VfxDissolveResource,
};
pub use options::{
    ModelDebugMode, ModelGlassBlendMode, ModelRenderOptions, WeaponRenderOptions, WeaponRenderer,
};
pub use pipelines::PipelineInspection;
pub use vfx::{
    GpuVfxDecalInstance, GpuVfxQuad, VfxAuraGpuTexture, VfxAuraTextureUploadError, VfxParticleStyle,
    VfxParticles, VfxTextureCubeMipInput, VfxTextureInput, VfxTextureMipInput,
    VfxTextureMipRgba16fInput,
};
pub(crate) use vfx_attachments::{ModelSkinHost, PreparedDissolve};
pub use vfx_attachments::{
    ParticleMaterials,
    WeaponVfxAuraBindings, WeaponVfxAuraInput, WeaponVfxAuraInstance, WeaponVfxAuraResource,
    WeaponVfxParticles, WeaponVfxPlayback, prepare_weapon_vfx_aura_inputs,
};

use context::*;
use instance::*;
use material::*;
use options::*;
use pipelines::*;
use postprocess::*;
use scene_effects::*;
use vfx::*;
