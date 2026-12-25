use super::batch::ReadLayer;
use super::chara::{
    CharacterAssemblyLoadRequest, DressedEquipmentPiece, apply_character_appearance_to_materials,
    attach_body_scaling_from_async_resource, bake_assembly_race_deforms_from_async_resource,
    chara_probe_failure_is_absent, load_character_assembly_with_skeleton_from_async_resource,
    load_character_decal_texture_from_async_resource, load_optional_skeleton_from_async_resource,
};
use super::material::{merge_texture_kind, push_loaded_path};
use super::mesh::{
    CharacterModelPathContext, EquipmentModelPathContext, ModelPathContext,
    load_model_meshes_from_async_resource,
};
use super::staining::{
    StainingTemplates, load_staining_templates_from_async_resource,
    normalize_stain_ids,
};
use super::texture::attach_shared_material_arrays_from_async_resource;
#[cfg(not(target_arch = "wasm32"))]
use super::model_load::normalize_game_dir;
use super::model_load::{model_load_candidate, resource_error_status};
use crate::assets::chara_assemble::{CharacterCustomize, EarConcealment, character_part_paths};
use crate::assets::character_make::CharacterAppearanceColors;
use crate::assets::equipment_params::{
    EQUIPMENT_PARAMETER_PATH, EquipmentParameterEntry, EquipmentParameterTable,
};
use crate::assets::imc::{
    ImcEntry, ImcFile, equipment_imc_path, imc_slot_offset, is_attribute_enabled_by_imc,
};
use crate::assets::model::{
    EQUIP_SLOT_CATEGORY_FACEWEAR, EquipmentSlotInfo, LoadedModel, ModelBlendIndices,
    ModelBlendWeights, ModelBoneTable, ModelLoadCandidateStatus, ModelLoadDiagnostic,
    ModelLoadRole, ModelMesh, PackedEquipmentModelId, PackedModelId, calculate_model_bounds,
    equipment_slot_info, is_facewear_equip_slot_category, is_weapon_equip_slot_category,
    model_mesh_vertices_with_shape_mask,
};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use crate::assets::skeleton::{ModelSkeleton, character_skeleton_path};
use std::collections::HashMap;
use std::rc::Rc;

/// 着装角色加载请求：裸装身体（`customize`/`appearance` 语义同
/// [`CharacterAssemblyLoadRequest`]）+ 装备件列表。每槽位至多一件（由调用方
/// 保证）；加载按槽位排序，传入顺序不影响结果。
#[derive(Clone, Debug, PartialEq)]
pub struct DressedCharacterLoadRequest {
    pub customize: CharacterCustomize,
    pub name: String,
    pub appearance: Option<CharacterAppearanceColors>,
    pub equipment: Vec<DressedEquipmentPiece>,
}

impl DressedCharacterLoadRequest {
    pub fn new(customize: CharacterCustomize, name: impl Into<String>) -> Self {
        Self {
            customize,
            name: name.into(),
            appearance: None,
            equipment: Vec::new(),
        }
    }

    pub fn with_appearance(mut self, appearance: CharacterAppearanceColors) -> Self {
        self.appearance = Some(appearance);
        self
    }

    pub fn with_equipment(mut self, equipment: Vec<DressedEquipmentPiece>) -> Self {
        self.equipment = equipment;
        self
    }
}

/// 单件装备在着装结果里的材质区间（`model.materials` 切片），增量染色
/// （[`apply_dressed_piece_stains`](super::apply_dressed_piece_stains)）按它定位。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipmentMaterialRange {
    pub item_id: u32,
    pub equip_slot_category: u32,
    pub material_start: usize,
    pub material_end: usize,
}

/// 着装角色加载结果：合并模型复用角色拼装结果结构（`model_main` 打包 race
/// code、`model_sub` 恒 None、模型级 `stain_ids` 恒 `[0, 0]`——每件装备的
/// 染色已落地到各自材质切片）。`equipment_material_ranges` 按槽位序；
/// `hidden_body_attributes` 记录被装备遮蔽的身体/头发 attribute（诊断用，
/// 条目格式 `{部位}:{细节}`）。
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DressedCharacterData {
    pub model: LoadedModel,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub equipment_material_ranges: Vec<EquipmentMaterialRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden_body_attributes: Vec<String>,
}

/// 逐件着装场景的单件装备：该件独立网格/材质/纹理（种族骨变形已烘焙到请求
/// 种族），附带遮蔽判定所需的 IMC/EQP 解析结果。`stain_ids` 传 `[0, 0]` 时
/// 结果对（model_main, model_sub, 槽位, race）恒定，可做件级缓存；染色经
/// [`apply_model_stains`](super::apply_model_stains) 在缓存副本上增量落地。
#[derive(Clone, Debug)]
pub struct DressedPieceModel {
    pub item_id: u32,
    pub item_name: String,
    pub equip_slot_category: u32,
    pub is_accessory: bool,
    pub stain_ids: [u8; 2],
    /// 该件 IMC 条目 10 位变体可见性掩码（位 0..9 对应变体字母 A..J）；缺失 → None
    /// （全显示）。
    pub imc_mask: Option<u16>,
    /// 该件套装 EQP 条目（饰品恒 None；表/块缺失 → None，按不遮蔽降级）。
    pub eqp: Option<EquipmentParameterEntry>,
    /// 武器挂接信息（仅武器件 Some）：该件网格已烘焙为挂点骨单骨蒙皮，
    /// 渲染/动画驱动按 [`crate::assets::weapon_attach_joint_matrices`] 出关节矩阵
    /// （姿势世界 × 校正），不走 inverse bind。
    pub attach: Option<WeaponAttachInfo>,
    /// 该件模型（Rc 共享：免染基准可跨染色组合复用，染色副本由调用方经
    /// [`apply_model_stains`](super::apply_model_stains) 另建）。
    pub model: std::rc::Rc<LoadedModel>,
}

/// 主手武器挂点骨（人体骨架；`n_buki_tate_r/l` 是收纳位，不用）。
pub const WEAPON_ATTACH_BONE_MAIN_HAND: &str = "n_buki_r";

/// 副手武器挂点骨（盾/副手工具）。
pub const WEAPON_ATTACH_BONE_OFF_HAND: &str = "n_buki_l";

/// 武器挂接的常量校正（武器模型局部 → 挂点骨局部）。武器 MDL 是原点在握
/// 把、轴向对齐挂点骨局部轴的刚性模型，校正为恒等（native 快照目验确认
/// 剑/盾/大剑在 rest 手下落位正确，见 tests/native_dressed_character.rs）。
pub const WEAPON_ATTACH_CORRECTION: [f32; 16] = crate::assets::skeleton::IDENTITY_MAT4;

/// 武器挂接规则：该件作为刚性模型挂到人体骨架的武器挂点骨上。每帧关节
/// 矩阵 = 挂点骨姿势世界矩阵 × `correction`（无 inverse bind——武器顶点
/// 在挂点骨局部空间而非绑定空间）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WeaponAttachInfo {
    pub correction: [f32; 16],
}

impl Default for WeaponAttachInfo {
    fn default() -> Self {
        Self {
            correction: WEAPON_ATTACH_CORRECTION,
        }
    }
}

/// 逐件着装场景：裸装身体（含外观色）+ 各装备件独立模型 + race 骨架。与
/// 合并版（[`DressedCharacterData`]）的差异：网格/材质不跨件合并（件级缓存
/// 与逐件 GPU 实例重建的前提），遮蔽不在加载期落地——由
/// [`plan_dressed_concealment`] 按当前件组合计算隐藏标签。缓存身体使用裸装接缝；
/// 合并版按实际穿戴的上衣与下装闭合接缝。
#[derive(Clone, Debug)]
pub struct DressedCharacterScene {
    pub name: String,
    pub body: LoadedModel,
    /// 按槽位序（与请求排序一致）。
    pub pieces: Vec<DressedPieceModel>,
    pub skeleton: Option<ModelSkeleton>,
    pub load_diagnostics: Vec<ModelLoadDiagnostic>,
    pub loaded_paths: Vec<String>,
}

/// 逐件遮蔽计划：对当前件组合（身体 + 各件）的隐藏标签，模型数据本体不动，
/// 创建 GPU 实例时经 [`crate::assets::PreparedModelOptions`] 落地——整网格隐藏用
/// `hidden_mesh_indices`，submesh 级隐藏用按名启用集合减去隐藏名。
/// 语义与合并版加载期过滤（[`DressedCharacterData`] 的网格删除）一致；
/// `hidden_notes` 条目格式同 `hidden_body_attributes`。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DressedConcealmentPlan {
    /// 身体整网格隐藏（`body.meshes` 下标）。
    pub body_hidden_meshes: Vec<usize>,
    /// 身体隐藏的 attribute 名（从 `character_enabled_attribute_names` 结果中
    /// 去除；含 top/dwn 皮肤遮蔽位、头发 atr_top、脸部耳/角 attribute）。
    pub body_hidden_attributes: Vec<String>,
    /// 件最终启用的 attribute 名（(equip_slot_category, item_id) → 名单；IMC
    /// 变体位命名 + 跨件规则。双耳环等同类多件按 item_id 区分）。含
    /// attribute submesh 的件必须传给渲染选项；不含的件名单为空、渲染层忽略。
    pub piece_enabled_attributes: Vec<((u32, u32), Vec<String>)>,
    /// 整件隐藏的件（(equip_slot_category, item_id)；当前仅耳饰件的头部
    /// EQP 耳饰位门控）。渲染层跳过该件的实例创建。
    pub hidden_pieces: Vec<(u32, u32)>,
    /// 遮蔽诊断（`{部位}:{细节}`）。
    pub hidden_notes: Vec<String>,
}

/// 单件已加载装备的合并记录：网格/材质区间 + 该件的 IMC/EQP 解析结果。
#[derive(Clone, Debug)]
pub(super) struct DressedPieceLoad {
    pub(super) item_id: u32,
    pub(super) equip_slot_category: u32,
    pub(super) is_accessory: bool,
    pub(super) mesh_start: usize,
    pub(super) mesh_end: usize,
    pub(super) material_start: usize,
    pub(super) material_end: usize,
    /// IMC 条目 10 位变体可见性掩码（位 0..9 对应变体字母 A..J）；缺失 → None（全显示）。
    pub(super) imc_mask: Option<u16>,
    /// 套装 EQP 条目（饰品无 EQP；表/块缺失 → None，按不遮蔽降级）。
    pub(super) eqp: Option<EquipmentParameterEntry>,
}

