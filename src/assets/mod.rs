//! CPU-side FFXIV asset loading, content-addressed storage, and resource I/O.
//!
//! Stable public types are re-exported explicitly at the module root.
//! Lower-level format parsers and loader modules remain accessible via their
//! explicit submodules (`formats`, `loaders`, `chara`, `furniture`, `model`, `vfx`).

pub mod chara;
pub mod formats;
pub mod furniture;
pub mod load;
pub mod loaders;
pub mod model;
pub mod storage;
pub mod store;
pub mod vfx;

pub use icexiv_avfx as avfx;
pub use icexiv_avfx::sim as avfx_sim;

// ---- Stable public surface (explicit exports, no glob leaks) ----

pub use formats::havok::animation::{ModelAnimationSet, sample_animation_pose};
pub use formats::havok::skeleton::{
    BoneTransform, ModelSkeleton, SkeletonInverseBindCache, SkeletonPose, world_matrices,
};
pub use model::{
    LoadedModel, ModelAsset, ModelBounds, ModelLoadCandidateDiagnostic, ModelLoadCandidateStatus,
    ModelLoadDiagnostic, ModelLoadRole, ModelRenderData, PackedEquipmentModelId, PackedModelId,
    PreparedModelOptions, Stain,
};
pub use storage::resource::{
    AssetRequest, AssetResponse, AsyncResource, MemoryResource, Platform, Resource, ResourceError,
    SyncResource,
};
#[cfg(not(target_arch = "wasm32"))]
pub use storage::resource::SqPackResource;
pub use store::{AssetError, AssetId, Assets, model_asset_content_id};

// ---- Internal crate-only convenience re-exports ----

pub(crate) use chara::assemble as chara_assemble;
pub(crate) use chara::make as character_make;
pub(crate) use chara::models as chara_models;
pub(crate) use chara::scaling as racial_scaling;
pub(crate) use formats::eqp as equipment_params;
pub(crate) use formats::havok::{animation, skeleton};
pub(crate) use formats::imc;
pub(crate) use formats::mdl::geometry as mdl_geometry;
pub(crate) use formats::mdl::metadata as mdl_metadata;
pub(crate) use formats::stm as staining;
pub(crate) use formats::tex as texture_decode;
#[allow(unused_imports)]
pub(crate) use loaders as weapon_models;
pub(crate) use storage::{resource, sqpack};

#[allow(unused_imports)]
pub(crate) use animation::*;
#[allow(unused_imports)]
pub(crate) use avfx::*;
#[allow(unused_imports)]
pub(crate) use chara_assemble::*;
#[allow(unused_imports)]
pub(crate) use chara_models::*;
#[allow(unused_imports)]
pub(crate) use character_make::*;
#[allow(unused_imports)]
pub(crate) use equipment_params::*;
#[allow(unused_imports)]
pub(crate) use furniture::*;
#[allow(unused_imports)]
pub(crate) use imc::*;
#[allow(unused_imports)]
pub(crate) use loaders::*;
#[allow(unused_imports)]
pub(crate) use mdl_metadata::*;
#[allow(unused_imports)]
pub(crate) use model::*;
#[allow(unused_imports)]
pub(crate) use racial_scaling::*;
#[allow(unused_imports)]
pub(crate) use skeleton::*;
#[allow(unused_imports)]
pub(crate) use vfx::*;
