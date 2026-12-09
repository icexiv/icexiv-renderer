use super::batch::ReadLayer;
use super::material::push_loaded_path;
use super::mesh::{
    CharaModelPathContext, CharacterModelPathContext, ModelPathContext, chara_diagnostic_model,
    load_model_meshes_from_async_resource,
};
use super::staining::WeaponStainingTemplates;
use super::texture::attach_shared_material_arrays_from_async_resource;
use super::weapon::WeaponModelMeshLoadFailure;
#[cfg(not(target_arch = "wasm32"))]
use super::weapon::normalize_game_dir;
use crate::assets::chara_assemble::{
    CharacterCustomize, CharacterPartKind, character_part_paths, close_bare_limb_junctions,
    face_paint_decal_texture_candidates, race_code_from_character_model_path,
    snap_bare_hand_cuff_to_forearm,
};
use crate::assets::chara_models::{
    CharaCatalogItem, CharaModelKind, PackedCharaModelId, chara_model_candidate_paths,
};
use crate::assets::character_make::CharacterAppearanceColors;
use crate::assets::model::{
    LoadedModel, MaterialShaderFamily, ModelMaterialCharacterColors, ModelTextureTexelLayout,
    PackedModelId, ModelLoadCandidateStatus, ModelLoadRole, ModelMaterial,
    ModelTexture, ModelTextureKind, calculate_model_bounds, material_shader_family,
};
use crate::assets::racial_scaling::{BodyScaling, HUMAN_CMP_PATH, RacialScalingTable};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use crate::assets::skeleton::{
    ModelSkeleton, RaceDeform, bake_mesh_deform, character_skeleton_path,
    load_skeleton_from_sklb_bytes, skeleton_path_for_chara_model,
};
use std::collections::HashMap;

/// 宠物/坐骑模型加载请求。`model` 是 ModelChara 三元组（目录条目直接携带），
/// `kind` 仅用于展示与诊断；monster 单 MDL 必须读到，demihuman 逐槽位探测
/// 合并所有存在的 MDL。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CharaModelLoadRequest {
    pub item_id: u32,
    pub item_name: String,
    pub kind: CharaModelKind,
    pub model: PackedCharaModelId,
}

impl From<&CharaCatalogItem> for CharaModelLoadRequest {
    fn from(item: &CharaCatalogItem) -> Self {
        Self {
            item_id: item.id,
            item_name: item.name.clone(),
            kind: item.kind,
            model: item.model,
        }
    }
}

/// demihuman 槽位探测时的“文件不存在”失败：全部候选都是读不到（Missing/
/// ReadError），与 MDL 存在但解析失败（ParseError，记诊断）区分。
pub(super) fn chara_probe_failure_is_absent(failure: &WeaponModelMeshLoadFailure) -> bool {
    failure.candidates.iter().all(|candidate| {
        candidate.path.ends_with(".mdl")
            && matches!(candidate.status, ModelLoadCandidateStatus::Missing | ModelLoadCandidateStatus::ReadError)
    })
}

/// 宠物/坐骑模型加载：monster 单 MDL 必须成功；demihuman 按槽位候选逐个
/// 探测，读不到的槽位静默跳过，解析失败记 Secondary 诊断，全部槽位 MDL
/// 合并网格；材质版本和部件掩码取自各槽位所选 IMC 条目。

/// [`load_chara_model_from_async_resource`] 的同步 Resource 版本，对齐
/// [`load_furniture_model_from_resource`](super::load_furniture_model_from_resource)。
pub fn load_chara_model_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &CharaModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
    block_on_ready(load_chara_model_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_chara_model_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &CharaModelLoadRequest,
) -> anyhow::Result<LoadedModel> {
    load_chara_model_with_skeleton_from_async_resource(resource, request)
        .await
        .map(|(data, _skeleton)| data)
}