/// 装备参数文件（IMC/EQP）读取失败的 Secondary 诊断（不阻断装配）。
fn equipment_params_diagnostic(
    model: PackedModelId,
    path: String,
    status: ModelLoadCandidateStatus,
    error: impl Into<String>,
) -> ModelLoadDiagnostic {
    let candidate = model_load_candidate(path, status, error.into());
    ModelLoadDiagnostic {
        role: ModelLoadRole::Secondary,
        model,
        error: format!(
            "unable to read equipment parameter file (tried: {}: {})",
            candidate.path, candidate.error
        ),
        candidates: vec![candidate],
    }
}

/// 读取 EQP 表（全装配一次）。文件缺失 → None + Secondary 诊断，调用方按
/// 空表降级（不遮蔽任何身体网格）。
async fn load_equipment_parameter_table_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    loaded_paths: &mut Vec<String>,
    load_diagnostics: &mut Vec<ModelLoadDiagnostic>,
) -> Option<EquipmentParameterTable> {
    let bytes = match resource.read(EQUIPMENT_PARAMETER_PATH).await {
        Ok(bytes) => bytes,
        Err(error) => {
            load_diagnostics.push(equipment_params_diagnostic(
                PackedModelId::from_raw(0),
                EQUIPMENT_PARAMETER_PATH.to_string(),
                resource_error_status(&error),
                error.to_string(),
            ));
            return None;
        }
    };
    push_loaded_path(loaded_paths, EQUIPMENT_PARAMETER_PATH.to_string());
    Some(EquipmentParameterTable::from_bytes(&bytes))
}

/// 读取并解析装备/饰品 set 的 IMC（按 set 缓存），返回该模型（variant 子集
/// × 槽位）的条目。文件缺失/解析失败 → None + Secondary 诊断（该件按全显示
/// 降级、材质版本回退 variant 猜测）。
pub(super) async fn load_imc_entry_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    cache: &mut HashMap<(bool, u16), Option<Rc<ImcFile>>>,
    model: PackedEquipmentModelId,
    slot: EquipmentSlotInfo,
    loaded_paths: &mut Vec<String>,
    load_diagnostics: &mut Vec<ModelLoadDiagnostic>,
    report_missing: bool,
) -> Option<ImcEntry> {
    if model.set_id == 0 {
        return None;
    }
    let key = (slot.is_accessory, model.set_id);
    if !cache.contains_key(&key) {
        let path = equipment_imc_path(model.set_id, slot.is_accessory);
        let parsed = match resource.read(&path).await {
            Ok(bytes) => match ImcFile::parse(&bytes) {
                Ok(file) => {
                    push_loaded_path(loaded_paths, path);
                    Some(Rc::new(file))
                }
                Err(error) => {
                    load_diagnostics.push(equipment_params_diagnostic(
                        PackedModelId::from_raw(model.raw),
                        path,
                        ModelLoadCandidateStatus::ParseError,
                        format!("{error:#}"),
                    ));
                    None
                }
            },
            Err(crate::assets::ResourceError::FileNotFound { .. }) if !report_missing => None,
            Err(error) => {
                load_diagnostics.push(equipment_params_diagnostic(
                    PackedModelId::from_raw(model.raw),
                    path,
                    resource_error_status(&error),
                    error.to_string(),
                ));
                None
            }
        };
        cache.insert(key, parsed);
    }
    let slot_offset = imc_slot_offset(slot.abbreviation)?;
    cache
        .get(&key)
        .and_then(|cached| cached.as_ref())
        .and_then(|file| file.entry(model.variant_id, slot_offset).copied())
}

/// 共享染色模板按件克隆并覆写 stain_ids（模板本体 stain-agnostic，全装配
/// 只读取一次 STM 文件）。
fn staining_templates_for_piece(
    shared: &StainingTemplates,
    stain_ids: [u8; 2],
) -> StainingTemplates {
    StainingTemplates {
        stain_ids: normalize_stain_ids(stain_ids),
        legacy: shared.legacy.clone(),
        dawntrail: shared.dawntrail.clone(),
    }
}

