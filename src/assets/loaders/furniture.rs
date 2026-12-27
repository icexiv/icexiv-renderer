use super::material::push_unique_path;
use super::mesh::{
    FurnitureModelPathContext, ModelPathContext, load_model_meshes_from_async_resource,
};
use super::model_load::ModelMeshLoadFailure;
use super::staining::StainingTemplates;
use super::texture::attach_shared_material_arrays_from_async_resource;
use crate::assets::furniture::{
    FurnitureCatalogItem, FurnitureModelKind, FurnitureSgbModelInstance, FurnitureSgbVfxInstance,
    furniture_sgb_path, normalize_furniture_resource_path, sgb_instance_matrix,
};
use crate::assets::model::{
    LoadedModel, ModelLoadRole, ModelMesh, PackedModelId, calculate_model_bounds,
};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use glam::{Mat3, Mat4, Vec3};
use icexiv_data::sgb::{Asset, Sgb};
use std::collections::HashMap;
use std::rc::Rc;

const MAX_SGB_NESTING_DEPTH: usize = 64;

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

/// 递归提取一个 housing SGB 及其关联 SharedGroup 引用的全部资源与复合变换。
/// - `models` 按首次提取顺序去重，保留唯一 MDL 路径列表；
/// - `model_instances` 保留每个 BG 实例的复合 `Mat4`（同路径不同变换会全部保留，
///   仅对路径与变换完全一致的重复项去重）；
/// - `vfx_instances` 保留每个 `Asset::Vfx` 实例的复合 `local_transform` 与完整元数据；
/// - `scanned_sgbs` 记录实际读取的唯一 SGB（含根），`ancestors` 栈防止成环死循环。
///
/// 根 SGB 读不到时报错；关联 SGB 读不到时按上游语义静默跳过。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FurnitureSgbAssets {
    pub(crate) models: Vec<String>,
    pub(crate) model_instances: Vec<FurnitureSgbModelInstance>,
    pub(crate) vfx_instances: Vec<FurnitureSgbVfxInstance>,
    /// SGB 引用的其余文件（.mtrl/.tex 等），供材质候选按文件名匹配。
    pub(crate) files: Vec<String>,
    pub(crate) scanned_sgbs: Vec<String>,
}

fn mat4_approx_eq(a: Mat4, b: Mat4) -> bool {
    a.abs_diff_eq(b, 1e-6)
}