/// [`load_chara_model_from_resource`] 的骨架并行版：加载模型后顺手读取对应
/// sklb（monster/demihuman 按模型 id 推导路径）构建 rest pose 骨架一并返回。
/// sklb 缺失或解析失败返回 `None` 并输出诊断，不视为加载错误（静态预览可降级
/// 为非蒙皮渲染）。骨架不进 serde/IndexedDB，仅随本次加载内存存活。
pub fn load_chara_model_with_skeleton_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &CharaModelLoadRequest,
) -> anyhow::Result<(LoadedModel, Option<ModelSkeleton>)> {
    block_on_ready(load_chara_model_with_skeleton_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_chara_model_with_skeleton_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &CharaModelLoadRequest,
) -> anyhow::Result<(LoadedModel, Option<ModelSkeleton>)> {
    let mut load_diagnostics = Vec::new();
    let mut loaded_paths = Vec::new();
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let staining = WeaponStainingTemplates::disabled([0, 0]);

    let model_paths = chara_model_candidate_paths(request.model);
    let single_model = model_paths.len() == 1;
    for model_path in &model_paths {
        let context = ModelPathContext::Chara(CharaModelPathContext {
            model: request.model,
            model_path: model_path.clone(),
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
        match (single_model, result) {
            (true, Err(failure)) => return Err(failure.into_error()),
            (false, Err(failure)) => {
                if !chara_probe_failure_is_absent(&failure) {
                    load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
                }
            }
            (_, Ok(())) => {}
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

    let skeleton = load_optional_skeleton_from_async_resource(
        resource,
        &skeleton_path_for_chara_model(request.model),
        &request.item_name,
    )
    .await;

    Ok((
        LoadedModel {
            item_id: request.item_id,
            item_name: request.item_name.clone(),
            model_main: chara_diagnostic_model(request.model),
            model_sub: None,
            stain_ids: [0, 0],
            load_diagnostics,
            loaded_paths,
            bounds: calculate_model_bounds(&meshes),
            materials,
            textures,
            meshes,
        },
        skeleton,
    ))
}

/// 读取 sklb 并解析为 rest pose 骨架；文件缺失/解析失败输出诊断并返回 None。
/// 受检 havok 解析的错误已在 `load_skeleton_from_sklb_bytes` 内转为 Err。
pub(super) async fn load_optional_skeleton_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    path: &str,
    owner: &str,
) -> Option<ModelSkeleton> {
    let bytes = match resource.read(path).await {
        Ok(bytes) => bytes,
        Err(error) => {
            eprintln!("skeleton unavailable for {owner}: {path}: {error}");
            return None;
        }
    };
    match load_skeleton_from_sklb_bytes(&bytes) {
        Ok(skeleton) => Some(skeleton),
        Err(error) => {
            eprintln!("skeleton unavailable for {owner}: {path}: {error}");
            None
        }
    }
}

/// 由 human.cmp 尾部缩放参数表换算捏脸字节对应的体型缩放（RGSP）。表缺失/
/// 解析失败返回 None（回退恒等，与无缩放一致）；恒等缩放同样返回 None
/// （调用方不附着，骨架保持 body_scaling=None 的未缩放语义）。
fn body_scaling_from_cmp_bytes(
    bytes: Option<&[u8]>,
    customize: &CharacterCustomize,
) -> Option<BodyScaling> {
    let cmp = icexiv_data::cmp::Cmp::parse(bytes?)
        .map_err(|error| eprintln!("body scaling unavailable: {HUMAN_CMP_PATH}: {error}"))
        .ok()?;
    let scaling = RacialScalingTable::from_cmp(&cmp).body_scaling(customize);
    (!scaling.is_identity()).then_some(scaling)
}

/// 读取 human.cmp 并把体型缩放附着到骨架（`ModelSkeleton::body_scaling`）。
/// human.cmp 缺失/解析失败或缩放为恒等时不附着（回退恒等，不影响渲染）。
pub(super) async fn attach_body_scaling_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    customize: &CharacterCustomize,
    skeleton: &mut ModelSkeleton,
) {
    let bytes = resource
        .read(HUMAN_CMP_PATH)
        .await
        .map_err(|error| eprintln!("body scaling unavailable: {HUMAN_CMP_PATH}: {error}"))
        .ok();
    skeleton.body_scaling = body_scaling_from_cmp_bytes(bytes.as_deref(), customize);
}

/// 角色拼装加载请求。`customize` 决定全部部件路径与材质候选（身体 5 槽 +
/// 脸 + 发 + 种族可选尾/兔耳）；`name` 仅用于展示与诊断；`appearance` 提供时
/// 在材质合成阶段把角色级颜色写入对应部件材质（按 shader family 落地，
/// 见 `ModelMaterial::character_colors`），不提供则保持未染色语义。
#[derive(Clone, Debug, PartialEq)]
pub struct CharacterAssemblyLoadRequest {
    pub customize: CharacterCustomize,
    pub name: String,
    pub appearance: Option<CharacterAppearanceColors>,
}

impl CharacterAssemblyLoadRequest {
    pub fn new(customize: CharacterCustomize, name: impl Into<String>) -> Self {
        Self {
            customize,
            name: name.into(),
            appearance: None,
        }
    }

    pub fn with_appearance(mut self, appearance: CharacterAppearanceColors) -> Self {
        self.appearance = Some(appearance);
        self
    }
}

/// 角色拼装：按部件请求逐个加载合并。小衣 top/dwn、裸肤 glv、脸、发为必需
/// 部件，失败即整体失败；sho/尾/兔耳为可选部件，文件缺失静默跳过，解析失败
/// 记 Secondary 诊断。材质按 human 域特例推导（皮肤肤族根/脸与兔耳无版本
/// 目录/头发共享根），纹理走通用候选推导。
pub fn load_character_assembly_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &CharacterAssemblyLoadRequest,
) -> anyhow::Result<LoadedModel> {
    block_on_ready(load_character_assembly_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_character_assembly_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &CharacterAssemblyLoadRequest,
) -> anyhow::Result<LoadedModel> {
    load_character_assembly_with_skeleton_from_async_resource(resource, request)
        .await
        .map(|(data, _skeleton)| data)
}

/// [`load_character_assembly_from_resource`] 的骨架并行版：部件合并后读取角色
/// race code（`customize.race_code()`）对应 sklb 构建 rest pose 骨架一并返回。
/// sklb 缺失或解析失败返回 `None` 并输出诊断，不视为加载错误。
pub fn load_character_assembly_with_skeleton_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &CharacterAssemblyLoadRequest,
) -> anyhow::Result<(LoadedModel, Option<ModelSkeleton>)> {
    block_on_ready(load_character_assembly_with_skeleton_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_character_assembly_with_skeleton_from_async_resource<
    R: AsyncResource + ?Sized,
>(
    resource: &R,
    request: &CharacterAssemblyLoadRequest,
) -> anyhow::Result<(LoadedModel, Option<ModelSkeleton>)> {
    let mut load_diagnostics = Vec::new();
    let mut loaded_paths = Vec::new();
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let staining = WeaponStainingTemplates::disabled([0, 0]);

    let parts = character_part_paths(&request.customize);
    let geometry =
        ReadLayer::fetch(resource, parts.iter().map(|part| part.model_path.clone())).await;
    let resource = &geometry;
    for part in parts {
        let mut model_candidates = vec![part.model_path.clone()];
        model_candidates.extend(part.alternate_model_paths.clone());
        let context = ModelPathContext::Character(CharacterModelPathContext {
            customize: request.customize,
            part: part.kind,
            model_candidates,
        });
        let materials_before = materials.len();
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
        match (part.required, result) {
            (true, Err(failure)) => return Err(failure.into_error()),
            (false, Err(failure)) => {
                if !chara_probe_failure_is_absent(&failure) {
                    load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
                }
            }
            (_, Ok(())) => {
                if let Some(appearance) = &request.appearance {
                    let decal_texture = load_character_decal_texture_from_async_resource(
                        resource,
                        request.customize.face_paint,
                        part.kind,
                        &mut textures,
                        &mut loaded_paths,
                    )
                    .await;
                    apply_character_appearance_to_materials(
                        &mut materials[materials_before..],
                        appearance,
                        decal_texture,
                    );
                }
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
            request.name
        ));
    }

    let mut skeleton = load_optional_skeleton_from_async_resource(
        resource,
        &character_skeleton_path(request.customize.race_code()),
        &request.name,
    )
    .await;
    if let Some(skeleton) = &mut skeleton {
        attach_body_scaling_from_async_resource(resource, &request.customize, skeleton).await;
    }
    if let Some(target) = &skeleton {
        bake_assembly_race_deforms_from_async_resource(
            resource,
            &mut meshes,
            request.customize.race_code(),
            target,
            &request.name,
            &HashMap::new(),
        )
        .await?;
    }

    Ok((
        LoadedModel {
            item_id: 0,
            item_name: request.name.clone(),
            model_main: PackedModelId::from_raw(u64::from(request.customize.race_code())),
            model_sub: None,
            stain_ids: [0, 0],
            load_diagnostics,
            loaded_paths,
            bounds: calculate_model_bounds(&meshes),
            materials,
            textures,
            meshes,
        },
        skeleton,
    ))
}

/// Bake shared equipment into wearer space before skinning. Prefer the full
/// human.pbd affine product on its ancestry path. Partial rig anchors and
/// skeleton rest deltas cover bones without an authored mapping.
pub(crate) async fn bake_assembly_race_deforms_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    meshes: &mut Vec<crate::assets::model::ModelMesh>,
    race_code: u16,
    target_skeleton: &ModelSkeleton,
    owner: &str,
    partial_deforms: &HashMap<String, [f32; 16]>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    let mut meshes_by_source_race: HashMap<u16, Vec<usize>> = HashMap::new();
    for (index, mesh) in meshes.iter().enumerate() {
        let Some(source_race) = race_code_from_character_model_path(&mesh.path) else {
            continue;
        };
        if source_race != race_code {
            meshes_by_source_race
                .entry(source_race)
                .or_default()
                .push(index);
        }
    }
    let equipment = |path: &str| {
        path.starts_with("chara/equipment/") || path.starts_with("chara/accessory/")
    };
    let uses_pbd = meshes_by_source_race.values().flatten().any(|&i| equipment(&meshes[i].path));
    let bytes = if uses_pbd {
        resource.read_optional(super::race_deform::HUMAN_PBD).await?
    } else {
        None
    };
    let pbd = bytes.as_deref().map(icexiv_data::pbd::Pbd::parse).transpose()
        .context("invalid human.pbd")?;
    for (source_race, indices) in meshes_by_source_race {
        let main_chain = pbd
            .map(|p| super::race_deform::resolve_chain(p, race_code, source_race, None))
            .transpose()
            .with_context(|| format!("PBD path c{race_code:04}/c{source_race:04}"))?
            .unwrap_or_default();
        let mut epbd_chains: HashMap<u16, super::race_deform::PbdDeformChain<'_>> = HashMap::new();
        let source_path = character_skeleton_path(source_race);
        let source_skeleton =
            load_optional_skeleton_from_async_resource(resource, &source_path, owner).await;
        let base_deform = source_skeleton.as_ref().map(|sk| RaceDeform::new(sk, target_skeleton));
        if source_skeleton.is_none() {
            eprintln!("base race deform unavailable for {owner}: c{source_race:04}");
        }
        for index in indices {
            let use_pbd = equipment(&meshes[index].path);
            let selector = use_pbd
                .then(|| super::race_deform::epbd_selector_for_mesh(&meshes[index].path))
                .flatten();
            if let (Some(sel), Some(table)) = (selector, pbd)
                && !epbd_chains.contains_key(&sel)
            {
                let chain =
                    super::race_deform::resolve_chain(table, race_code, source_race, Some(sel))
                        .with_context(|| {
                            format!("EPBD path c{race_code:04}/c{source_race:04} selector {sel}")
                        })?;
                epbd_chains.insert(sel, chain);
            }
            let active_chain = selector
                .and_then(|sel| epbd_chains.get(&sel))
                .unwrap_or(&main_chain);
            let skipped = bake_mesh_deform(&mut meshes[index], |name| {
                if let Some(matrix) = partial_deforms.get(name) {
                    return *matrix;
                }
                if use_pbd
                    && !active_chain.is_empty()
                    && let Some(matrix) =
                        active_chain.matrix_for_bone(name, source_skeleton.as_ref())
                {
                    return matrix.column_major_4x4();
                }
                match (&base_deform, &source_skeleton) {
                    (Some(deform), Some(sk)) => deform.matrix_for_name(sk, name),
                    _ => crate::assets::IDENTITY_MAT4,
                }
            });
            if skipped > 0 {
                eprintln!(
                    "race deform for {owner}: {} keeps {} unskinned vertices (c{source_race:04})",
                    meshes[index].path, skipped
                );
            }
        }
    }
    close_bare_limb_junctions(meshes, race_code);
    snap_bare_hand_cuff_to_forearm(meshes, race_code);
    Ok(())
}

/// 面妆 decal 贴图加载：按 [`face_paint_decal_texture_candidates`] 降序尝试，
/// 命中即解码为 BaseColor 纹理追加到模型纹理列表；无候选/全部缺失时返回 None
/// （调用方按缺失降级，不报错）。仅脸部件携带面妆（`face_paint & 0x7F != 0`）。
pub(super) async fn load_character_decal_texture_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    face_paint: u8,
    part: CharacterPartKind,
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) -> Option<usize> {
    if !matches!(part, CharacterPartKind::Face) || face_paint & 0x7F == 0 {
        return None;
    }
    for path in face_paint_decal_texture_candidates(face_paint) {
        if let Some(index) = textures.iter().position(|texture| texture.path == path) {
            return Some(index);
        }
        let bytes = match resource.read(&path).await {
            Ok(bytes) => bytes,
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => continue,
            Err(_) => break,
        };
        let Some(decoded) = crate::assets::texture_decode::decode_tex_bytes_for_model(&bytes, ModelTextureKind::BaseColor)
        else {
            continue;
        };
        let index = textures.len();
        textures.push(ModelTexture {
            path: path.clone(),
            kind: ModelTextureKind::BaseColor,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width: decoded.width,
            height: decoded.height,
            array_size: decoded.array_size,
            array_layer_height: decoded.array_layer_height,
            rgba: decoded.rgba,
            rgba_f32: None,
            bc: decoded.bc,
        });
        push_loaded_path(loaded_paths, path);
        return Some(index);
    }
    None
}

/// 把角色级颜色写入单个部件新增的材质（材质合成阶段的落地）。数据侧只按
/// shader family 判断"该材质是否消费角色色"（skin 全收；hair 收发色/挑染；
/// iris 收眼色；charactertattoo 收特征色；characterstockings 收底层肤色），
/// 各通道的具体消费方式由渲染侧按 family/GetMaterialValue 决定；其余 family
/// （普通装备 character 等）不写入。
pub(super) fn apply_character_appearance_to_materials(
    materials: &mut [ModelMaterial],
    appearance: &CharacterAppearanceColors,
    decal_texture: Option<usize>,
) {
    for material in materials.iter_mut() {
        let consumes = matches!(
            material_shader_family(material.shader_package_name.as_deref()),
            MaterialShaderFamily::Skin
                | MaterialShaderFamily::Hair
                | MaterialShaderFamily::Iris
                | MaterialShaderFamily::CharacterTattoo
                | MaterialShaderFamily::CharacterStockings
        );
        if !consumes {
            continue;
        }
        material.character_colors = Some(ModelMaterialCharacterColors {
            colors: *appearance,
            decal_texture,
        });
    }
}

/// 从本地游戏目录加载角色拼装，对齐 [`load_weapon_model_from_game_dir`](super::load_weapon_model_from_game_dir)。
#[cfg(not(target_arch = "wasm32"))]
pub fn load_character_assembly_from_game_dir(
    game_dir: &std::path::Path,
    request: &CharacterAssemblyLoadRequest,
) -> anyhow::Result<LoadedModel> {
    use anyhow::{Context, anyhow};

    let game_dir = normalize_game_dir(game_dir)?;
    let game_dir = game_dir
        .to_str()
        .ok_or_else(|| anyhow!("game dir is not valid UTF-8: {}", game_dir.display()))?;
    let mut resource = crate::assets::resource::SqPackResource::from_existing(game_dir);
    load_character_assembly_from_resource(&mut resource, request)
        .with_context(|| format!("failed to load character assembly for {}", request.name))
}

/// 着装角色的单件装备请求。字段语义同 [`EquipmentModelLoadRequest`](super::EquipmentModelLoadRequest)（无
/// `race_id`：装备模型种族恒取角色自身 race code，[race, 101] 候选回退不变）；
/// `stain_ids` 双通道染色在加载时落地到该件的材质切片（材质仍保留未染色
/// 基准色表，运行时改色走 [`apply_dressed_piece_stains`](super::apply_dressed_piece_stains)）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DressedEquipmentPiece {
    pub item_id: u32,
    pub item_name: String,
    pub model_main: u64,
    pub model_sub: u64,
    pub equip_slot_category: u32,
    pub stain_ids: [u8; 2],
}
