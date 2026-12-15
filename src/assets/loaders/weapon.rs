use super::mesh::{ModelPathContext, load_model_meshes_from_async_resource};
#[cfg(not(target_arch = "wasm32"))]
use super::model_load::normalize_game_dir;
use super::model_load::{ModelLoadRequest, ModelMeshLoadFailure};
use super::staining::load_staining_templates_from_async_resource;
use super::texture::attach_shared_material_arrays_from_async_resource;
use crate::assets::model::{LoadedModel, ModelCatalogItem, ModelLoadRole, calculate_model_bounds};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use std::collections::HashMap;

#[cfg(not(target_arch = "wasm32"))]
pub fn load_weapon_model_from_game_dir(
    game_dir: &std::path::Path,
    item: &ModelCatalogItem,
) -> anyhow::Result<LoadedModel> {
    use anyhow::{Context, anyhow};

    let game_dir = normalize_game_dir(game_dir)?;
    let game_dir = game_dir
        .to_str()
        .ok_or_else(|| anyhow!("game dir is not valid UTF-8: {}", game_dir.display()))?;
    let mut resource = crate::assets::resource::SqPackResource::from_existing(game_dir);
    load_weapon_model_from_resource(&mut resource, item).with_context(|| {
        format!(
            "failed to load weapon model for {} ({})",
            item.name, item.id
        )
    })
}

pub fn load_weapon_model_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    item: &ModelCatalogItem,
) -> anyhow::Result<LoadedModel> {
    load_weapon_model_from_resource_request(resource, &ModelLoadRequest::from(item))
}

pub fn load_weapon_model_from_resource_request<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &ModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
    block_on_ready(load_weapon_model_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_weapon_model_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &ModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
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
        load_staining_templates_from_async_resource(resource, stain_ids, &mut loaded_paths).await;

    load_model_meshes_from_async_resource(
        resource,
        ModelPathContext::Weapon(model_main),
        &staining,
        &mut loaded_paths,
        &mut materials,
        &mut textures,
        &mut meshes,
        &mut color_table_sources,
    )
    .await
    .map_err(ModelMeshLoadFailure::into_error)?;

    if let Some(model_sub) = model_sub {
        if model_sub.model_id != model_main.model_id || model_sub.raw != model_main.raw {
            if let Err(failure) = load_model_meshes_from_async_resource(
                resource,
                ModelPathContext::Weapon(model_sub),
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
        model_main,
        model_sub,
        stain_ids,
        load_diagnostics,
        loaded_paths,
        bounds: calculate_model_bounds(&meshes),
        materials,
        textures,
        meshes,
    })
}