/// [`load_dressed_character_from_resource`] 的骨架并行版：部件合并后读取角色
/// race code 对应 sklb 构建 rest pose 骨架一并返回（缺失 → None，同角色装配）。
pub fn load_dressed_character_with_skeleton_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &DressedCharacterLoadRequest,
) -> anyhow::Result<(DressedCharacterData, Option<ModelSkeleton>)> {
    block_on_ready(load_dressed_character_with_skeleton_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_dressed_character_with_skeleton_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &DressedCharacterLoadRequest,
) -> anyhow::Result<(DressedCharacterData, Option<ModelSkeleton>)> {
    load_dressed_model(resource, request, DressedBindSpace::Wearer).await
}

pub(crate) enum DressedBindSpace {
    Wearer,
    /// Keep the MDL bind space until the scene has resolved the partial palettes.
    Model,
}

pub(crate) async fn load_dressed_model<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &DressedCharacterLoadRequest,
    space: DressedBindSpace,
) -> anyhow::Result<(DressedCharacterData, Option<ModelSkeleton>)> {
    let mut load_diagnostics = Vec::new();
    let mut loaded_paths = Vec::new();
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let staining = StainingTemplates::disabled([0, 0]);

    // 身体部件循环与裸装装配一致（禁用染色 + per-part 外观切片写入）。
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
    let body_mesh_count = meshes.len();

    // 任一装备件染色才读取 STM 模板（全装配一次）；EQP 表缺失按空表降级。
    let any_stains = request
        .equipment
        .iter()
        .any(|piece| piece.stain_ids.iter().any(|stain_id| *stain_id != 0));
    let equipment_staining = if any_stains {
        load_staining_templates_from_async_resource(resource, [1, 0], &mut loaded_paths)
            .await
    } else {
        StainingTemplates::disabled([0, 0])
    };
    let eqp_table = load_equipment_parameter_table_from_async_resource(
        resource,
        &mut loaded_paths,
        &mut load_diagnostics,
    )
    .await;
    let mut imc_cache = HashMap::new();

    let mut pieces: Vec<&DressedEquipmentPiece> = request.equipment.iter().collect();
    pieces.sort_by_key(|piece| piece.equip_slot_category);
    let mut loaded_pieces = Vec::new();
    for piece in pieces {
        let Some(slot) = equipment_slot_info(piece.equip_slot_category) else {
            load_diagnostics.push(ModelLoadDiagnostic {
                role: ModelLoadRole::Secondary,
                model: PackedModelId::from_raw(piece.model_main),
                candidates: Vec::new(),
                error: format!(
                    "equip slot category {} has no equipment model",
                    piece.equip_slot_category
                ),
            });
            continue;
        };
        let model_main = PackedEquipmentModelId::from_raw(piece.model_main);
        if model_main.set_id == 0 {
            continue;
        }
        let imc_entry = load_imc_entry_from_async_resource(
            resource,
            &mut imc_cache,
            model_main,
            slot,
            &mut loaded_paths,
            &mut load_diagnostics,
            true,
        )
        .await;
        let piece_staining = staining_templates_for_piece(&equipment_staining, piece.stain_ids);
        let materials_before = materials.len();
        let meshes_before = meshes.len();
        let result = load_model_meshes_from_async_resource(
            resource,
            ModelPathContext::Equipment(EquipmentModelPathContext {
                model: model_main,
                slot,
                race_id: request.customize.race_code(),
                imc_entry,
                strip_embedded_human_skin: false,
            }),
            &piece_staining,
            &mut loaded_paths,
            &mut materials,
            &mut textures,
            &mut meshes,
            &mut color_table_sources,
        )
        .await;
        if let Err(failure) = result {
            load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
            continue;
        }
        if let Some(model_sub) =
            (piece.model_sub != 0).then(|| PackedEquipmentModelId::from_raw(piece.model_sub))
        {
            if model_sub.raw != model_main.raw {
                // 次模型按自身 set 解析 IMC（材质版本），失败记 Secondary 诊断。
                let sub_entry = load_imc_entry_from_async_resource(
                    resource,
                    &mut imc_cache,
                    model_sub,
                    slot,
                    &mut loaded_paths,
                    &mut load_diagnostics,
                    true,
                )
                .await;
                if let Err(failure) = load_model_meshes_from_async_resource(
                    resource,
                    ModelPathContext::Equipment(EquipmentModelPathContext {
                        model: model_sub,
                        slot,
                        race_id: request.customize.race_code(),
                        imc_entry: sub_entry,
                        strip_embedded_human_skin: false,
                    }),
                    &piece_staining,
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
        if let Some(appearance) = &request.appearance {
            apply_character_appearance_to_materials(
                &mut materials[materials_before..],
                appearance,
                None,
            );
        }
        loaded_pieces.push(DressedPieceLoad {
            item_id: piece.item_id,
            equip_slot_category: piece.equip_slot_category,
            is_accessory: slot.is_accessory,
            mesh_start: meshes_before,
            mesh_end: meshes.len(),
            material_start: materials_before,
            material_end: materials.len(),
            imc_mask: imc_entry.map(|entry| entry.attribute_mask()),
            eqp: if slot.is_accessory || is_facewear_equip_slot_category(piece.equip_slot_category)
            {
                None
            } else {
                eqp_table
                    .as_ref()
                    .and_then(|table| table.entry(model_main.set_id))
            },
        });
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
    // 可见性按网格过滤落地，让裸肤接缝使用实际穿戴的上衣和下装。
    let hidden_body_attributes = apply_dressed_visibility(
        &mut meshes,
        body_mesh_count,
        &loaded_pieces,
        &request.customize,
    );
    if let (DressedBindSpace::Wearer, Some(target)) = (space, &skeleton) {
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

    let equipment_material_ranges = loaded_pieces
        .iter()
        .map(|piece| EquipmentMaterialRange {
            item_id: piece.item_id,
            equip_slot_category: piece.equip_slot_category,
            material_start: piece.material_start,
            material_end: piece.material_end,
        })
        .collect();

    Ok((
        DressedCharacterData {
            model: LoadedModel {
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
            equipment_material_ranges,
            hidden_body_attributes,
        },
        skeleton,
    ))
}

/// 着装角色装配：裸装身体 + 装备件逐件合并（共享累加器，同角色装配的部件
/// 循环）。装备件按槽位排序加载；单件失败记 Secondary 诊断并跳过（不阻断
/// 整体）。可见性按网格过滤落地（合并后 attribute 名在装备/身体间全局冲突，
/// 不能用按名启用表）：装备件按自身 IMC 条目 attribute 位裁剪变体子网格，
/// 被覆盖槽位的身体网格按各套装 EQP 条目隐藏。
pub fn load_dressed_character_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &DressedCharacterLoadRequest,
) -> anyhow::Result<DressedCharacterData> {
    block_on_ready(load_dressed_character_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_dressed_character_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &DressedCharacterLoadRequest,
) -> anyhow::Result<DressedCharacterData> {
    load_dressed_character_with_skeleton_from_async_resource(resource, request)
        .await
        .map(|(data, _skeleton)| data)
}

/// 从本地游戏目录加载着装角色，对齐 [`load_character_assembly_from_game_dir`](super::load_character_assembly_from_game_dir)。
#[cfg(not(target_arch = "wasm32"))]
pub fn load_dressed_character_from_game_dir(
    game_dir: &std::path::Path,
    request: &DressedCharacterLoadRequest,
) -> anyhow::Result<DressedCharacterData> {
    use anyhow::{Context, anyhow};

    let game_dir = normalize_game_dir(game_dir)?;
    let game_dir = game_dir
        .to_str()
        .ok_or_else(|| anyhow!("game dir is not valid UTF-8: {}", game_dir.display()))?;
    let mut resource = crate::assets::resource::SqPackResource::from_existing(game_dir);
    load_dressed_character_from_resource(&mut resource, request)
        .with_context(|| format!("failed to load dressed character for {}", request.name))
}

/// 逐件加载的共享上下文（场景与单件加载路径共用）。
struct DressedPieceLoadContext<'a> {
    race_code: u16,
    skeleton: Option<&'a ModelSkeleton>,
    equipment_staining: &'a StainingTemplates,
    eqp_table: Option<&'a EquipmentParameterTable>,
}

/// 武器网格的单骨挂接烘焙：bone table 覆写为 `[挂点骨]`，全部顶点 blend
/// 强制关节 0、权重 1.0。武器 MDL 是刚性独立模型（原点在握把、顶点在挂点
/// 骨局部空间），烘焙后实例 joint 表 = `[挂点骨]`，joint 矩阵按
/// [`crate::assets::weapon_attach_joint_matrices`]（姿势世界 × 校正）驱动。
/// 返回内部可动的网格数（有顶点蒙皮到多于一根武器骨——单骨化后其内部
/// 动画丢失，罕见如部分书的内页；调用方记诊断）。
pub(super) fn bake_weapon_attach(meshes: &mut [ModelMesh], bone_name: &str) -> usize {
    let mut articulated = 0;
    for mesh in meshes {
        let skinned_to_multiple_bones = mesh.vertices.iter().any(|vertex| {
            let (Some(weights), Some(indices)) = (vertex.blend_weights, vertex.blend_indices)
            else {
                return false;
            };
            let count = usize::from(weights.count.min(indices.count).min(8));
            (1..count)
                .any(|slot| weights.values[slot] > 0.0 && indices.values[slot] != indices.values[0])
        });
        if skinned_to_multiple_bones {
            articulated += 1;
        }
        mesh.bone_table = Some(ModelBoneTable {
            index: 0,
            bone_count: 1,
            bone_indices: vec![0],
            bone_names: vec![Some(bone_name.to_string())],
        });
        for vertex in &mut mesh.vertices {
            vertex.blend_indices = Some(ModelBlendIndices {
                count: 1,
                values: [0; 8],
            });
            vertex.blend_weights = Some(ModelBlendWeights {
                count: 1,
                values: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            });
        }
    }
    articulated
}

/// 加载逐件着装场景的一件武器（主手槽位 1/13/14、副手槽位 2）：走武器路
/// 径（[`ModelPathContext::Weapon`]，与武器预览页同链），网格经
/// [`bake_weapon_attach`] 烘焙为挂点骨单骨蒙皮——主手件挂
/// [`WEAPON_ATTACH_BONE_MAIN_HAND`]，副手件（盾等）挂
/// [`WEAPON_ATTACH_BONE_OFF_HAND`]；次模型（model_sub 与主模型不同：成对
/// 副武器/刀鞘等）挂 [`WEAPON_ATTACH_BONE_OFF_HAND`]。武器是刚性模型
/// （顶点在挂点骨局部空间），不做种族骨变形烘焙。单件失败记 Secondary
/// 诊断并返回 None（不阻断整体）。
async fn load_dressed_weapon_piece_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    piece: &DressedEquipmentPiece,
    context: &DressedPieceLoadContext<'_>,
    load_diagnostics: &mut Vec<ModelLoadDiagnostic>,
    loaded_paths: &mut Vec<String>,
) -> Option<DressedPieceModel> {
    let model_main = PackedModelId::from_raw(piece.model_main);
    if model_main.model_id == 0 {
        return None;
    }
    let piece_staining = staining_templates_for_piece(context.equipment_staining, piece.stain_ids);
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let mut articulated_meshes = 0_usize;

    let main_bone = if piece.equip_slot_category == 2 {
        WEAPON_ATTACH_BONE_OFF_HAND
    } else {
        WEAPON_ATTACH_BONE_MAIN_HAND
    };
    if let Err(failure) = load_model_meshes_from_async_resource(
        resource,
        ModelPathContext::Weapon(model_main),
        &piece_staining,
        loaded_paths,
        &mut materials,
        &mut textures,
        &mut meshes,
        &mut color_table_sources,
    )
    .await
    {
        load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
        return None;
    }
    articulated_meshes += bake_weapon_attach(&mut meshes, main_bone);

    let model_sub = (piece.model_sub != 0)
        .then(|| PackedModelId::from_raw(piece.model_sub))
        .filter(|model_sub| {
            model_sub.model_id != model_main.model_id || model_sub.raw != model_main.raw
        });
    if let Some(model_sub) = model_sub {
        let sub_start = meshes.len();
        match load_model_meshes_from_async_resource(
            resource,
            ModelPathContext::Weapon(model_sub),
            &piece_staining,
            loaded_paths,
            &mut materials,
            &mut textures,
            &mut meshes,
            &mut color_table_sources,
        )
        .await
        {
            Ok(()) => {
                articulated_meshes +=
                    bake_weapon_attach(&mut meshes[sub_start..], WEAPON_ATTACH_BONE_OFF_HAND);
            }
            Err(failure) => {
                load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
            }
        }
    }

    attach_shared_material_arrays_from_async_resource(
        resource,
        &mut materials,
        &mut textures,
        loaded_paths,
    )
    .await;

    // Dressed characters apply their own shared visibility options after merging.
    // Resolve weapon IMC variant bits by attribute name before those options apply.
    meshes.retain(|mesh| {
        mesh.submesh
            .as_ref()
            .is_none_or(|s| s.is_visible_for_imc(s.imc_attribute_mask))
    });

    if meshes.is_empty() {
        load_diagnostics.push(ModelLoadDiagnostic {
            role: ModelLoadRole::Secondary,
            model: model_main,
            candidates: Vec::new(),
            error: format!("{} has no renderable model meshes", piece.item_name),
        });
        return None;
    }
    if articulated_meshes > 0 {
        load_diagnostics.push(ModelLoadDiagnostic {
            role: ModelLoadRole::Secondary,
            model: model_main,
            candidates: Vec::new(),
            error: format!(
                "{}: {articulated_meshes} mesh(es) skinned to multiple weapon bones; single-joint attach drops their internal articulation",
                piece.item_name
            ),
        });
    }

    Some(DressedPieceModel {
        item_id: piece.item_id,
        item_name: piece.item_name.clone(),
        equip_slot_category: piece.equip_slot_category,
        is_accessory: false,
        stain_ids: piece.stain_ids,
        imc_mask: None,
        eqp: None,
        attach: Some(WeaponAttachInfo::default()),
        model: Rc::new(LoadedModel {
            item_id: piece.item_id,
            item_name: piece.item_name.clone(),
            model_main,
            model_sub,
            stain_ids: normalize_stain_ids(piece.stain_ids),
            load_diagnostics: Vec::new(),
            loaded_paths: Vec::new(),
            bounds: calculate_model_bounds(&meshes),
            materials,
            textures,
            meshes,
        }),
    })
}

/// 加载逐件着装场景的一件装备：独立网格/材质/纹理（IMC 材质版本解析、
/// 主/副模型、共享材质数组、种族骨变形烘焙到 `skeleton`）。单件失败记
/// Secondary 诊断并返回 None（不阻断整体）。网格/材质语义与合并版该件
/// 区间逐字节一致（烘焙目标骨架相同）。武器槽位（1/13/14/2）走
/// [`load_dressed_weapon_piece_from_resource`]（挂点骨单骨蒙皮）。
async fn load_dressed_piece_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    piece: &DressedEquipmentPiece,
    context: &DressedPieceLoadContext<'_>,
    imc_cache: &mut HashMap<(bool, u16), Option<Rc<ImcFile>>>,
    load_diagnostics: &mut Vec<ModelLoadDiagnostic>,
    loaded_paths: &mut Vec<String>,
) -> Option<DressedPieceModel> {
    if is_weapon_equip_slot_category(piece.equip_slot_category) {
        return load_dressed_weapon_piece_from_async_resource(
            resource,
            piece,
            context,
            load_diagnostics,
            loaded_paths,
        )
        .await;
    }
    let Some(slot) = equipment_slot_info(piece.equip_slot_category) else {
        load_diagnostics.push(ModelLoadDiagnostic {
            role: ModelLoadRole::Secondary,
            model: PackedModelId::from_raw(piece.model_main),
            candidates: Vec::new(),
            error: format!(
                "equip slot category {} has no equipment model",
                piece.equip_slot_category
            ),
        });
        return None;
    };
    let model_main = PackedEquipmentModelId::from_raw(piece.model_main);
    if model_main.set_id == 0 {
        return None;
    }
    let imc_entry = load_imc_entry_from_async_resource(
        resource,
        imc_cache,
        model_main,
        slot,
        loaded_paths,
        load_diagnostics,
        true,
    )
    .await;
    let piece_staining = staining_templates_for_piece(context.equipment_staining, piece.stain_ids);
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let result = load_model_meshes_from_async_resource(
        resource,
        ModelPathContext::Equipment(EquipmentModelPathContext {
            model: model_main,
            slot,
            race_id: context.race_code,
            imc_entry,
            strip_embedded_human_skin: false,
        }),
        &piece_staining,
        loaded_paths,
        &mut materials,
        &mut textures,
        &mut meshes,
        &mut color_table_sources,
    )
    .await;
    if let Err(failure) = result {
        load_diagnostics.push(failure.into_diagnostic(ModelLoadRole::Secondary));
        return None;
    }
    if let Some(model_sub) =
        (piece.model_sub != 0).then(|| PackedEquipmentModelId::from_raw(piece.model_sub))
        && model_sub.raw != model_main.raw
    {
        // 次模型按自身 set 解析 IMC（材质版本），失败记 Secondary 诊断。
        let sub_entry = load_imc_entry_from_async_resource(
            resource,
            imc_cache,
            model_sub,
            slot,
            loaded_paths,
            load_diagnostics,
            true,
        )
        .await;
        if let Err(failure) = load_model_meshes_from_async_resource(
            resource,
            ModelPathContext::Equipment(EquipmentModelPathContext {
                model: model_sub,
                slot,
                race_id: context.race_code,
                imc_entry: sub_entry,
                strip_embedded_human_skin: false,
            }),
            &piece_staining,
            loaded_paths,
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

    attach_shared_material_arrays_from_async_resource(
        resource,
        &mut materials,
        &mut textures,
        loaded_paths,
    )
    .await;

    if meshes.is_empty() {
        load_diagnostics.push(ModelLoadDiagnostic {
            role: ModelLoadRole::Secondary,
            model: PackedModelId::from_raw(model_main.raw),
            candidates: Vec::new(),
            error: format!("{} has no renderable model meshes", piece.item_name),
        });
        return None;
    }

    if let Some(target) = context.skeleton
        && let Err(error) = bake_assembly_race_deforms_from_async_resource(
            resource,
            &mut meshes,
            context.race_code,
            target,
            &piece.item_name,
            &HashMap::new(),
        )
        .await
    {
        load_diagnostics.push(ModelLoadDiagnostic {
            role: ModelLoadRole::Secondary,
            model: PackedModelId::from_raw(model_main.raw),
            candidates: Vec::new(),
            error: format!("{}: {error:#}", piece.item_name),
        });
        return None;
    }

    Some(DressedPieceModel {
        item_id: piece.item_id,
        item_name: piece.item_name.clone(),
        equip_slot_category: piece.equip_slot_category,
        is_accessory: slot.is_accessory,
        stain_ids: piece.stain_ids,
        imc_mask: imc_entry.map(|entry| entry.attribute_mask()),
        attach: None,
        eqp: if slot.is_accessory || is_facewear_equip_slot_category(piece.equip_slot_category) {
            None
        } else {
            context
                .eqp_table
                .and_then(|table| table.entry(model_main.set_id))
        },
        model: std::rc::Rc::new(LoadedModel {
            item_id: piece.item_id,
            item_name: piece.item_name.clone(),
            model_main: PackedModelId::from_raw(model_main.raw),
            model_sub: (piece.model_sub != 0).then(|| PackedModelId::from_raw(piece.model_sub)),
            stain_ids: piece.stain_ids,
            load_diagnostics: Vec::new(),
            loaded_paths: Vec::new(),
            bounds: calculate_model_bounds(&meshes),
            materials,
            textures,
            meshes,
        }),
    })
}

/// 加载逐件着装场景：身体走裸装角色装配管线，装备逐件
/// 独立加载（按槽位序），遮蔽不在加载期落地（调用方按
/// [`plan_dressed_concealment`] 组装隐藏标签）。件染色为 `[0, 0]` 时各件
/// 结果可跨染色组合复用（件级缓存），染色经 [`apply_model_stains`](super::apply_model_stains)
/// 增量落地。
pub fn load_dressed_character_scene_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    request: &DressedCharacterLoadRequest,
) -> anyhow::Result<DressedCharacterScene> {
    block_on_ready(load_dressed_character_scene_from_async_resource(
        &SyncResource::new(resource),
        request,
    ))
}

pub async fn load_dressed_character_scene_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    request: &DressedCharacterLoadRequest,
) -> anyhow::Result<DressedCharacterScene> {
    let mut body_request =
        CharacterAssemblyLoadRequest::new(request.customize, request.name.clone());
    if let Some(appearance) = &request.appearance {
        body_request = body_request.with_appearance(*appearance);
    }
    let (body, skeleton) =
        load_character_assembly_with_skeleton_from_async_resource(resource, &body_request).await?;
    let mut load_diagnostics = body.load_diagnostics.clone();
    let mut loaded_paths = body.loaded_paths.clone();

    let any_stains = request
        .equipment
        .iter()
        .any(|piece| piece.stain_ids.iter().any(|stain_id| *stain_id != 0));
    let equipment_staining = if any_stains {
        load_staining_templates_from_async_resource(resource, [1, 0], &mut loaded_paths)
            .await
    } else {
        StainingTemplates::disabled([0, 0])
    };
    let eqp_table = load_equipment_parameter_table_from_async_resource(
        resource,
        &mut loaded_paths,
        &mut load_diagnostics,
    )
    .await;
    let mut imc_cache = HashMap::new();

    let mut pieces: Vec<&DressedEquipmentPiece> = request.equipment.iter().collect();
    pieces.sort_by_key(|piece| piece.equip_slot_category);
    let mut piece_models = Vec::new();
    for piece in pieces {
        let context = DressedPieceLoadContext {
            race_code: request.customize.race_code(),
            skeleton: skeleton.as_ref(),
            equipment_staining: &equipment_staining,
            eqp_table: eqp_table.as_ref(),
        };
        if let Some(loaded) = load_dressed_piece_from_async_resource(
            resource,
            piece,
            &context,
            &mut imc_cache,
            &mut load_diagnostics,
            &mut loaded_paths,
        )
        .await
        {
            piece_models.push(loaded);
        }
    }

    Ok(DressedCharacterScene {
        name: request.name.clone(),
        body,
        pieces: piece_models,
        skeleton,
        load_diagnostics,
        loaded_paths,
    })
}

/// 单件装备加载（增量换装）：独立的 IMC/EQP 解析（调用间不共享缓存，EQP
/// 表与染色模板按需重读），`skeleton` 传入时种族变形烘焙到该骨架。语义与
/// [`load_dressed_character_scene_from_resource`] 中该件的产出一致；
/// `stain_ids` 为 `[0, 0]` 时结果对（model_main, model_sub, 槽位, race）
/// 恒定，适合件级缓存。诊断/路径写进返回件的 `model` 字段；单件失败返回
/// None（诊断随件丢弃）。
pub fn load_dressed_piece_model_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    piece: &DressedEquipmentPiece,
    race_code: u16,
    skeleton: Option<&ModelSkeleton>,
) -> Option<DressedPieceModel> {
    block_on_ready(load_dressed_piece_model_from_async_resource(
        &SyncResource::new(resource),
        piece,
        race_code,
        skeleton,
    ))
}

pub async fn load_dressed_piece_model_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    piece: &DressedEquipmentPiece,
    race_code: u16,
    skeleton: Option<&ModelSkeleton>,
) -> Option<DressedPieceModel> {
    let mut load_diagnostics = Vec::new();
    let mut loaded_paths = Vec::new();
    let equipment_staining = if piece.stain_ids.iter().any(|stain_id| *stain_id != 0) {
        load_staining_templates_from_async_resource(resource, [1, 0], &mut loaded_paths)
            .await
    } else {
        StainingTemplates::disabled([0, 0])
    };
    let eqp_table = load_equipment_parameter_table_from_async_resource(
        resource,
        &mut loaded_paths,
        &mut load_diagnostics,
    )
    .await;
    let mut imc_cache = HashMap::new();
    let context = DressedPieceLoadContext {
        race_code,
        skeleton,
        equipment_staining: &equipment_staining,
        eqp_table: eqp_table.as_ref(),
    };
    let mut loaded = load_dressed_piece_from_async_resource(
        resource,
        piece,
        &context,
        &mut imc_cache,
        &mut load_diagnostics,
        &mut loaded_paths,
    )
    .await;
    if let Some(loaded) = &mut loaded {
        Rc::make_mut(&mut loaded.model).load_diagnostics = load_diagnostics;
        Rc::make_mut(&mut loaded.model).loaded_paths = loaded_paths;
    }
    loaded
}

/// A glove cuff is controlled by the body EQP for that glove length.
fn glove_cuff_visible(top: Option<EquipmentParameterEntry>, hand: Option<EquipmentParameterEntry>) -> bool {
    use EquipmentParameterEntry as E;
    let (Some(top), Some(hand)) = (top, hand) else { return true };
    let flag = match (hand.flag(E::HAND_HIDE_ELBOW), hand.flag(E::HAND_HIDE_FOREARM)) {
        (true, false) => E::BODY_HIDE_SHORT_GLOVES,
        (false, true) => E::BODY_HIDE_MID_GLOVES,
        (true, true) => E::BODY_HIDE_LONG_GLOVES,
        (false, false) => return true,
    };
    !top.flag(flag)
}

// Ankle boots (e0004/e0148) set both ANKLE and KNEE but leave the calf exposed.
fn hide_boot_attributes(eqp: EquipmentParameterEntry, hidden: &mut Vec<&'static str>) {
    use EquipmentParameterEntry as E;
    if eqp.flag(E::FOOT_HIDE_CALF) {
        if eqp.flag(E::FOOT_HIDE_KNEE) {
            hidden.push("atr_hiz");
        }
        hidden.push("atr_sne");
    }
}

/// Mid gloves (`HAND_HIDE_FOREARM`, `cov_sel == 2`) cover the distal forearm (`atr_hij`)
/// while leaving the proximal upper arm (`atr_ude`) exposed; long gloves
/// (`HAND_HIDE_FOREARM && HAND_HIDE_ELBOW`, `cov_sel == 3`) cover both.
fn hide_glove_attributes(eqp: EquipmentParameterEntry, hidden: &mut Vec<&'static str>) {
    use EquipmentParameterEntry as E;
    if eqp.flag(E::HAND_HIDE_FOREARM) {
        if eqp.flag(E::HAND_HIDE_ELBOW) {
            hidden.push("atr_ude");
        }
        hidden.push("atr_hij");
    }
}

/// Cross-slot EQP occlusion rules applied to equipped garment non-variant attributes
/// (shared by both [`plan_dressed_concealment`] and [`apply_dressed_visibility`]).
struct EquipmentAttributeOcclusion {
    top_hide: Vec<&'static str>,
    glv_show_cuff: bool,
    dwn_hide: Vec<&'static str>,
    has_sho: bool,
}

impl EquipmentAttributeOcclusion {
    #[allow(clippy::too_many_arguments)]
    fn new(
        met_eqp: Option<EquipmentParameterEntry>,
        glv_eqp: Option<EquipmentParameterEntry>,
        sho_eqp: Option<EquipmentParameterEntry>,
        has_sho: bool,
        body_show_head: bool,
        body_show_hand: bool,
        body_show_leg: bool,
        show_cuff: bool,
    ) -> Self {
        use EquipmentParameterEntry as E;
        let mut top_hide = Vec::new();
        if body_show_hand
            && show_cuff
            && let Some(eqp) = glv_eqp
        {
            hide_glove_attributes(eqp, &mut top_hide);
        }
        if body_show_head
            && let Some(eqp) = met_eqp
            && eqp.flag(E::HEAD_HIDE_NECK)
        {
            top_hide.push("atr_nek");
        }
        let mut dwn_hide = Vec::new();
        if body_show_leg
            && let Some(eqp) = sho_eqp
        {
            hide_boot_attributes(eqp, &mut dwn_hide);
        }
        Self {
            top_hide,
            glv_show_cuff: show_cuff,
            dwn_hide,
            has_sho,
        }
    }

    fn is_hidden(&self, slot_category: u32, name: &str) -> bool {
        match slot_category {
            4 => self.top_hide.contains(&name),
            5 => !self.glv_show_cuff && name == "atr_arm",
            7 => (self.has_sho && name == "atr_leg") || self.dwn_hide.contains(&name),
            _ => false,
        }
    }
}

/// 计算逐件着装场景的遮蔽计划（纯函数，不动模型数据）：规则与合并版
/// [`DressedCharacterData`] 的加载期网格过滤一致（EQP 位语义见
/// [`EquipmentParameterEntry`]），以隐藏标签表达——身体整网格隐藏记
/// `body_hidden_meshes` 下标，top/dwn 皮肤、头发 atr_top、脸部耳/角遮蔽记
/// `body_hidden_attributes` 名单（从默认启用名集合去除后按名过滤，网格粒
/// 度与"任一所需名被隐藏即整网格隐藏"等价；含 EQP byte5 mode 1 的
/// `atr_kam`），`shp_hib` 以 `hair:shape:shp_hib` 诊断记录，耳饰件整件隐藏记
/// `hidden_pieces`，各件的 IMC 变体位映射回该件 MDL 本地 attribute 名得到
/// 启用名单（`sho` 在身时另去除 `dwn` 件的 `atr_leg`）。
///
/// 头部规则（发 41-43/颈 44/耳饰 46-49/耳 50-53）的数据源：默认读 met
/// 条目；top 条目 BodyShowHead（10）关闭时改读 top 条目，且脸部网格整体
/// 隐藏（全身套装遮头）。
pub fn plan_dressed_concealment(
    customize: &CharacterCustomize,
    body: &LoadedModel,
    pieces: &[DressedPieceModel],
) -> DressedConcealmentPlan {
    let garments: Vec<_> = pieces
        .iter()
        .filter(|piece| piece.attach.is_none())
        .map(|piece| Garment {
            item_id: piece.item_id,
            equip_slot_category: piece.equip_slot_category,
            is_accessory: piece.is_accessory,
            imc_mask: piece.imc_mask,
            eqp: piece.eqp,
            meshes: &piece.model.meshes,
        })
        .collect();
    plan_visibility(customize, &body.meshes, &garments).scene
}

/// Only loaded garments participate. The body collection is separate because
/// an explicitly equipped e0001 has the same path as a default body slot.
struct Garment<'a> {
    item_id: u32,
    equip_slot_category: u32,
    is_accessory: bool,
    imc_mask: Option<u16>,
    eqp: Option<EquipmentParameterEntry>,
    meshes: &'a [ModelMesh],
}

