use super::mesh::{
    EquipmentModelPathContext, ModelPathContext, load_model_meshes_from_async_resource,
};
use super::outfit::load_imc_entry_from_async_resource;
use super::staining::{load_weapon_staining_templates_from_async_resource, normalize_stain_ids};
use super::texture::attach_shared_material_arrays_from_async_resource;
use super::weapon::WeaponModelMeshLoadFailure;
use crate::assets::model::{
    EQUIPMENT_MODEL_FALLBACK_RACE_ID, LoadedModel, PackedEquipmentModelId, PackedModelId,
    WeaponCatalogItem, ModelLoadRole, calculate_model_bounds, equipment_slot_info,
};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use std::collections::HashMap;

/// 装备模型加载请求。`model_main`/`model_sub` 是 Item 表的原始 u64，按
/// [`PackedEquipmentModelId`] 的装备语义解码（套装 id + IMC 子集 id）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EquipmentModelLoadRequest {
    pub item_id: u32,
    pub item_name: String,
    pub model_main: u64,
    pub model_sub: u64,
    pub equip_slot_category: u32,
    pub race_id: u16,
    pub stain_ids: [u8; 2],
}

impl EquipmentModelLoadRequest {
    pub fn primary_model(&self) -> PackedEquipmentModelId {
        PackedEquipmentModelId::from_raw(self.model_main)
    }

    pub fn secondary_model(&self) -> Option<PackedEquipmentModelId> {
        (self.model_sub != 0).then(|| PackedEquipmentModelId::from_raw(self.model_sub))
    }

    pub fn with_race_id(mut self, race_id: u16) -> Self {
        self.race_id = race_id;
        self
    }

    pub fn with_stain_ids(mut self, stain_ids: [u8; 2]) -> Self {
        self.stain_ids = stain_ids;
        self
    }

    pub(super) fn normalized_stain_ids(&self) -> [u8; 2] {
        normalize_stain_ids(self.stain_ids)
    }
}

impl From<&WeaponCatalogItem> for EquipmentModelLoadRequest {
    fn from(item: &WeaponCatalogItem) -> Self {
        Self {
            item_id: item.id,
            item_name: item.name.clone(),
            model_main: item.model_main,
            model_sub: item.model_sub,
            equip_slot_category: item.equip_slot_category,
            race_id: EQUIPMENT_MODEL_FALLBACK_RACE_ID,
            stain_ids: [0, 0],
        }
    }
}

pub fn load_equipment_model_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &EquipmentModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
    block_on_ready(load_equipment_model_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_equipment_model_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &EquipmentModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
    let Some(slot) = equipment_slot_info(request.equip_slot_category) else {
        return Err(anyhow::anyhow!(
            "equip slot category {} has no equipment model",
            request.equip_slot_category
        ));
    };
    let model_main = request.primary_model();
    let model_sub = request.secondary_model();
    let mut load_diagnostics = Vec::new();
    let mut loaded_paths = Vec::new();
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let stain_ids = request.normalized_stain_ids();
    let staining =
        load_weapon_staining_templates_from_async_resource(resource, stain_ids, &mut loaded_paths)
            .await;

    let mut imc_cache = HashMap::new();
    let main_entry = load_imc_entry_from_async_resource(
        resource,
        &mut imc_cache,
        model_main,
        slot,
        &mut loaded_paths,
        &mut load_diagnostics,
        false,
    )
    .await;
    let main_context = ModelPathContext::Equipment(EquipmentModelPathContext {
        model: model_main,
        slot,
        race_id: request.race_id,
        imc_entry: main_entry,
        strip_embedded_human_skin: true,
    });
    load_model_meshes_from_async_resource(
        resource,
        main_context.clone(),
        &staining,
        &mut loaded_paths,
        &mut materials,
        &mut textures,
        &mut meshes,
        &mut color_table_sources,
    )
    .await
    .map_err(WeaponModelMeshLoadFailure::into_error)?;

    if let Some(model_sub) = model_sub {
        if model_sub.raw != model_main.raw {
            let sub_entry = load_imc_entry_from_async_resource(
                resource,
                &mut imc_cache,
                model_sub,
                slot,
                &mut loaded_paths,
                &mut load_diagnostics,
                false,
            )
            .await;
            let sub_context = ModelPathContext::Equipment(EquipmentModelPathContext {
                model: model_sub,
                slot,
                race_id: request.race_id,
                imc_entry: sub_entry,
                strip_embedded_human_skin: true,
            });
            if let Err(failure) = load_model_meshes_from_async_resource(
                resource,
                sub_context,
                &staining,
                &mut loaded_paths,
                &mut materials,
                &mut textures,
                &mut meshes,
                &mut color_table_sources,
            )
            .await
            {
                load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
            }
        }
    }

    attach_shared_material_arrays_from_async_resource(
        resource,
        &mut materials,
        &mut textures,
        &mut loaded_paths,
    )
    .await;

    if meshes.is_empty() {
        return Err(anyhow::anyhow!(
            "{} has no renderable model meshes",
            request.item_name
        ));
    }

    Ok(LoadedModel {
        item_id: request.item_id,
        item_name: request.item_name.clone(),
        model_main: main_context.diagnostic_model(),
        model_sub: model_sub.map(|model| PackedModelId::from_raw(model.raw)),
        stain_ids,
        load_diagnostics,
        loaded_paths,
        bounds: calculate_model_bounds(&meshes),
        materials,
        textures,
        meshes,
    })
}
