//! Unified `AsyncResource`-first asset loaders returning [`LoadedModel`] and typed [`AssetError`].
//!
//! Synchronous hosts can pass [`SyncResource`](crate::assets::SyncResource) or
//! call the `*_sync` helpers directly without an async runtime.

use std::collections::HashMap;

use crate::assets::formats::havok::{
    animation::{ModelAnimationSet, load_animation_set_from_pap_bytes},
    skeleton::{ModelSkeleton, load_skeleton_from_sklb_bytes},
};
use crate::assets::loaders::{
    CharaModelLoadRequest, EquipmentModelLoadRequest, FurnitureModelLoadRequest,
    WeaponModelLoadRequest, load_chara_model_with_skeleton_from_async_resource,
    load_equipment_model_from_async_resource, load_exact_model_from_async_resource,
    load_furniture_model_from_async_resource, load_weapon_model_from_async_resource,
};
use crate::assets::model::LoadedModel;
use crate::assets::storage::resource::{AsyncResource, Resource, SyncResource, block_on_ready};
use crate::assets::store::AssetError;

pub async fn load_weapon_model<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &WeaponModelLoadRequest,
) -> Result<LoadedModel, AssetError> {
    load_weapon_model_from_async_resource(resource, request)
        .await
        .map_err(|err| AssetError::Load {
            kind: "weapon model",
            reason: err.to_string(),
        })
}

pub async fn load_equipment_model<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &EquipmentModelLoadRequest,
) -> Result<LoadedModel, AssetError> {
    load_equipment_model_from_async_resource(resource, request)
        .await
        .map_err(|err| AssetError::Load {
            kind: "equipment model",
            reason: err.to_string(),
        })
}

pub async fn load_furniture_model<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &FurnitureModelLoadRequest,
) -> Result<LoadedModel, AssetError> {
    load_furniture_model_from_async_resource(resource, request)
        .await
        .map_err(|err| AssetError::Load {
            kind: "furniture model",
            reason: err.to_string(),
        })
}

pub async fn load_chara_model<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &CharaModelLoadRequest,
) -> Result<(LoadedModel, Option<ModelSkeleton>), AssetError> {
    load_chara_model_with_skeleton_from_async_resource(resource, request)
        .await
        .map_err(|err| AssetError::Load {
            kind: "character model",
            reason: err.to_string(),
        })
}

pub async fn load_skeleton<R: AsyncResource + ?Sized>(
    resource: &R,
    path: &str,
) -> Result<ModelSkeleton, AssetError> {
    let bytes = resource.read(path).await?;
    load_skeleton_from_sklb_bytes(&bytes).map_err(|err| AssetError::Load {
        kind: "skeleton",
        reason: err.to_string(),
    })
}

pub async fn load_animations<R: AsyncResource + ?Sized>(
    resource: &R,
    path: &str,
    skeleton: &ModelSkeleton,
) -> Result<ModelAnimationSet, AssetError> {
    let bytes = resource.read(path).await?;
    load_animation_set_from_pap_bytes(&bytes, skeleton).map_err(|err| AssetError::Load {
        kind: "animation",
        reason: err.to_string(),
    })
}

pub async fn load_exact_model<R: AsyncResource + ?Sized>(
    resource: &R,
    path: String,
    materials: HashMap<String, String>,
    variant: u16,
) -> Result<LoadedModel, AssetError> {
    load_exact_model_from_async_resource(resource, path, materials, variant)
        .await
        .map_err(|err| AssetError::Load {
            kind: "model",
            reason: err.to_string(),
        })
}

pub fn load_skeleton_sync<R: Resource>(
    resource: &mut R,
    path: &str,
) -> Result<ModelSkeleton, AssetError> {
    block_on_ready(load_skeleton(&SyncResource::new(resource), path))
}

pub fn load_animations_sync<R: Resource>(
    resource: &mut R,
    path: &str,
    skeleton: &ModelSkeleton,
) -> Result<ModelAnimationSet, AssetError> {
    block_on_ready(load_animations(
        &SyncResource::new(resource),
        path,
        skeleton,
    ))
}