/// Retain local mesh decisions alongside the cached renderer's attribute names.
/// Names alone cannot disambiguate two MDLs with different IMC masks.
#[derive(Default)]
struct VisibilityPlan {
    scene: DressedConcealmentPlan,
    body_attribute_meshes: Vec<usize>,
    hair_shapes: Vec<usize>,
    hidden_meshes: Vec<(usize, usize)>,
}

fn plan_visibility(
    customize: &CharacterCustomize,
    body: &[ModelMesh],
    pieces: &[Garment<'_>],
) -> VisibilityPlan {
    use EquipmentParameterEntry as E;

    let piece_in_slot = |category: u32| {
        pieces
            .iter()
            .find(|piece| piece.equip_slot_category == category && !piece.is_accessory)
    };
    let met = piece_in_slot(3);
    let top = piece_in_slot(4);
    let glv = piece_in_slot(5);
    let dwn = piece_in_slot(7);
    let sho = piece_in_slot(8);
    // 耳饰件（slot 9 饰品）：头部条目的种族组耳饰位门控。
    let earring = pieces
        .iter()
        .find(|piece| piece.equip_slot_category == 9 && piece.is_accessory);
    let top_eqp = top.and_then(|piece| piece.eqp);
    // 身体显示位关闭时，对应区域的遮蔽数据改从 top 套装条目解析；条目缺失
    // 按显示处理（同合并版）。
    let body_show_leg = top_eqp.is_none_or(|eqp| eqp.flag(E::BODY_SHOW_LEG));
    let body_show_hand = top_eqp.is_none_or(|eqp| eqp.flag(E::BODY_SHOW_HAND));
    let body_show_head = top_eqp.is_none_or(|eqp| eqp.flag(E::BODY_SHOW_HEAD));
    // 头部遮蔽数据源（发/颈/耳饰/耳）：BodyShowHead 关闭时改读 top 条目。
    let head_eqp = if body_show_head {
        met.and_then(|piece| piece.eqp)
    } else {
        top_eqp
    };

    let hand_source = if body_show_hand {
        glv.and_then(|piece| piece.eqp)
    } else {
        top_eqp
    };
    let show_cuff = glove_cuff_visible(top_eqp, hand_source);
    let mut top_skin_hide = Vec::new();
    if let Some(source) = hand_source {
        hide_glove_attributes(source, &mut top_skin_hide);
    }

    let mut dwn_skin_hide: Vec<&'static str> = Vec::new();
    let (dwn_source, sho_source) = if body_show_leg {
        (
            dwn.and_then(|piece| piece.eqp),
            sho.and_then(|piece| piece.eqp),
        )
    } else {
        (top_eqp, top_eqp)
    };
    let leg_show_foot = dwn_source.is_none_or(|eqp| eqp.flag(E::LEG_SHOW_FOOT));
    let hide_body_dwn = dwn.is_some() || (top.is_some() && !body_show_leg);
    let hide_body_glv = glv.is_some() || (top.is_some() && !body_show_hand);
    let hide_body_sho = sho.is_some() || ((dwn.is_some() || top.is_some()) && !leg_show_foot);
    if let Some(source) = dwn_source {
        if source.flag(E::LEG_HIDE_KNEE_PADS) {
            dwn_skin_hide.push("atr_hiz");
        }
        if source.flag(E::LEG_HIDE_SHORT_BOOT) || source.flag(E::LEG_HIDE_HALF_BOOT) {
            dwn_skin_hide.push("atr_sne");
        }
    }
    if let Some(source) = sho_source {
        hide_boot_attributes(source, &mut dwn_skin_hide);
    }

    let mut hair_hide_scalp = false;
    let mut hair_hide_all = false;
    let hair_mode = head_eqp.and_then(EquipmentParameterEntry::head_hair_mode);
    let hair_hide_kam = hair_mode == Some(1);
    let hair_enable_hib = hair_mode == Some(1);
    let mut face_hide_attributes: Vec<&'static str> = Vec::new();
    let mut zear_hide = false;
    let mut earring_hide = false;
    let mut ear_unsupported = false;
    if let Some(eqp) = head_eqp {
        if eqp.flag(E::HEAD_HIDE_SCALP) {
            hair_hide_scalp = true;
        }
        if eqp.flag(E::HEAD_HIDE_HAIR) && !eqp.flag(E::HEAD_SHOW_HAIR_OVERRIDE) {
            hair_hide_all = true;
        }
        if eqp.flag(E::HEAD_HIDE_NECK) {
            top_skin_hide.push("atr_nek");
        }
        // 耳饰件（slot 9）：角色种族组的耳饰位关闭 → 整件隐藏（无 met 且
        // BodyShowHead 未关闭时 head_eqp 为 None，耳饰恒显示）。
        earring_hide = earring.is_some() && !eqp.flag(customize.earring_eqp_bit());
        // 耳朵几何：按种族机制（脸部 attribute / zear 部件 / 不可隔离记诊断）。
        match customize.ear_concealment() {
            EarConcealment::FaceAttribute(bit, name) => {
                if !eqp.flag(bit) {
                    face_hide_attributes.push(name);
                }
            }
            EarConcealment::ZearPart(bit) => {
                zear_hide = !eqp.flag(bit);
            }
            EarConcealment::Unsupported(bit) => {
                ear_unsupported = !eqp.flag(bit);
            }
            EarConcealment::None => {}
        }
    }
    // 全身套装（top 条目 BodyShowHead 关闭）：脸部网格整体隐藏。
    let face_hide_all = top.is_some() && !body_show_head;
    // 尾部显隐（猫魅/敖龙）：top 条目 ShowTail(13) 或腿部来源（dwn 条目，
    // BodyShowLeg 关闭时改读 top 条目）LegShowTail(22) 任一关闭即隐藏
    // （任一说藏即藏；TT 未规定优先级，取保守交集）。
    let tail_hide = customize.has_tail()
        && (!top_eqp.is_none_or(|eqp| eqp.flag(E::BODY_SHOW_TAIL))
            || !dwn_source.is_none_or(|eqp| eqp.flag(E::LEG_SHOW_TAIL)));

    let mut result = VisibilityPlan::default();
    let plan = &mut result.scene;
    fn record_note(plan: &mut DressedConcealmentPlan, note: String) {
        if !plan.hidden_notes.contains(&note) {
            plan.hidden_notes.push(note);
        }
    }
    fn push_hidden_attribute(plan: &mut DressedConcealmentPlan, name: &str) {
        let owned = name.to_string();
        if !plan.body_hidden_attributes.contains(&owned) {
            plan.body_hidden_attributes.push(owned);
        }
    }

    for (index, mesh) in body.iter().enumerate() {
        let region = classify_dressed_body_mesh(mesh);
        if let Some(note) = replaced_default_region(region, top.is_some(), hide_body_dwn) {
            plan.body_hidden_meshes.push(index);
            record_note(plan, note.to_string());
            continue;
        }
        match region {
            DressedBodyRegion::TopSkin => {
                for name in submesh_zipped_attribute_names(mesh) {
                    if top_skin_hide.contains(&name) {
                        result.body_attribute_meshes.push(index);
                        push_hidden_attribute(plan, name);
                        record_note(plan, format!("top:skin:{name}"));
                    }
                }
            }
            DressedBodyRegion::DwnSkin => {
                for name in submesh_zipped_attribute_names(mesh) {
                    if dwn_skin_hide.contains(&name) {
                        result.body_attribute_meshes.push(index);
                        push_hidden_attribute(plan, name);
                        record_note(plan, format!("dwn:skin:{name}"));
                    }
                }
            }
            DressedBodyRegion::BodySho if hide_body_sho => {
                plan.body_hidden_meshes.push(index);
                record_note(plan, "sho:body".to_string());
            }
            DressedBodyRegion::BodyGlv if hide_body_glv => {
                plan.body_hidden_meshes.push(index);
                record_note(plan, "glv:body".to_string());
            }
            DressedBodyRegion::Hair => {
                if hair_hide_all {
                    plan.body_hidden_meshes.push(index);
                    record_note(plan, "hair:all".to_string());
                } else if hair_hide_scalp
                    && submesh_zipped_attribute_names(mesh).contains(&"atr_top")
                {
                    result.body_attribute_meshes.push(index);
                    push_hidden_attribute(plan, "atr_top");
                    record_note(plan, "hair:atr_top".to_string());
                } else if hair_hide_kam && submesh_zipped_attribute_names(mesh).contains(&"atr_kam")
                {
                    result.body_attribute_meshes.push(index);
                    push_hidden_attribute(plan, "atr_kam");
                    record_note(plan, "hair:atr_kam".to_string());
                } else if hair_enable_hib && mesh_has_named_shape(mesh, "shp_hib") {
                    result.hair_shapes.push(index);
                    record_note(plan, "hair:shape:shp_hib".to_string());
                }
            }
            DressedBodyRegion::Face => {
                if face_hide_all {
                    plan.body_hidden_meshes.push(index);
                    record_note(plan, "face:all".to_string());
                } else {
                    for name in submesh_zipped_attribute_names(mesh) {
                        if face_hide_attributes.contains(&name) {
                            result.body_attribute_meshes.push(index);
                            push_hidden_attribute(plan, name);
                            record_note(plan, format!("face:{name}"));
                        }
                    }
                }
            }
            DressedBodyRegion::Zear if zear_hide => {
                plan.body_hidden_meshes.push(index);
                record_note(plan, "zear:all".to_string());
            }
            DressedBodyRegion::Tail if tail_hide => {
                plan.body_hidden_meshes.push(index);
                record_note(plan, "tail:all".to_string());
            }
            _ => {}
        }
    }
    if ear_unsupported {
        // 猫魅耳在脸部基础网格内、无 attribute 隔离（真实探测结论）：不隐藏，
        // 仅记诊断。
        record_note(plan, "face:ear-miqo-unsupported".to_string());
    }

    let sho_visible = sho.is_some() && leg_show_foot;
    let piece_occlusion = EquipmentAttributeOcclusion::new(
        met.and_then(|piece| piece.eqp),
        glv.and_then(|piece| piece.eqp),
        sho_visible.then(|| sho.and_then(|piece| piece.eqp)).flatten(),
        sho_visible,
        body_show_head,
        body_show_hand,
        body_show_leg,
        show_cuff,
    );

    for (piece_index, piece) in pieces.iter().enumerate() {
        let hide_note = if earring_hide && piece.is_accessory && piece.equip_slot_category == 9 {
            Some("ear:gear")
        } else if !piece.is_accessory {
            match piece.equip_slot_category {
                3 if top.is_some() && !body_show_head => Some("met:gear"),
                EQUIP_SLOT_CATEGORY_FACEWEAR if top.is_some() && !body_show_head => {
                    Some("facewear:gear")
                }
                5 if top.is_some() && !body_show_hand => Some("glv:gear"),
                7 if top.is_some() && !body_show_leg => Some("dwn:gear"),
                8 if (dwn.is_some() || top.is_some()) && !leg_show_foot => Some("sho:gear"),
                _ => None,
            }
        } else {
            None
        };
        let hide_piece = hide_note.is_some();
        // 按 MDL attribute 名映射 IMC 变体位（A..J -> bits 0..9），非变体位
        // （atr_lod/atr_ude/atr_hij/atr_arm 等）不受 IMC 误杀，仅服从跨件 EQP
        // 遮挡规则；IMC 缺失 → 所有变体位启用。
        let mut enabled = Vec::new();
        for (mesh_index, mesh) in piece.meshes.iter().enumerate() {
            if hide_piece {
                result.hidden_meshes.push((piece_index, mesh_index));
                continue;
            }
            let Some(submesh) = &mesh.submesh else {
                continue;
            };
            let imc_mask = submesh.imc_attribute_mask.or(piece.imc_mask);
            let mut visible = true;
            for (_bit, name) in submesh.attribute_entries() {
                if piece_occlusion.is_hidden(piece.equip_slot_category, name) {
                    visible = false;
                    match piece.equip_slot_category {
                        4 => record_note(plan, format!("top-gear:{name}")),
                        7 => record_note(plan, format!("dwn-gear:{name}")),
                        _ => {}
                    }
                    continue;
                }
                if !is_attribute_enabled_by_imc(name, imc_mask) {
                    visible = false;
                } else if !enabled.iter().any(|existing| existing == name) {
                    enabled.push(name.to_string());
                }
            }
            if !visible {
                result.hidden_meshes.push((piece_index, mesh_index));
            }
        }
        // 跨件规则：可见 sho 在身时记录 dwn-gear:atr_leg（保留既有诊断行为）。
        if !hide_piece && piece.equip_slot_category == 7 && sho_visible {
            record_note(plan, "dwn-gear:atr_leg".to_string());
        }
        plan.piece_enabled_attributes
            .push(((piece.equip_slot_category, piece.item_id), enabled));
        // 整件隐藏（头部条目耳饰位门控或套装槽位关闭）。
        if let Some(note) = hide_note {
            plan.hidden_pieces
                .push((piece.equip_slot_category, piece.item_id));
            record_note(plan, note.to_string());
        }
    }

    result
}

/// 着装合并的身体区域判定。身体网格按 `mesh.path` 识别（小衣 e0001 / 裸肤
/// e0000 装备域路径 + `/obj/hair/` 头发 + `/obj/face/` 脸 + `/obj/tail/` 尾 +
/// `/obj/zear/` 兔耳；布料/皮肤按内嵌材质名 `b0001` 区分，同
/// [`close_bare_limb_junctions`] 的判定）。跨族回退件路径含回退 race
/// code，但 `e0001_top` 等标记段不变。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DressedBodyRegion {
    TopCloth,
    TopSkin,
    DwnCloth,
    DwnSkin,
    BodySho,
    BodyGlv,
    Hair,
    Face,
    Tail,
    Zear,
    Other,
}

