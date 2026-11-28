//! Render-facing asset loaders shared by native and WASM consumers.
//!
//! The unconditional surface (texture-array paths and the shared model
//! re-exports) lives here. Everything that needs Physis-backed game data
//! (SqPack reads, material composition, character assembly) lives in the gated
//! [`game_data`] submodule and is re-exported so `assets::loaders::*` keeps its
//! existing surface.

pub use crate::model::{
    BakedColorTableMaps, ColorTableRowColors, EQUIPMENT_MODEL_FALLBACK_RACE_ID, EquipmentSlotInfo,
    MaterialCharacterScrollVariant, MaterialDecalColorMode, MaterialDrawDepthMode,
    MaterialFlowMode, MaterialLightShaftType, MaterialLightingMode, MaterialRenderMode,
    MaterialSkinValueMode, MaterialSpecularType, MaterialSubColorMode, MaterialValueMode,
    ModelBounds, ModelColorDyeTable, ModelData, ModelDawntrailColorDyeTableRow,
    ModelLegacyColorDyeTableRow, ModelMaterial, ModelMaterialReferenceFallback,
    ModelMaterialReferenceFallbackKind, ModelMaterialTextureArrays, ModelMesh, ModelMeshDrawRole,
    ModelRenderData, ModelShapeTarget, ModelShapeVertexDelta, ModelStainingApplication,
    ModelSubmeshInfo, ModelTexture, ModelTextureKind, ModelTextureTexelLayout, ModelVertex,
    PackedEquipmentModelId, PackedModelId, PreparedMeshVisibility, PreparedModelOptions,
    StainingApplicationReport, WeaponCatalogCounts, WeaponCatalogItem, WeaponCatalogPackage,
    WeaponMaterialAlphaMode, WeaponMaterialRenderMode, WeaponModelBounds, WeaponModelData,
    WeaponModelLoadCandidateDiagnostic, WeaponModelLoadCandidateStatus, WeaponModelLoadDiagnostic,
    WeaponModelLoadRole, WeaponModelMaterial, WeaponModelMesh, WeaponModelTexture,
    WeaponModelTextureKind, WeaponModelVertex, bake_color_table_maps, calculate_model_bounds,
    equipment_material_candidate_paths, equipment_material_candidate_paths_with_version,
    equipment_model_candidate_paths, equipment_slot_info, is_weapon_equip_slot_category,
    material_color, mesh_draw_role_for_category, weapon_material_candidate_paths,
    weapon_model_candidate_paths, weapon_slot_label,
};

pub const CHARACTER_TILE_NORMAL_ARRAY_PATH: &str = "chara/common/texture/tile_norm_array.tex";
pub const CHARACTER_TILE_ORB_ARRAY_PATH: &str = "chara/common/texture/tile_orb_array.tex";
pub const BG_DETAIL_DIFFUSE_ARRAY_PATH: &str = "bgcommon/nature/detail/texture/detail_d_array.tex";
pub const BG_DETAIL_NORMAL_ARRAY_PATH: &str = "bgcommon/nature/detail/texture/detail_n_array.tex";

#[cfg(feature = "game-data")]
mod game_data;

#[cfg(feature = "game-data")]
pub use game_data::*;
