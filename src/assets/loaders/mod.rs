//! CPU model, material, character and effect loaders shared by Native and Web.

pub use crate::assets::model::{
    ColorTableRowColors, EQUIPMENT_MODEL_FALLBACK_RACE_ID, EquipmentSlotInfo, LoadedModel,
    MaterialAlphaMode, MaterialCharacterScrollVariant, MaterialDecalColorMode,
    MaterialDrawDepthMode, MaterialFlowMode, MaterialLightShaftType, MaterialLightingMode,
    MaterialRenderMode, MaterialSkinValueMode, MaterialSpecularType, MaterialSubColorMode,
    MaterialValueMode, ModelBounds, ModelColorDyeTable, ModelData, ModelDawntrailColorDyeTableRow,
    ModelLegacyColorDyeTableRow, ModelLoadCandidateDiagnostic, ModelLoadCandidateStatus,
    ModelLoadDiagnostic, ModelLoadRole, ModelMaterial, ModelMaterialReferenceFallback,
    ModelMaterialReferenceFallbackKind, ModelMaterialTextureArrays, ModelMesh, ModelMeshDrawRole,
    ModelRenderData, ModelShapeTarget, ModelShapeVertexDelta, ModelStainingApplication,
    ModelSubmeshInfo, ModelTexture, ModelTextureKind, ModelTextureTexelLayout, ModelVertex,
    PackedEquipmentModelId, PackedModelId, PreparedMeshVisibility, PreparedModelOptions,
    StainingApplicationReport, ModelCatalogCounts, ModelCatalogItem, ModelCatalogPackage,
    calculate_model_bounds, equipment_material_candidate_paths,
    equipment_material_candidate_paths_with_version, equipment_model_candidate_paths,
    equipment_slot_category_from_name, equipment_slot_info, equipment_slot_name,
    is_facewear_equip_slot_category, is_weapon_equip_slot_category, material_color,
    EQUIP_SLOT_CATEGORY_BODY, EQUIP_SLOT_CATEGORY_EARS, EQUIP_SLOT_CATEGORY_FACEWEAR,
    EQUIP_SLOT_CATEGORY_FEET, EQUIP_SLOT_CATEGORY_HANDS, EQUIP_SLOT_CATEGORY_HEAD,
    EQUIP_SLOT_CATEGORY_LEGS, EQUIP_SLOT_CATEGORY_NECK, EQUIP_SLOT_CATEGORY_RING_LEFT,
    EQUIP_SLOT_CATEGORY_RING_RIGHT, EQUIP_SLOT_CATEGORY_WRISTS,
    mesh_draw_role_for_category, weapon_material_candidate_paths, weapon_model_candidate_paths,
    weapon_slot_label,
};

pub const CHARACTER_TILE_NORMAL_ARRAY_PATH: &str = "chara/common/texture/tile_norm_array.tex";
pub const CHARACTER_TILE_ORB_ARRAY_PATH: &str = "chara/common/texture/tile_orb_array.tex";
pub const BG_DETAIL_DIFFUSE_ARRAY_PATH: &str = "bgcommon/nature/detail/texture/detail_d_array.tex";
pub const BG_DETAIL_NORMAL_ARRAY_PATH: &str = "bgcommon/nature/detail/texture/detail_n_array.tex";

mod batch;
mod mtrl_adapter;

mod material;

mod equipment;
mod race_deform;
mod staining;
mod model_load;
mod weapon;
pub use equipment::{
    EquipmentModelLoadRequest, load_equipment_model_from_async_resource,
    load_equipment_model_from_resource,
};
pub use staining::{
    StainingTemplates, apply_dressed_piece_stains, apply_model_stains,
    load_staining_templates_all, load_staining_templates_all_async,
};
pub(crate) use staining::restain_materials_with_templates;
pub use model_load::ModelLoadRequest;
pub use weapon::{
    load_weapon_model_from_async_resource, load_weapon_model_from_resource,
    load_weapon_model_from_resource_request,
};
#[cfg(not(target_arch = "wasm32"))]
pub use model_load::normalize_game_dir;
#[cfg(not(target_arch = "wasm32"))]
pub use weapon::load_weapon_model_from_game_dir;

