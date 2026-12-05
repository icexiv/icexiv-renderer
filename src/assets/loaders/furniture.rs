use super::material::push_unique_path;
use super::mesh::{
    FurnitureModelPathContext, ModelPathContext, load_model_meshes_from_async_resource,
};
use super::staining::WeaponStainingTemplates;
use super::texture::attach_shared_material_arrays_from_async_resource;
use super::weapon::WeaponModelMeshLoadFailure;
use crate::assets::furniture::{
    FurnitureCatalogItem, FurnitureModelKind, extract_sgb_asset_paths, furniture_sgb_path,
};
use crate::assets::model::{
    LoadedModel, PackedModelId, ModelLoadRole, calculate_model_bounds,
};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// 家具/庭具模型加载请求。`model_key` 是 HousingFurniture/HousingYardObject 的
/// ModelKey（模型 id），`kind` 决定室内/庭具 SGB 根路径。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FurnitureModelLoadRequest {
    pub item_id: u32,
    pub item_name: String,
    pub kind: FurnitureModelKind,
    pub model_key: u16,
}

impl FurnitureModelLoadRequest {
    pub fn sgb_path(&self) -> String {
        furniture_sgb_path(self.kind, self.model_key)
    }
}

impl From<&FurnitureCatalogItem> for FurnitureModelLoadRequest {
    fn from(item: &FurnitureCatalogItem) -> Self {
        Self {
            item_id: item.id,
            item_name: item.name.clone(),
            kind: item.kind,
            model_key: item.model_key,
        }
    }
}

/// 递归提取一个 housing SGB 及其关联 SGB 引用的全部资源。`models` 按提取
/// 顺序去重，`scanned_sgbs` 记录实际读取的 SGB（含根），scanned set 防止
/// 关联 SGB 成环导致死循环。根 SGB 读不到时报错；关联 SGB 读不到时按上游
/// 语义（`FileExists` 检查）静默跳过。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct FurnitureSgbAssets {
    pub(super) models: Vec<String>,
    /// SGB 引用的其余文件（.mtrl/.tex 等），供材质候选按文件名匹配。
    pub(super) files: Vec<String>,
    pub(super) scanned_sgbs: Vec<String>,
}

pub(super) async fn collect_furniture_sgb_assets_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    root_sgb_path: &str,
) -> Result<FurnitureSgbAssets, String> {
    let mut assets = FurnitureSgbAssets::default();
    let mut scanned = HashSet::new();
    let mut pending = vec![root_sgb_path.to_string()];
    let mut is_root = true;
    while let Some(sgb_path) = pending.pop() {
        if !scanned.insert(sgb_path.clone()) {
            continue;
        }
        let bytes = match resource.read(&sgb_path).await {
            Ok(bytes) => bytes,
            Err(error) => {
                #[cfg(feature = "assembly-audit")]
                resource.assembly_choice("sgb", &sgb_path, None, None);
                if is_root {
                    return Err(format!("failed to read {sgb_path}: {error}"));
                }
                continue;
            }
        };
        is_root = false;
        #[cfg(feature = "assembly-audit")]
        resource.assembly_choice("sgb", &sgb_path, Some(&sgb_path), Some(0));
        let extracted = extract_sgb_asset_paths(&bytes);
        assets.scanned_sgbs.push(sgb_path);
        for model in extracted.models {
            push_unique_path(&mut assets.models, model);
        }
        for file in extracted.others {
            push_unique_path(&mut assets.files, file);
        }
        for related in extracted.related_sgbs.into_iter().rev() {
            pending.push(related);
        }
    }
    Ok(assets)
}

/// 家具模型加载：读 SGB → 递归收集全部 MDL → 逐个加载合并网格（首个 MDL
/// 失败报错，其余失败记为 Secondary 诊断，对齐武器 main/sub 处理）→ 材质优先
/// 按 SGB 引用文件列表匹配，缺失回退 MDL 目录推导 → 纹理走通用候选推导。

/// [`load_furniture_model_from_async_resource`] 的同步 Resource 版本，对齐
/// [`load_equipment_model_from_resource`](super::load_equipment_model_from_resource)。
pub fn load_furniture_model_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &FurnitureModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
    block_on_ready(load_furniture_model_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_furniture_model_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &FurnitureModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
    let sgb_path = request.sgb_path();
    let sgb_assets = collect_furniture_sgb_assets_from_async_resource(resource, &sgb_path)
        .await
        .map_err(|error| anyhow::anyhow!("failed to collect housing assets: {error}"))?;

    let mut load_diagnostics = Vec::new();
    let mut loaded_paths = sgb_assets.scanned_sgbs.clone();
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let staining = WeaponStainingTemplates::disabled([0, 0]);

    if sgb_assets.models.is_empty() {
        return Err(anyhow::anyhow!(
            "{} has no renderable model meshes (SGB {sgb_path} references no MDL)",
            request.item_name
        ));
    }
    let sgb_files: Rc<[String]> = sgb_assets.files.into();
    let mut is_primary = true;
    for model_path in &sgb_assets.models {
        let context = ModelPathContext::Furniture(FurnitureModelPathContext {
            model_key: request.model_key,
            model_path: model_path.clone(),
            sgb_files: sgb_files.clone(),
        });
        let result = load_model_meshes_from_async_resource(
            resource,
            context,
            &staining,
            &mut loaded_paths,
            &mut materials,
            &mut textures,
            &mut meshes,
            &mut color_table_sources,
        )
        .await;
        if is_primary {
            result.map_err(WeaponModelMeshLoadFailure::into_error)?;
            is_primary = false;
        } else if let Err(failure) = result {
            load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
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
        model_main: PackedModelId::from_raw(request.model_key as u64),
        model_sub: None,
        stain_ids: [0, 0],
        load_diagnostics,
        loaded_paths,
        bounds: calculate_model_bounds(&meshes),
        materials,
        textures,
        meshes,
    })
}