// Call only for the default body collection. An explicitly equipped e0001 has the
// same MDL path and belongs to the equipment collection.
fn replaced_default_region(
    region: DressedBodyRegion,
    top: bool,
    dwn: bool,
) -> Option<&'static str> {
    match region {
        DressedBodyRegion::TopSkin | DressedBodyRegion::TopCloth if top => Some("top:body"),
        DressedBodyRegion::DwnSkin | DressedBodyRegion::DwnCloth if dwn => Some("dwn:body"),
        _ => None,
    }
}

fn classify_dressed_body_mesh(mesh: &ModelMesh) -> DressedBodyRegion {
    let path = mesh.path.as_str();
    if path.contains("/obj/hair/") {
        return DressedBodyRegion::Hair;
    }
    if path.contains("/obj/face/") {
        return DressedBodyRegion::Face;
    }
    if path.contains("/obj/tail/") {
        return DressedBodyRegion::Tail;
    }
    if path.contains("/obj/zear/") {
        return DressedBodyRegion::Zear;
    }
    let is_skin = mesh.material_name.contains("b0001");
    if path.contains("e0001_top") {
        return if is_skin {
            DressedBodyRegion::TopSkin
        } else {
            DressedBodyRegion::TopCloth
        };
    }
    if path.contains("e0001_dwn") {
        return if is_skin {
            DressedBodyRegion::DwnSkin
        } else {
            DressedBodyRegion::DwnCloth
        };
    }
    if path.contains("e0001_sho") || path.contains("e0000_sho") {
        return DressedBodyRegion::BodySho;
    }
    if path.contains("e0000_glv") {
        return DressedBodyRegion::BodyGlv;
    }
    DressedBodyRegion::Other
}