pub(crate) async fn collect_furniture_sgb_assets_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    root_sgb_path: &str,
) -> Result<FurnitureSgbAssets, String> {
    struct Collector<'a, R: ?Sized> {
        resource: &'a R,
        cache: HashMap<String, Option<Vec<u8>>>,
        ancestors: Vec<String>,
        assets: FurnitureSgbAssets,
    }

    impl<R: AsyncResource + ?Sized> Collector<'_, R> {
        async fn visit(
            &mut self,
            sgb_path: &str,
            parent_transform: Mat4,
            is_root: bool,
        ) -> Result<(), String> {
            if self.ancestors.len() >= MAX_SGB_NESTING_DEPTH
                || self.ancestors.iter().any(|existing| existing == sgb_path)
            {
                return Ok(());
            }
            let bytes = if let Some(cached) = self.cache.get(sgb_path) {
                match cached {
                    Some(bytes) => bytes.clone(),
                    None => return Ok(()),
                }
            } else {
                match self.resource.read(sgb_path).await {
                    Ok(bytes) => {
                        #[cfg(feature = "assembly-audit")]
                        self.resource
                            .assembly_choice("sgb", sgb_path, Some(sgb_path), Some(0));
                        self.assets.scanned_sgbs.push(sgb_path.to_owned());
                        self.cache
                            .insert(sgb_path.to_owned(), Some(bytes.clone()));
                        bytes
                    }
                    Err(error) => {
                        #[cfg(feature = "assembly-audit")]
                        self.resource.assembly_choice("sgb", sgb_path, None, None);
                        self.cache.insert(sgb_path.to_owned(), None);
                        if is_root {
                            return Err(format!("failed to read {sgb_path}: {error}"));
                        }
                        return Ok(());
                    }
                }
            };

            let Ok(sgb) = Sgb::parse(&bytes) else {
                return Ok(());
            };

            self.ancestors.push(sgb_path.to_owned());
            for instance in sgb
                .group
                .layers
                .iter()
                .flat_map(|layer| &layer.instances)
            {
                let world = parent_transform * sgb_instance_matrix(instance.transform);
                match instance.asset {
                    Asset::Background {
                        model_path,
                        collision_path,
                    } => {
                        let model = normalize_furniture_resource_path(
                            &String::from_utf8_lossy(model_path),
                        );
                        if !model.is_empty() {
                            push_unique_path(&mut self.assets.models, model.clone());
                            let already_placed = self.assets.model_instances.iter().any(|item| {
                                item.path == model && mat4_approx_eq(item.transform, world)
                            });
                            if !already_placed {
                                self.assets.model_instances.push(FurnitureSgbModelInstance {
                                    path: model,
                                    transform: world,
                                });
                            }
                        }
                        let collision = normalize_furniture_resource_path(
                            &String::from_utf8_lossy(collision_path),
                        );
                        if !collision.is_empty() && collision.contains('.') {
                            push_unique_path(&mut self.assets.files, collision);
                        }
                    }
                    Asset::Vfx {
                        path,
                        soft_particle_fade_range,
                        color,
                        is_auto_play,
                        is_no_far_clip,
                        fade_near_start,
                        fade_near_end,
                        fade_far_start,
                        fade_far_end,
                        z_correct,
                        speed,
                    } => {
                        let vfx_path =
                            normalize_furniture_resource_path(&String::from_utf8_lossy(path));
                        if !vfx_path.is_empty() {
                            self.assets.vfx_instances.push(FurnitureSgbVfxInstance {
                                path: vfx_path,
                                local_transform: world,
                                soft_particle_fade_range,
                                color,
                                is_auto_play,
                                is_no_far_clip,
                                fade_near_start,
                                fade_near_end,
                                fade_far_start,
                                fade_far_end,
                                z_correct,
                                speed,
                            });
                        }
                    }
                    Asset::SharedGroup { path } => {
                        let related =
                            normalize_furniture_resource_path(&String::from_utf8_lossy(path));
                        if !related.is_empty() {
                            Box::pin(self.visit(&related, world, false)).await?;
                        }
                    }
                    Asset::Other(_) => {}
                }
            }
            self.ancestors.pop();
            Ok(())
        }
    }

    let mut collector = Collector {
        resource,
        cache: HashMap::new(),
        ancestors: Vec::new(),
        assets: FurnitureSgbAssets::default(),
    };
    collector.visit(root_sgb_path, Mat4::IDENTITY, true).await?;
    Ok(collector.assets)
}

fn transform_unit_direction(matrix: Mat3, direction: [f32; 3]) -> [f32; 3] {
    let transformed = matrix * Vec3::from_array(direction);
    let len_sq = transformed.length_squared();
    if len_sq > 1e-12 && len_sq.is_finite() {
        (transformed / len_sq.sqrt()).to_array()
    } else {
        direction
    }
}

