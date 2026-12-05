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
    load_equipment_model_from_async_resource, load_exact_model as load_exact_model_internal,
    load_furniture_model_from_async_resource, load_weapon_model_from_async_resource,
};
use crate::assets::model::LoadedModel;
use crate::assets::storage::resource::{AsyncResource, AsyncResourceBridge, Resource};
use crate::assets::store::AssetError;

pub async fn load_weapon_model<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &WeaponModelLoadRequest,
) -> Result<LoadedModel, AssetError> {
    let mut bridge = AsyncResourceBridge(resource);
    load_weapon_model_from_async_resource(&mut bridge, request)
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
    let mut bridge = AsyncResourceBridge(resource);
    load_equipment_model_from_async_resource(&mut bridge, request)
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
    let mut bridge = AsyncResourceBridge(resource);
    load_furniture_model_from_async_resource(&mut bridge, request)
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
    let mut bridge = AsyncResourceBridge(resource);
    load_chara_model_with_skeleton_from_async_resource(&mut bridge, request)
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

pub fn load_exact_model<R: Resource>(
    resource: &mut R,
    path: String,
    materials: HashMap<String, String>,
    variant: u16,
) -> Result<LoadedModel, AssetError> {
    load_exact_model_internal(resource, path, materials, variant).map_err(|err| AssetError::Load {
        kind: "model",
        reason: err.to_string(),
    })
}

pub fn load_skeleton_sync<R: Resource>(
    resource: &mut R,
    path: &str,
) -> Result<ModelSkeleton, AssetError> {
    let bytes = resource.read(path)?;
    load_skeleton_from_sklb_bytes(&bytes).map_err(|err| AssetError::Load {
        kind: "skeleton",
        reason: err.to_string(),
    })
}

pub fn load_animations_sync<R: Resource>(
    resource: &mut R,
    path: &str,
    skeleton: &ModelSkeleton,
) -> Result<ModelAnimationSet, AssetError> {
    let bytes = resource.read(path)?;
    load_animation_set_from_pap_bytes(&bytes, skeleton).map_err(|err| AssetError::Load {
        kind: "animation",
        reason: err.to_string(),
    })
}