mod material_diagnostics;
pub use material_diagnostics::{
    MaterialColorDyeTableDebug, MaterialColorDyeTableRowDebug, MaterialColorTableDebug,
    MaterialColorTableRowDebug, MaterialConstantDebug, MaterialDebugInfo, MaterialFileHeaderDebug,
    MaterialNamedSetDebug, MaterialResolvedConstantDebug, MaterialResolvedShaderKeyDebug,
    MaterialSamplerDebug, MaterialSamplerFlagSummaryDebug, MaterialSamplerLogicalRole,
    MaterialSemanticSummaryDebug, MaterialShaderHeaderDebug, MaterialShaderKeyDebug,
    MaterialTextureFlagSummaryDebug, MaterialTextureOffsetDebug, ShaderPackageKeyDefaultDebug,
    ShaderPackageMaterialConstantDebug, ShaderPackageSamplerResourceDebug,
    ShaderPackageSemanticDebug, material_debug_info_from_async_resource,
    material_debug_info_from_mtrl_bytes, material_debug_info_from_resource,
    shader_package_semantic_debug_from_async_resource, shader_package_semantic_debug_from_resource,
    shader_package_semantic_debug_from_shpk_bytes,
};

mod mesh;
pub use mesh::{load_exact_model, load_exact_model_from_async_resource, meshes_from_mdl_bytes};

mod furniture;
pub use furniture::{
    FurnitureModelLoadRequest, load_furniture_model_from_async_resource,
    load_furniture_model_from_resource,
};
pub(crate) use furniture::{
    collect_furniture_sgb_assets_from_async_resource,
    load_furniture_model_with_sgb_from_async_resource,
};

mod chara;
#[cfg(not(target_arch = "wasm32"))]
pub use chara::load_character_assembly_from_game_dir;
pub use chara::{
    CharaModelLoadRequest, CharacterAssemblyLoadRequest, DressedEquipmentPiece,
    load_chara_model_from_async_resource, load_chara_model_from_resource,
    load_chara_model_with_skeleton_from_async_resource,
    load_chara_model_with_skeleton_from_resource, load_character_assembly_from_async_resource,
    load_character_assembly_from_resource,
    load_character_assembly_with_skeleton_from_async_resource,
    load_character_assembly_with_skeleton_from_resource,
};

pub(crate) use chara::bake_assembly_race_deforms_from_async_resource;
pub(crate) use outfit::{
    DressedBindSpace, RawActorBody, RawEquipmentPiece, SharedMaterialArrayCache,
    load_dressed_model, load_raw_actor_body_async, load_raw_equipment_piece_async,
    merge_raw_dressed_model_async,
};
mod outfit;
#[cfg(not(target_arch = "wasm32"))]
pub use outfit::load_dressed_character_from_game_dir;
pub use outfit::{
    DressedCharacterData, DressedCharacterLoadRequest, DressedCharacterScene,
    DressedConcealmentPlan, DressedPieceModel, EquipmentMaterialRange,
    WEAPON_ATTACH_BONE_MAIN_HAND, WEAPON_ATTACH_BONE_OFF_HAND, WEAPON_ATTACH_CORRECTION,
    WeaponAttachInfo, load_dressed_character_from_async_resource,
    load_dressed_character_from_resource, load_dressed_character_scene_from_async_resource,
    load_dressed_character_scene_from_resource,
    load_dressed_character_with_skeleton_from_async_resource,
    load_dressed_character_with_skeleton_from_resource,
    load_dressed_piece_model_from_async_resource, load_dressed_piece_model_from_resource,
    plan_dressed_concealment,
};

mod texture;
pub use texture::load_volume_texture;

#[cfg(test)]
mod weapon_material_tests;

#[cfg(test)]
mod furniture_loader_tests;

#[cfg(test)]
mod chara_loader_tests;

mod vfx;
pub(crate) use vfx::loaded_weapon_aura_targets;
pub use vfx::{
    load_weapon_vfx_attachments_from_async_resource, load_weapon_vfx_attachments_from_resource,
    load_weapon_vfx_from_async_resource, load_weapon_vfx_from_resource,
};

#[cfg(test)]
mod vfx_loader_tests;

#[cfg(test)]
mod dressed_character_tests;

#[cfg(test)]
mod dressed_scene_tests;