/// 将复合后的 SGB 变换应用到家具子模型网格（顶点位置、法线/副法线、形变目标，
/// 以及负行列式镜像变换下的绕序与副切线手性翻转）。
pub(crate) fn transform_furniture_mesh(mesh: &mut ModelMesh, transform: Mat4) {
    if transform.abs_diff_eq(Mat4::IDENTITY, 1e-7) {
        return;
    }
    let linear = Mat3::from_mat4(transform);
    let det = linear.determinant();
    let mirrored = det.is_sign_negative();
    let normal_matrix = if det.abs() > 1e-12 {
        linear.inverse().transpose()
    } else {
        linear
    };
    for vertex in &mut mesh.vertices {
        vertex.position = transform
            .transform_point3(Vec3::from_array(vertex.position))
            .to_array();
        vertex.normal = transform_unit_direction(normal_matrix, vertex.normal);
        if let Some(normal1) = vertex.normal1 {
            vertex.normal1 = Some(transform_unit_direction(normal_matrix, normal1));
        }
        let bitangent_xyz = transform_unit_direction(
            linear,
            [
                vertex.bitangent[0],
                vertex.bitangent[1],
                vertex.bitangent[2],
            ],
        );
        let bitangent_sign = if mirrored {
            -vertex.bitangent[3]
        } else {
            vertex.bitangent[3]
        };
        vertex.bitangent = [
            bitangent_xyz[0],
            bitangent_xyz[1],
            bitangent_xyz[2],
            bitangent_sign,
        ];
        if let Some(bitangent1) = vertex.bitangent1 {
            let b1_xyz = transform_unit_direction(
                linear,
                [bitangent1[0], bitangent1[1], bitangent1[2]],
            );
            let b1_sign = if mirrored {
                -bitangent1[3]
            } else {
                bitangent1[3]
            };
            vertex.bitangent1 = Some([b1_xyz[0], b1_xyz[1], b1_xyz[2], b1_sign]);
        }
    }
    for target in &mut mesh.shape_targets {
        for delta in &mut target.vertex_deltas {
            delta.position = (linear * Vec3::from_array(delta.position)).to_array();
            delta.normal = (normal_matrix * Vec3::from_array(delta.normal)).to_array();
        }
    }
    if mirrored {
        for triangle in mesh.indices.as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
    }
}

// 家具模型加载：读 SGB → 递归收集全部 MDL 实例及其复合变换 → 逐个唯一 MDL 加载网格并缓存
// （首个 MDL 失败报错，其余失败记为 Secondary 诊断，对齐武器 main/sub 处理）→ 按每个
// SGB 实例的复合 `Mat4` 变换并合并网格 → 材质优先按 SGB 引用文件列表匹配，缺失回退 MDL
// 目录推导 → 纹理走通用候选推导。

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
    let (model, _) =
        load_furniture_model_with_sgb_from_async_resource(resource, request).await?;
    Ok(model)
}

pub(crate) async fn load_furniture_model_with_sgb_from_async_resource<
    R: AsyncResource + ?Sized,
>(
    resource: &R,
    request: &FurnitureModelLoadRequest,
) -> anyhow::Result<(LoadedModel, FurnitureSgbAssets)> {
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
    let staining = StainingTemplates::disabled([0, 0]);

    if sgb_assets.model_instances.is_empty() {
        return Err(anyhow::anyhow!(
            "{} has no renderable model meshes (SGB {sgb_path} references no MDL)",
            request.item_name
        ));
    }
    let sgb_files: Rc<[String]> = sgb_assets.files.clone().into();
    let mut base_meshes_by_path: HashMap<String, Option<Vec<ModelMesh>>> = HashMap::new();
    let mut is_primary = true;
    for instance in &sgb_assets.model_instances {
        if !base_meshes_by_path.contains_key(&instance.path) {
            let context = ModelPathContext::Furniture(FurnitureModelPathContext {
                model_key: request.model_key,
                model_path: instance.path.clone(),
                sgb_files: sgb_files.clone(),
            });
            let mut path_meshes = Vec::new();
            let result = load_model_meshes_from_async_resource(
                resource,
                context,
                &staining,
                &mut loaded_paths,
                &mut materials,
                &mut textures,
                &mut path_meshes,
                &mut color_table_sources,
            )
            .await;
            if is_primary {
                result.map_err(ModelMeshLoadFailure::into_error)?;
                is_primary = false;
                base_meshes_by_path.insert(instance.path.clone(), Some(path_meshes));
            } else {
                match result {
                    Ok(()) => {
                        base_meshes_by_path.insert(instance.path.clone(), Some(path_meshes));
                    }
                    Err(failure) => {
                        load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
                        base_meshes_by_path.insert(instance.path.clone(), None);
                    }
                }
            }
        }
        if let Some(Some(base_meshes)) = base_meshes_by_path.get(&instance.path) {
            let mut placed = base_meshes.clone();
            for mesh in &mut placed {
                transform_furniture_mesh(mesh, instance.transform);
            }
            meshes.append(&mut placed);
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

    let model = LoadedModel {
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
    };
    Ok((model, sgb_assets))
}