/// submesh 的 attribute 名集合（`attribute_names` 与掩码置位按位升序 zip
/// 对应，同 [`character_enabled_attribute_names`] 的判读）。
fn submesh_zipped_attribute_names(mesh: &ModelMesh) -> Vec<&str> {
    let Some(submesh) = &mesh.submesh else {
        return Vec::new();
    };
    submesh.attribute_entries().map(|(_, name)| name).collect()
}

fn mesh_has_named_shape(mesh: &ModelMesh, name: &str) -> bool {
    mesh.shape_targets
        .iter()
        .any(|target| target.shape.name.as_deref() == Some(name))
}

fn apply_named_shape(mesh: &mut ModelMesh, name: &str) -> bool {
    let mask = mesh
        .shape_targets
        .iter()
        .filter(|target| target.shape.name.as_deref() == Some(name))
        .fold(0_u32, |mask, target| mask | target.shape.shape_index_mask);
    if mask == 0 {
        return false;
    }
    mesh.vertices = model_mesh_vertices_with_shape_mask(mesh, Some(mask));
    true
}

/// 着装可见性落地：按网格过滤（合并后 attribute 名在装备/身体间全局冲突
/// ——如 atr_ude 两边都有——按名启用表是全局的、无法表达槽位差异），返回
/// 身体遮蔽诊断记录。
///
/// 规则（EQP 位语义见 [`EquipmentParameterEntry`]；身体 attribute 名为真实
/// 数据探测结论：top 皮肤 atr_ude 上臂（肩→肘）/atr_hij 前臂（肘→腕）/atr_nek 颈，
/// dwn 皮肤 atr_hiz 膝/atr_sne 小腿踝，e0000 裸肤手足无 attribute；人族耳 atr_mim、
/// 敖龙角 atr_hrn 在脸部 MDL）：
/// - top 装备：替换默认 BodyTop 的全部网格（布料和皮肤）。默认前臂遮蔽（HandHideForearm→atr_hij、HandHideElbow+Forearm→
///   atr_ude+atr_hij）默认读 glv 条目，top 条目 BodyShowHand 关闭时改读 top 条目。
///   BodyShowLeg/BodyShowHand/BodyShowHead 关闭时一并隐藏对应默认身体与已穿戴散件。
///   猫魅/敖龙的尾（`/obj/tail/` 网格）在 top 条目 ShowTail 关闭时丢弃。
/// - glv 装备：丢弃全部 e0000_glv 裸肤手网格（露指手套自带皮肤网格）。
/// - dwn 装备：替换默认 BodyDwn 的全部网格。空槽默认腿部皮肤按来源条目
///   LegHideKneePads→atr_hiz、LegHideShortBoot|LegHideHalfBoot→atr_sne，加
///   sho 条目 FootHideKnee(+Calf)→atr_hiz、FootHideCalf→atr_sne；top 条目
///   BodyShowLeg 关闭时两者都改读 top 条目。腿部来源 LegShowFoot 关闭时隐藏默认
///   足部网格及已穿戴 sho 装备。可见 sho 装备时额外丢弃 dwn 装备自身
///   的 atr_leg 子网格（裤脚塞靴）。尾部另受腿部来源（dwn 条目，
///   BodyShowLeg 关闭时改读 top 条目）LegShowTail 关闭影响；top/腿任一
///   关闭即隐藏。
/// - sho 装备：丢弃全部 e0001_sho/e0000_sho 网格。
/// - met 装备：身体不动；HeadHideScalp→丢弃带 atr_top 的头发子网格；
///   EQP byte5 mode 1→丢弃带 atr_kam 的头发子网格并启用 shp_hib；
///   HeadHideHair 且无 HeadShowHairOverride→丢弃全部头发网格，
///   HeadHideNeck→top 皮肤 atr_nek；耳饰位（46-49，按种族分组）关闭时丢弃
///   耳饰件（slot 9 饰品）网格；耳部位（50-53）关闭时按种族机制丢弃脸部
///   耳/角子网格（atr_mim/atr_hrn）或维埃拉 zear 部件网格（猫魅耳在脸部
///   基础网格内无法隔离，仅记诊断不隐藏）。top 条目 BodyShowHead 关闭时
///   上述头部规则（发/颈/耳饰/耳）全部改读 top 条目，且脸部网格整体丢弃
///   （全身套装遮头）。
/// - 每件装备再按自身 IMC 条目 attribute 位裁剪变体子网格（位是该件 MDL
///   本地表序，数值比较仅在同 MDL 内有效）；IMC 缺失 → 全显示。
pub(super) fn apply_dressed_visibility(
    meshes: &mut Vec<ModelMesh>,
    body_mesh_count: usize,
    pieces: &[DressedPieceLoad],
    customize: &CharacterCustomize,
) -> Vec<String> {
    let garments: Vec<_> = pieces
        .iter()
        .map(|piece| Garment {
            item_id: piece.item_id,
            equip_slot_category: piece.equip_slot_category,
            is_accessory: piece.is_accessory,
            imc_mask: piece.imc_mask,
            eqp: piece.eqp,
            meshes: &meshes[piece.mesh_start..piece.mesh_end],
        })
        .collect();
    let plan = plan_visibility(customize, &meshes[..body_mesh_count], &garments);
    let mut dropped = vec![false; meshes.len()];
    for index in plan
        .scene
        .body_hidden_meshes
        .into_iter()
        .chain(plan.body_attribute_meshes)
    {
        dropped[index] = true;
    }
    for (piece, mesh) in plan.hidden_meshes {
        dropped[pieces[piece].mesh_start + mesh] = true;
    }
    for index in plan.hair_shapes {
        apply_named_shape(&mut meshes[index], "shp_hib");
    }
    let mut flags = dropped.into_iter();
    meshes.retain(|_| !flags.next().unwrap());
    plan.scene.hidden_notes
}

