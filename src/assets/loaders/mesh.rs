use super::material::{assign_model_materials_from_async_resource, push_loaded_path};
use super::staining::{LoadedMaterialColorTable, WeaponStainingTemplates};
use super::weapon::{WeaponModelMeshLoadFailure, model_load_candidate, resource_error_status};
use crate::assets::chara_assemble::{
    CharacterCustomize, CharacterPartKind, character_material_candidate_paths,
};
use crate::assets::chara_models::{PackedCharaModelId, chara_material_candidate_paths};
use crate::assets::furniture::furniture_material_candidate_paths;
use crate::assets::model::ModelBounds;
use crate::assets::model::{
    EquipmentSlotInfo, LoadedModel, ModelShapeTarget, ModelShapeVertexDelta, ModelSubmeshInfo,
    PackedEquipmentModelId, PackedModelId, ModelLoadCandidateStatus, ModelMaterial,
    ModelMesh, ModelTexture, ModelVertex,
    equipment_material_candidate_paths_with_version, equipment_model_candidate_paths,
    material_color, weapon_material_candidate_paths, weapon_model_candidate_paths,
};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use std::collections::HashMap;
use std::rc::Rc;

pub fn meshes_from_mdl_bytes(path: &str, bytes: &[u8]) -> anyhow::Result<Vec<ModelMesh>> {
    use anyhow::{Context, anyhow};

    let raw_meshes = crate::assets::mdl_geometry::extract_mdl_geometry(path, bytes)
        .with_context(|| format!("failed to extract raw geometry from {path}"))?;

    let mut meshes = Vec::new();
    let mut ranges = [None; 3];
    for mesh in raw_meshes {
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            continue;
        }

        let color = material_color(mesh.material_index);
        for range in mesh_index_ranges(mesh.indices.len(), &mesh.submeshes) {
            let raw_indices = &mesh.indices[range.start..range.end];
            let Some((vertices, indices, shape_targets)) = remap_mesh_vertices_with_shapes(
                &mesh.vertices,
                raw_indices,
                range.start,
                &mesh.shape_targets,
            ) else {
                continue;
            };
            let shape_influences = shape_targets
                .iter()
                .map(|target| target.shape.clone())
                .collect();
            ranges[usize::from(mesh.level)] = Some(if mesh.model_range.is_finite() { mesh.model_range } else { 0.0 });
            meshes.push(ModelMesh {
                lod: crate::assets::model::ModelMeshLod { level: mesh.level, ..Default::default() },
                path: mesh_path_with_submesh(path, mesh.mesh_index, range.submesh_index),
                part_index: mesh.mesh_index as u32,
                mesh_category: Some(mesh.category.clone()),
                submesh: range.submesh.clone(),
                shape_influences,
                shape_targets,
                material_index: mesh.material_index,
                material_slot: mesh.material_index as usize,
                material_name: mesh.material_name.clone(),
                color,
                bone_table: mesh.bone_table.clone(),
                vertices,
                indices,
            });
        }
    }

    for mesh in &mut meshes {
        mesh.lod.ranges = ranges;
    }
    (!meshes.is_empty())
        .then_some(meshes)
        .ok_or_else(|| anyhow!("model {path} contains no renderable meshes"))
        .with_context(|| format!("failed to extract render meshes from {path}"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct MeshIndexRange {
    pub(super) submesh_index: Option<usize>,
    pub(super) submesh: Option<ModelSubmeshInfo>,
    pub(super) start: usize,
    pub(super) end: usize,
}

fn mesh_index_ranges(
    index_count: usize,
    submeshes: &[crate::assets::mdl_geometry::MdlGeometrySubmesh],
) -> Vec<MeshIndexRange> {
    normalize_submesh_index_ranges(
        index_count,
        submeshes
            .iter()
            .enumerate()
            .map(|(submesh_index, submesh)| {
                (
                    submesh_index,
                    submesh.info.clone(),
                    submesh.index_offset as usize,
                    submesh.index_count as usize,
                )
            }),
    )
}

pub(super) fn normalize_submesh_index_ranges<I>(
    index_count: usize,
    submeshes: I,
) -> Vec<MeshIndexRange>
where
    I: IntoIterator<Item = (usize, ModelSubmeshInfo, usize, usize)>,
{
    let raw = submeshes
        .into_iter()
        .filter(|(_, _, _, count)| *count != 0)
        .collect::<Vec<_>>();
    if raw.is_empty() || index_count == 0 {
        return full_mesh_index_range(index_count);
    }

    let base_index_offset = raw[0].2;
    let mut ranges = Vec::new();
    for (submesh_index, submesh, index_offset, count) in raw {
        let direct_start = (index_offset
            .checked_add(count)
            .is_some_and(|end| end <= index_count))
        .then_some(index_offset);
        let relative_start = index_offset.checked_sub(base_index_offset).filter(|start| {
            start
                .checked_add(count)
                .is_some_and(|end| end <= index_count)
        });
        let Some(start) = direct_start.or(relative_start) else {
            continue;
        };
        ranges.push(MeshIndexRange {
            submesh_index: Some(submesh_index),
            submesh: Some(submesh),
            start,
            end: start + count,
        });
    }

    if ranges.is_empty() {
        return full_mesh_index_range(index_count);
    }
    if ranges.len() == 1 && ranges[0].start == 0 && ranges[0].end == index_count {
        ranges[0].submesh_index = None;
    }
    ranges
}

fn full_mesh_index_range(index_count: usize) -> Vec<MeshIndexRange> {
    if index_count == 0 {
        Vec::new()
    } else {
        vec![MeshIndexRange {
            submesh_index: None,
            submesh: None,
            start: 0,
            end: index_count,
        }]
    }
}

fn mesh_path_with_submesh(path: &str, part_index: usize, submesh_index: Option<usize>) -> String {
    match submesh_index {
        Some(submesh_index) => format!("{path}#part-{part_index}-submesh-{submesh_index}"),
        None => path.to_string(),
    }
}

#[cfg(test)]
pub(super) fn remap_mesh_vertices(
    vertices: &[ModelVertex],
    indices: &[u16],
) -> Option<(Vec<ModelVertex>, Vec<u32>)> {
    let (vertices, indices, _) = remap_mesh_vertices_with_shapes(vertices, indices, 0, &[])?;
    Some((vertices, indices))
}

pub(super) fn remap_mesh_vertices_with_shapes(
    vertices: &[ModelVertex],
    indices: &[u16],
    index_position_offset: usize,
    shape_targets: &[crate::assets::mdl_geometry::MdlGeometryShapeTarget],
) -> Option<(Vec<ModelVertex>, Vec<u32>, Vec<ModelShapeTarget>)> {
    if indices.len() % 3 != 0 {
        return None;
    }

    let mut remapped_vertices = Vec::new();
    let mut remap = HashMap::<(u16, Vec<(usize, usize)>), u32>::new();
    let mut remapped_indices = Vec::with_capacity(indices.len());
    let mut replacements_by_position = HashMap::<usize, Vec<(usize, usize)>>::new();
    for (target_index, target) in shape_targets.iter().enumerate() {
        for replacement in &target.replacements {
            if replacement.replacing_vertex_index >= vertices.len() {
                continue;
            }
            replacements_by_position
                .entry(replacement.base_indices_index)
                .or_default()
                .push((target_index, replacement.replacing_vertex_index));
        }
    }
    for replacements in replacements_by_position.values_mut() {
        replacements.sort_unstable();
        replacements.dedup_by_key(|(target_index, _)| *target_index);
    }
    let mut target_deltas = vec![Vec::new(); shape_targets.len()];

    for (local_position, index) in indices.iter().copied().enumerate() {
        let source_vertex = *vertices.get(usize::from(index))?;
        let replacements = replacements_by_position
            .get(&index_position_offset.saturating_add(local_position))
            .cloned()
            .unwrap_or_default();
        let key = (index, replacements.clone());
        let remapped_index = if let Some(remapped_index) = remap.get(&key) {
            *remapped_index
        } else {
            let remapped_index = remapped_vertices.len() as u32;
            remapped_vertices.push(source_vertex);
            for (target_index, replacing_vertex_index) in &replacements {
                let replacement = vertices[*replacing_vertex_index];
                target_deltas[*target_index].push(ModelShapeVertexDelta {
                    vertex_index: remapped_index,
                    position: subtract_vec3(replacement.position, source_vertex.position),
                    normal: subtract_vec3(replacement.normal, source_vertex.normal),
                });
            }
            remap.insert(key, remapped_index);
            remapped_index
        };
        remapped_indices.push(remapped_index);
    }

    let shape_targets = shape_targets
        .iter()
        .zip(target_deltas)
        .filter_map(|(target, vertex_deltas)| {
            (!vertex_deltas.is_empty()).then(|| ModelShapeTarget {
                shape: target.info.clone(),
                vertex_deltas,
            })
        })
        .collect();

    Some((remapped_vertices, remapped_indices, shape_targets))
}

fn subtract_vec3(left: [f32; 3], right: [f32; 3]) -> [f32; 3] {
    [left[0] - right[0], left[1] - right[1], left[2] - right[2]]
}

/// 模型/材质候选路径的来源：武器按 [`PackedModelId`]，装备按套装、槽位与
/// race，家具按 SGB 给出的精确 MDL 路径（材质优先匹配 SGB 引用文件列表），
/// 宠物/坐骑按 ModelChara 三元组（demihuman 多 MDL 由加载方逐槽位探测），
/// 角色拼装按部件类别 + 捏脸数据（human 域材质特例）。
/// 五条加载链共用同一套 MDL/MTRL 读取与染色逻辑，仅在路径候选上分叉。
#[derive(Clone, Debug)]
pub(super) enum ModelPathContext {
    Exact(String, HashMap<String, String>, u16),
    Weapon(PackedModelId),
    Equipment(EquipmentModelPathContext),
    Furniture(FurnitureModelPathContext),
    Chara(CharaModelPathContext),
    Character(CharacterModelPathContext),
}

#[derive(Clone, Copy, Debug)]
pub(super) struct EquipmentModelPathContext {
    pub(super) model: PackedEquipmentModelId,
    pub(super) slot: EquipmentSlotInfo,
    pub(super) race_id: u16,
    pub(super) imc_entry: Option<crate::assets::ImcEntry>,
    /// 单件预览剔除内嵌角色肤质占位网格，避免下载整套人体皮肤材质与数组贴图。
    pub(super) strip_embedded_human_skin: bool,
}

fn strip_embedded_human_skin_meshes(meshes: &mut Vec<ModelMesh>) {
    let is_skin = |material_name: &str| {
        let normalized = crate::assets::model::normalize_resource_path(material_name);
        let file = normalized.rsplit('/').next().unwrap_or(normalized.as_str());
        crate::assets::model::human_body_ids_from_material_file(file).is_some()
    };
    if meshes.iter().any(|mesh| !is_skin(&mesh.material_name)) {
        meshes.retain(|mesh| !is_skin(&mesh.material_name));
    }
}

/// 家具路径上下文：SGB 给出的精确 MDL 路径 + 同一家具全部 SGB 引用文件
/// （.mtrl/.tex 等），材质候选先按文件名匹配后者，缺失再按 MDL 目录推导。
#[derive(Clone, Debug)]
pub(super) struct FurnitureModelPathContext {
    pub(super) model_key: u16,
    pub(super) model_path: String,
    pub(super) sgb_files: Rc<[String]>,
}

/// 宠物/坐骑路径上下文：单个精确 MDL 路径（monster 唯一，demihuman 每槽位
/// 一个，由加载方循环探测合并）+ ModelChara 三元组（材质版本回退与诊断用）。
#[derive(Clone, Debug)]
pub(super) struct CharaModelPathContext {
    pub(super) model: PackedCharaModelId,
    pub(super) model_path: String,
}

/// 角色拼装路径上下文：单个部件的全部模型候选（首选 + 备选，共享发型）+
/// 部件类别与捏脸数据（材质候选的 human 域特例由 `chara_assemble` 按部件类别
/// 处理）。材质候选按实际命中的模型路径推导。
#[derive(Clone, Debug)]
pub(super) struct CharacterModelPathContext {
    pub(super) customize: CharacterCustomize,
    pub(super) part: CharacterPartKind,
    pub(super) model_candidates: Vec<String>,
}

impl ModelPathContext {
    pub(super) fn model_candidate_paths(&self) -> Vec<String> {
        match self {
            Self::Exact(path, ..) => vec![path.clone()],
            Self::Weapon(model) => weapon_model_candidate_paths(*model),
            Self::Equipment(context) => {
                equipment_model_candidate_paths(context.model, context.slot, context.race_id)
            }
            Self::Furniture(context) => vec![context.model_path.clone()],
            Self::Chara(context) => vec![context.model_path.clone()],
            Self::Character(context) => context.model_candidates.clone(),
        }
    }

    /// The loaded MDL identifies the body (including fallback bodies) or the
    /// equipment slot. Main and secondary weapons each carry their own subset.
    fn imc_selection(&self, path: &str) -> Option<(String, u16, usize)> {
        let (root, file) = path.rsplit_once("/model/")?;
        let object = root.rsplit('/').next()?;
        let slot =
            || crate::assets::imc_slot_offset(file.strip_suffix(".mdl")?.rsplit('_').next()?);
        match self {
            Self::Weapon(model) if root.starts_with("chara/weapon/") => {
                let body = object.strip_prefix('b')?.parse().ok()?;
                Some((
                    crate::assets::weapon_imc_path(model.model_id, body),
                    model.variant_id,
                    0,
                ))
            }
            Self::Weapon(model) => Some((format!("{root}/{object}.imc"), model.body_id, slot()?)),
            Self::Chara(ctx) => {
                let part = match ctx.model.chara_type {
                    crate::assets::CharaModelType::Monster => 0,
                    crate::assets::CharaModelType::Demihuman => slot()?,
                };
                Some((format!("{root}/{object}.imc"), ctx.model.variant_id, part))
            }
            _ => None,
        }
    }

    async fn load_imc_entry<R: AsyncResource + ?Sized>(
        &self,
        resource: &R,
        model_path: &str,
        loaded_paths: &mut Vec<String>,
    ) -> Result<Option<crate::assets::ImcEntry>, crate::assets::ModelLoadCandidateDiagnostic> {
        if let Self::Equipment(context) = self {
            return Ok(context.imc_entry);
        }
        let Some((path, subset, part)) = self.imc_selection(model_path) else {
            return Ok(None);
        };
        let bytes = match resource.read(&path).await {
            Ok(bytes) => bytes,
            Err(crate::assets::ResourceError::FileNotFound { .. }) => return Ok(None),
            Err(error) => {
                return Err(model_load_candidate(
                    path,
                    resource_error_status(&error),
                    error.to_string(),
                ));
            }
        };
        let imc = crate::assets::ImcFile::parse(&bytes).map_err(|error| {
            model_load_candidate(
                path.clone(),
                ModelLoadCandidateStatus::ParseError,
                error.to_string(),
            )
        })?;
        push_loaded_path(loaded_paths, path);
        Ok(imc.entry(subset, part).copied())
    }

    pub(super) fn material_candidate_paths(
        &self,
        model_path: &str,
        material_name: &str,
        material_version: Option<u16>,
    ) -> Vec<String> {
        match self {
            Self::Exact(_, paths, variant) => {
                let name = material_name.trim_start_matches('/');
                if let Some(path) = paths.get(material_name).or_else(|| paths.get(name)) {
                    return vec![path.clone()];
                }
                if name.starts_with("bg/") || name.starts_with("bgcommon/") {
                    return vec![name.to_owned()];
                }
                let dir = model_path.split("/model/").next().unwrap_or("");
                vec![
                    format!("{dir}/material/v{variant:04}/{name}"),
                    format!("{dir}/material/{name}"),
                ]
            }
            Self::Weapon(model) => {
                if model_path.starts_with("chara/equipment/") {
                    equipment_material_candidate_paths_with_version(
                        PackedEquipmentModelId::from_raw(model.raw),
                        model_path,
                        material_name,
                        material_version,
                    )
                } else {
                    weapon_material_candidate_paths(
                        *model,
                        model_path,
                        material_name,
                        material_version,
                    )
                }
            }
            Self::Equipment(context) => {
                let paths = equipment_material_candidate_paths_with_version(
                    context.model,
                    model_path,
                    material_name,
                    material_version,
                );
                if !context.strip_embedded_human_skin {
                    let name = crate::assets::model::normalize_resource_path(material_name);
                    let file = name.rsplit('/').next().unwrap_or(&name);
                    if let Some(mut wearer) = crate::assets::chara_assemble::wearer_body_material_paths(
                        file, context.race_id,
                    ) {
                        for path in paths {
                            if !wearer.contains(&path) {
                                wearer.push(path);
                            }
                        }
                        return wearer;
                    }
                }
                paths
            }
            Self::Furniture(context) => {
                furniture_material_candidate_paths(model_path, material_name, &context.sgb_files)
            }
            Self::Chara(context) => chara_material_candidate_paths(
                context.model,
                model_path,
                material_name,
                material_version,
            ),
            Self::Character(context) => character_material_candidate_paths(
                &context.customize,
                context.part,
                model_path,
                material_name,
            ),
        }
    }

    /// 诊断信息用的模型标识；装备的 raw 原样保留（字段按武器语义解读），
    /// 家具打包 housing ModelKey（model_id = ModelKey，其余段为 0），宠物/坐骑
    /// 打包 ModelChara 三元组（model/base/variant 对应武器三段布局），角色拼装
    /// 打包 race code（c 编码）。
    pub(super) fn diagnostic_model(&self) -> PackedModelId {
        match self {
            Self::Exact(..) => PackedModelId::from_raw(0),
            Self::Weapon(model) => *model,
            Self::Equipment(context) => PackedModelId::from_raw(context.model.raw),
            Self::Furniture(context) => PackedModelId::from_raw(context.model_key as u64),
            Self::Chara(context) => chara_diagnostic_model(context.model),
            Self::Character(context) => {
                PackedModelId::from_raw(u64::from(context.customize.race_code()))
            }
        }
    }
}

/// 宠物/坐骑模型标识打包成武器三段布局的 raw（model | base<<16 | variant<<32）。
pub(super) fn chara_diagnostic_model(model: PackedCharaModelId) -> PackedModelId {
    PackedModelId::from_raw(
        u64::from(model.model_id)
            | (u64::from(model.base_id) << 16)
            | (u64::from(model.variant_id) << 32),
    )
}

pub fn load_exact_model<R: crate::assets::resource::Resource>(
    resource: &mut R,
    path: String,
    materials: HashMap<String, String>,
    variant: u16,
) -> anyhow::Result<LoadedModel> {
    block_on_ready(load_exact_model_from_async_resource(
        &SyncResource::new(resource),
        path,
        materials,
        variant,
    ))
}

pub async fn load_exact_model_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    path: String,
    materials: HashMap<String, String>,
    variant: u16,
) -> anyhow::Result<LoadedModel> {
    let mut model = LoadedModel {
        item_id: 0,
        item_name: path.clone(),
        model_main: PackedModelId::from_raw(0),
        model_sub: None,
        stain_ids: [0; 2],
        load_diagnostics: vec![],
        loaded_paths: vec![],
        bounds: ModelBounds {
            center: [0.; 3],
            min: [0.; 3],
            max: [0.; 3],
            radius: 1.,
        },
        materials: vec![],
        textures: vec![],
        meshes: vec![],
    };
    load_model_meshes_from_async_resource(
        resource,
        ModelPathContext::Exact(path, materials, variant),
        &WeaponStainingTemplates::disabled([0, 0]),
        &mut model.loaded_paths,
        &mut model.materials,
        &mut model.textures,
        &mut model.meshes,
        &mut HashMap::new(),
    )
    .await
    .map_err(WeaponModelMeshLoadFailure::into_error)?;
    super::texture::attach_shared_material_arrays_from_async_resource(
        resource,
        &mut model.materials,
        &mut model.textures,
        &mut model.loaded_paths,
    )
    .await;
    Ok(model)
}

pub(super) async fn load_model_meshes_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    paths: ModelPathContext,
    staining: &WeaponStainingTemplates,
    loaded_paths: &mut Vec<String>,
    materials: &mut Vec<ModelMaterial>,
    textures: &mut Vec<ModelTexture>,
    meshes: &mut Vec<ModelMesh>,
    color_table_sources: &mut HashMap<u16, LoadedMaterialColorTable>,
) -> Result<(), WeaponModelMeshLoadFailure> {
    use anyhow::Context;

    let mut candidates = Vec::new();
    let paths_to_try = paths.model_candidate_paths();
    #[cfg(feature = "assembly-audit")]
    let first = paths_to_try.first().cloned().unwrap_or_default();
    for (_index, path) in paths_to_try.into_iter().enumerate() {
        if matches!(paths, ModelPathContext::Equipment(_) | ModelPathContext::Character(_)) {
            match super::race_deform::eqdp_model(resource, &path).await {
                Ok(Some(false)) => {
                    candidates.push(model_load_candidate(path, ModelLoadCandidateStatus::Missing, "EQDP slot has no model"));
                    continue;
                }
                Err(error) => {
                    candidates.push(model_load_candidate(path, ModelLoadCandidateStatus::ReadError, error.to_string()));
                    break;
                }
                _ => {}
            }
        }
        let bytes = match resource.read(&path).await {
            Ok(bytes) => bytes,
            Err(error @ crate::assets::resource::ResourceError::FileNotFound { .. }) => {
                candidates.push(model_load_candidate(
                    path,
                    resource_error_status(&error),
                    error.to_string(),
                ));
                continue;
            }
            Err(error) => {
                candidates.push(model_load_candidate(
                    path,
                    resource_error_status(&error),
                    error.to_string(),
                ));
                break;
            }
        };

        let mut path_meshes = match meshes_from_mdl_bytes(&path, &bytes)
            .with_context(|| format!("failed to load render meshes from {path}"))
        {
            Ok(path_meshes) => path_meshes,
            Err(error) => {
                #[cfg(feature = "assembly-audit")]
                resource.assembly_choice("mdl-parse", &path, None, None);
                candidates.push(model_load_candidate(
                    path,
                    ModelLoadCandidateStatus::ParseError,
                    format!("{error:#}"),
                ));
                return Err(WeaponModelMeshLoadFailure::new(
                    paths.diagnostic_model(),
                    candidates,
                ));
            }
        };
        if matches!(&paths, ModelPathContext::Equipment(ctx) if ctx.strip_embedded_human_skin) {
            strip_embedded_human_skin_meshes(&mut path_meshes);
        }
        #[cfg(feature = "assembly-audit")]
        resource.assembly_choice("mdl", &first, Some(&path), Some(_index));
        let imc_entry = paths.load_imc_entry(resource, &path, loaded_paths).await.map_err(|error| {
            candidates.push(error);
            WeaponModelMeshLoadFailure::new(paths.diagnostic_model(), candidates)
        })?;
        push_loaded_path(loaded_paths, path.clone());
        if let Some(entry) = imc_entry {
            for submesh in path_meshes.iter_mut().filter_map(|mesh| mesh.submesh.as_mut()) {
                submesh.imc_attribute_mask = Some(entry.attribute_mask());
            }
        }
        assign_model_materials_from_async_resource(
            resource,
            paths,
            imc_entry.map(|entry| u16::from(entry.material_set)),
            &path,
            staining,
            &mut path_meshes,
            materials,
            textures,
            loaded_paths,
            color_table_sources,
        )
        .await;
        meshes.append(&mut path_meshes);
        return Ok(());
    }

    #[cfg(feature = "assembly-audit")]
    resource.assembly_choice("mdl", &first, None, None);
    Err(WeaponModelMeshLoadFailure::new(
        paths.diagnostic_model(),
        candidates,
    ))
}
