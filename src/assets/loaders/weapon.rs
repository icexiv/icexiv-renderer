use super::mesh::{ModelPathContext, load_model_meshes_from_async_resource};
use super::staining::{load_weapon_staining_templates_from_async_resource, normalize_stain_ids};
use super::texture::attach_shared_material_arrays_from_async_resource;
use crate::assets::model::{
    LoadedModel, PackedModelId, WeaponCatalogItem, ModelLoadCandidateDiagnostic,
    ModelLoadCandidateStatus, ModelLoadDiagnostic, ModelLoadRole,
    calculate_model_bounds,
};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use std::collections::HashMap;

#[cfg(not(target_arch = "wasm32"))]
#[cfg(not(target_arch = "wasm32"))]
pub fn normalize_game_dir(path: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    if path.join("sqpack").is_dir() {
        return Ok(path.to_path_buf());
    }
    let nested = path.join("game");
    if nested.join("sqpack").is_dir() {
        return Ok(nested);
    }
    anyhow::bail!(
        "game directory does not contain sqpack/: {}",
        path.display()
    )
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WeaponModelLoadRequest {
    pub item_id: u32,
    pub item_name: String,
    pub model_main: u64,
    pub model_sub: u64,
    pub stain_ids: [u8; 2],
}

impl WeaponModelLoadRequest {
    pub fn primary_model(&self) -> PackedModelId {
        PackedModelId::from_raw(self.model_main)
    }

    pub fn secondary_model(&self) -> Option<PackedModelId> {
        (self.model_sub != 0).then(|| PackedModelId::from_raw(self.model_sub))
    }

    pub fn with_stain_ids(mut self, stain_ids: [u8; 2]) -> Self {
        self.stain_ids = stain_ids;
        self
    }

    pub(super) fn normalized_stain_ids(&self) -> [u8; 2] {
        normalize_stain_ids(self.stain_ids)
    }
}

impl From<&WeaponCatalogItem> for WeaponModelLoadRequest {
    fn from(item: &WeaponCatalogItem) -> Self {
        Self {
            item_id: item.id,
            item_name: item.name.clone(),
            model_main: item.model_main,
            model_sub: item.model_sub,
            stain_ids: [0, 0],
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub fn load_weapon_model_from_game_dir(
    game_dir: &std::path::Path,
    item: &WeaponCatalogItem,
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
    item: &WeaponCatalogItem,
) -> anyhow::Result<LoadedModel> {
    load_weapon_model_from_resource_request(resource, &WeaponModelLoadRequest::from(item))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct WeaponModelMeshLoadFailure {
    pub(super) model: PackedModelId,
    pub(super) candidates: Vec<ModelLoadCandidateDiagnostic>,
}

impl WeaponModelMeshLoadFailure {
    pub(super) fn new(
        model: PackedModelId,
        candidates: Vec<ModelLoadCandidateDiagnostic>,
    ) -> Self {
        Self { model, candidates }
    }

    pub(super) fn message(&self) -> String {
        let tried = self
            .candidates
            .iter()
            .map(|candidate| format!("{}: {}", candidate.path, candidate.error))
            .collect::<Vec<_>>()
            .join("; ");
        format!(
            "unable to read weapon model {} (tried: {})",
            self.model.model_id, tried
        )
    }

    pub(super) fn into_error(self) -> anyhow::Error {
        anyhow::anyhow!(self.message())
    }

    pub(super) fn into_diagnostic(self, role: ModelLoadRole) -> ModelLoadDiagnostic {
        ModelLoadDiagnostic {
            role,
            model: self.model,
            error: self.message(),
            candidates: self.candidates,
        }
    }
}

pub(super) fn model_load_candidate(
    path: String,
    status: ModelLoadCandidateStatus,
    error: impl Into<String>,
) -> ModelLoadCandidateDiagnostic {
    ModelLoadCandidateDiagnostic {
        path,
        status,
        error: error.into(),
    }
}

pub(super) fn resource_error_status(
    error: &crate::assets::resource::ResourceError,
) -> ModelLoadCandidateStatus {
    match error {
        crate::assets::resource::ResourceError::FileNotFound { .. } => {
            ModelLoadCandidateStatus::Missing
        }
        _ => ModelLoadCandidateStatus::ReadError,
    }
}

pub fn load_weapon_model_from_resource_request<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &WeaponModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
    block_on_ready(load_weapon_model_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_weapon_model_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &WeaponModelLoadRequest,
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
        load_weapon_staining_templates_from_async_resource(resource, stain_ids, &mut loaded_paths)
            .await;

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
    .map_err(WeaponModelMeshLoadFailure::into_error)?;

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