/// Unfiltered base body component of a dressed actor (face, hair, base body,
/// tail, zear) retained by [`crate::scene::actor::ActorWardrobe`] so single-slot
/// equipment swaps never re-read or re-decode body meshes/textures.
pub(crate) struct RawActorBody {
    pub(crate) materials: Vec<crate::assets::model::ModelMaterial>,
    pub(crate) textures: Vec<crate::assets::model::ModelTexture>,
    pub(crate) texture_ids: Vec<crate::assets::AssetId>,
    pub(crate) meshes: Vec<ModelMesh>,
    pub(crate) loaded_paths: Vec<String>,
    pub(crate) load_diagnostics: Vec<ModelLoadDiagnostic>,
    pub(crate) skeleton: Option<ModelSkeleton>,
    pub(crate) eqp_table: Option<EquipmentParameterTable>,
}

/// Unfiltered single equipment slot component retained by
/// [`crate::scene::actor::ActorWardrobe`] so swapping one slot reuses every
/// other slot's decoded geometry, materials, and texture payload fingerprints.
pub(crate) struct RawEquipmentPiece {
    pub(crate) piece: DressedEquipmentPiece,
    pub(crate) is_accessory: bool,
    pub(crate) materials: Vec<crate::assets::model::ModelMaterial>,
    pub(crate) textures: Vec<crate::assets::model::ModelTexture>,
    pub(crate) texture_ids: Vec<crate::assets::AssetId>,
    pub(crate) meshes: Vec<ModelMesh>,
    pub(crate) imc_mask: Option<u16>,
    pub(crate) eqp: Option<EquipmentParameterEntry>,
    pub(crate) loaded_paths: Vec<String>,
    pub(crate) load_diagnostics: Vec<ModelLoadDiagnostic>,
}

/// Decoded shared material texture arrays cached across incremental slot swaps
/// (`tile_norm_array`, `tile_orb_array`, `sphere_map_array`, etc.).
#[derive(Default)]
pub(crate) struct SharedMaterialArrayCache {
    entries: HashMap<String, (crate::assets::model::ModelTexture, crate::assets::AssetId)>,
}

pub(crate) async fn load_raw_actor_body_async<R: AsyncResource + ?Sized>(
    resource: &R,
    customize: &CharacterCustomize,
    name: &str,
    appearance: Option<&CharacterAppearanceColors>,
) -> anyhow::Result<RawActorBody> {
    let mut load_diagnostics = Vec::new();
    let mut loaded_paths = Vec::new();
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let staining = StainingTemplates::disabled([0, 0]);

    let parts = character_part_paths(customize);
    let geometry =
        ReadLayer::fetch(resource, parts.iter().map(|part| part.model_path.clone())).await;
    let body_res = &geometry;
    for part in parts {
        let mut model_candidates = vec![part.model_path.clone()];
        model_candidates.extend(part.alternate_model_paths.clone());
        let context = ModelPathContext::Character(CharacterModelPathContext {
            customize: *customize,
            part: part.kind,
            model_candidates,
        });
        let materials_before = materials.len();
        let result = load_model_meshes_from_async_resource(
            body_res,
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
                if let Some(appearance) = appearance {
                    let decal_texture = load_character_decal_texture_from_async_resource(
                        body_res,
                        customize.face_paint,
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

    let eqp_table = load_equipment_parameter_table_from_async_resource(
        resource,
        &mut loaded_paths,
        &mut load_diagnostics,
    )
    .await;
    let mut skeleton = load_optional_skeleton_from_async_resource(
        resource,
        &character_skeleton_path(customize.race_code()),
        name,
    )
    .await;
    if let Some(skeleton) = &mut skeleton {
        attach_body_scaling_from_async_resource(resource, customize, skeleton).await;
    }

    let texture_ids = textures
        .iter()
        .map(crate::assets::store::texture_payload_id)
        .collect();
    Ok(RawActorBody {
        materials,
        textures,
        texture_ids,
        meshes,
        loaded_paths,
        load_diagnostics,
        skeleton,
        eqp_table,
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn load_raw_equipment_piece_async<R: AsyncResource + ?Sized>(
    resource: &R,
    piece: &DressedEquipmentPiece,
    race_code: u16,
    appearance: Option<&CharacterAppearanceColors>,
    staining: &StainingTemplates,
    eqp_table: Option<&EquipmentParameterTable>,
) -> anyhow::Result<RawEquipmentPiece> {
    let Some(slot) = equipment_slot_info(piece.equip_slot_category) else {
        anyhow::bail!(
            "equip slot category {} has no equipment model",
            piece.equip_slot_category
        );
    };
    let model_main = PackedEquipmentModelId::from_raw(piece.model_main);
    anyhow::ensure!(
        model_main.set_id != 0,
        "equipment modelMain {} has zero set id",
        piece.model_main
    );

    let mut load_diagnostics = Vec::new();
    let mut loaded_paths = Vec::new();
    let mut materials = Vec::new();
    let mut textures = Vec::new();
    let mut meshes = Vec::new();
    let mut color_table_sources = HashMap::new();
    let mut imc_cache = HashMap::new();

    let imc_entry = load_imc_entry_from_async_resource(
        resource,
        &mut imc_cache,
        model_main,
        slot,
        &mut loaded_paths,
        &mut load_diagnostics,
        true,
    )
    .await;
    let piece_staining = staining_templates_for_piece(staining, piece.stain_ids);
    let result = load_model_meshes_from_async_resource(
        resource,
        ModelPathContext::Equipment(EquipmentModelPathContext {
            model: model_main,
            slot,
            race_id: race_code,
            imc_entry,
            strip_embedded_human_skin: false,
        }),
        &piece_staining,
        &mut loaded_paths,
        &mut materials,
        &mut textures,
        &mut meshes,
        &mut color_table_sources,
    )
    .await;
    if let Err(failure) = result {
        return Err(failure.into_error());
    }
    if let Some(model_sub) =
        (piece.model_sub != 0).then(|| PackedEquipmentModelId::from_raw(piece.model_sub))
        && model_sub.raw != model_main.raw
    {
        let sub_entry = load_imc_entry_from_async_resource(
            resource,
            &mut imc_cache,
            model_sub,
            slot,
            &mut loaded_paths,
            &mut load_diagnostics,
            true,
        )
        .await;
        if let Err(failure) = load_model_meshes_from_async_resource(
            resource,
            ModelPathContext::Equipment(EquipmentModelPathContext {
                model: model_sub,
                slot,
                race_id: race_code,
                imc_entry: sub_entry,
                strip_embedded_human_skin: false,
            }),
            &piece_staining,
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
    if let Some(appearance) = appearance {
        apply_character_appearance_to_materials(&mut materials, appearance, None);
    }

    let texture_ids = textures
        .iter()
        .map(crate::assets::store::texture_payload_id)
        .collect();
    let mut stored_piece = piece.clone();
    stored_piece.stain_ids = normalize_stain_ids(piece.stain_ids);
    Ok(RawEquipmentPiece {
        piece: stored_piece,
        is_accessory: slot.is_accessory,
        materials,
        textures,
        texture_ids,
        meshes,
        imc_mask: imc_entry.map(|entry| entry.attribute_mask()),
        eqp: if slot.is_accessory || is_facewear_equip_slot_category(piece.equip_slot_category) {
            None
        } else {
            eqp_table.and_then(|table| table.entry(model_main.set_id))
        },
        loaded_paths,
        load_diagnostics,
    })
}

/// Merge a cached [`RawActorBody`] and an ordered list of [`RawEquipmentPiece`]s
/// into a [`DressedCharacterData`] plus precomputed per-texture [`AssetId`]s,
/// matching [`load_dressed_model`] (`DressedBindSpace::Model`) identically while
/// skipping all body and unchanged-slot decoding and texture hashing.
pub(crate) async fn merge_raw_dressed_model_async<R: AsyncResource + ?Sized>(
    resource: &R,
    customize: &CharacterCustomize,
    name: &str,
    body: &RawActorBody,
    pieces: &[&RawEquipmentPiece],
    shared_arrays: &mut SharedMaterialArrayCache,
) -> anyhow::Result<(DressedCharacterData, Vec<crate::assets::AssetId>)> {
    let mut load_diagnostics = body.load_diagnostics.clone();
    let mut loaded_paths = body.loaded_paths.clone();
    let mut materials = body.materials.clone();
    let mut textures = body.textures.clone();
    let mut texture_ids = body.texture_ids.clone();
    let mut meshes = body.meshes.clone();
    let body_mesh_count = meshes.len();

    let mut path_to_texture: HashMap<String, usize> = textures
        .iter()
        .enumerate()
        .map(|(i, tex)| (tex.path.clone(), i))
        .collect();

    let mut loaded_pieces = Vec::with_capacity(pieces.len());
    for raw in pieces {
        for path in &raw.loaded_paths {
            push_loaded_path(&mut loaded_paths, path.clone());
        }
        load_diagnostics.extend(raw.load_diagnostics.iter().cloned());

        let mut tex_map = Vec::with_capacity(raw.textures.len());
        for (tex, &tex_id) in raw.textures.iter().zip(raw.texture_ids.iter()) {
            if let Some(&existing_index) = path_to_texture.get(&tex.path)
                && (textures[existing_index].cube_mips.is_empty()
                    || tex.kind == crate::assets::model::ModelTextureKind::Environment)
            {
                textures[existing_index].kind =
                    merge_texture_kind(textures[existing_index].kind, tex.kind, false);
                tex_map.push(existing_index);
            } else {
                let index = textures.len();
                path_to_texture.entry(tex.path.clone()).or_insert(index);
                textures.push(tex.clone());
                texture_ids.push(tex_id);
                tex_map.push(index);
            }
        }

        let material_start = materials.len();
        for mat in &raw.materials {
            let mut remapped = mat.clone();
            remapped.slot = materials.len();
            remapped.remap_texture_indices(&tex_map);
            materials.push(remapped);
        }
        let material_end = materials.len();

        let mesh_start = meshes.len();
        for mesh in &raw.meshes {
            let mut remapped = mesh.clone();
            remapped.material_slot += material_start;
            meshes.push(remapped);
        }
        let mesh_end = meshes.len();

        loaded_pieces.push(DressedPieceLoad {
            item_id: raw.piece.item_id,
            equip_slot_category: raw.piece.equip_slot_category,
            is_accessory: raw.is_accessory,
            mesh_start,
            mesh_end,
            material_start,
            material_end,
            imc_mask: raw.imc_mask,
            eqp: raw.eqp,
        });
    }

    // Pre-seed any previously decoded shared arrays (tile_norm_array, tile_orb_array,
    // sphere_map_array) so `attach_shared_material_arrays_from_async_resource` hits
    // in-memory textures without VFS I/O or TEX decoding.
    let pre_array_len = textures.len();
    for (path, (tex, tex_id)) in &shared_arrays.entries {
        if !path_to_texture.contains_key(path) {
            let index = textures.len();
            path_to_texture.insert(path.clone(), index);
            textures.push(tex.clone());
            texture_ids.push(*tex_id);
        }
    }
    let before_attach = textures.len();
    attach_shared_material_arrays_from_async_resource(
        resource,
        &mut materials,
        &mut textures,
        &mut loaded_paths,
    )
    .await;
    for tex in &textures[before_attach..] {
        let id = crate::assets::store::texture_payload_id(tex);
        texture_ids.push(id);
        shared_arrays
            .entries
            .entry(tex.path.clone())
            .or_insert_with(|| (tex.clone(), id));
    }
    // Trim any pre-seeded shared arrays not referenced by any material so the
    // texture array stays identical to a fresh `load_dressed_model`.
    if textures.len() > pre_array_len {
        let mut referenced = vec![false; textures.len()];
        for index in 0..pre_array_len {
            referenced[index] = true;
        }
        for mat in &materials {
            for &idx in &mat.texture_indices {
                if let Some(flag) = referenced.get_mut(idx) {
                    *flag = true;
                }
            }
            for opt in [
                mat.texture_arrays.tile_normal,
                mat.texture_arrays.tile_orb,
                mat.texture_arrays.detail_diffuse,
                mat.texture_arrays.detail_normal,
                mat.texture_arrays.sphere_map,
            ] {
                if let Some(idx) = opt
                    && let Some(flag) = referenced.get_mut(idx)
                {
                    *flag = true;
                }
            }
        }
        if referenced.iter().any(|&used| !used) {
            let mut remap = vec![0usize; textures.len()];
            let mut new_textures = Vec::with_capacity(textures.len());
            let mut new_ids = Vec::with_capacity(texture_ids.len());
            for (old_idx, (tex, id)) in textures.into_iter().zip(texture_ids).enumerate() {
                if referenced[old_idx] {
                    remap[old_idx] = new_textures.len();
                    new_textures.push(tex);
                    new_ids.push(id);
                }
            }
            for mat in &mut materials {
                mat.remap_texture_indices(&remap);
            }
            textures = new_textures;
            texture_ids = new_ids;
        }
    }

    if meshes.is_empty() {
        return Err(anyhow::anyhow!("{name} has no renderable model meshes"));
    }

    let hidden_body_attributes = apply_dressed_visibility(
        &mut meshes,
        body_mesh_count,
        &loaded_pieces,
        customize,
    );

    let equipment_material_ranges = loaded_pieces
        .iter()
        .map(|piece| EquipmentMaterialRange {
            item_id: piece.item_id,
            equip_slot_category: piece.equip_slot_category,
            material_start: piece.material_start,
            material_end: piece.material_end,
        })
        .collect();

    Ok((
        DressedCharacterData {
            model: LoadedModel {
                item_id: 0,
                item_name: name.to_owned(),
                model_main: PackedModelId::from_raw(u64::from(customize.race_code())),
                model_sub: None,
                stain_ids: [0, 0],
                load_diagnostics,
                loaded_paths,
                bounds: calculate_model_bounds(&meshes),
                materials,
                textures,
                meshes,
            },
            equipment_material_ranges,
            hidden_body_attributes,
        },
        texture_ids,
    ))
}
