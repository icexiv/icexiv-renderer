//! 家具/庭具（housing）模型与目录的数据层基础。
//!
//! 语义来源（均已核实）：
//! - EXD→物品映射：ffxiv-datamining-cn `HousingFurniture.csv`（室内家具，行 key
//!   从 196608 起，Item 在第 7 列）与 `HousingYardObject.csv`（庭具，行 key 从
//!   131072 起，Item 在第 6 列）；`ModelKey` 列即模型 id，Item 为 0 的行无物品。
//! - 模型路径与 SGB 字符串区提取：xivModdingFramework `Housing.cs`
//!   （`GetFurnitureAssets` / `GetAdditionalAssets`）。家具模型不是直接的 MDL，
//!   而是 SGB 资源，内部字符串区列出引用的 MDL、关联 SGB 与其他文件
//!   （.mtrl/.tex 等）。

pub(crate) mod collision;

use glam::{EulerRot, Mat4, Quat};
use serde::{Deserialize, Serialize};

pub const FURNITURE_CATALOG_SCHEMA_VERSION: u32 = 1;

/// 家具模型类别：室内家具或庭具。决定 SGB 根路径与目录条目归属。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FurnitureModelKind {
    Indoor,
    Outdoor,
}

impl FurnitureModelKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Indoor => "indoor",
            Self::Outdoor => "outdoor",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Indoor => "室内家具",
            Self::Outdoor => "庭具",
        }
    }
}

/// 家具/庭具的 SGB 资源路径（依据 xivModdingFramework `Housing.GetFurnitureAssets`）。
/// `model_key` 是 HousingFurniture/HousingYardObject 的 ModelKey。
pub fn furniture_sgb_path(kind: FurnitureModelKind, model_key: u16) -> String {
    let (root, file_prefix) = match kind {
        FurnitureModelKind::Indoor => ("bgcommon/hou/indoor/general", "fun_b0_m"),
        FurnitureModelKind::Outdoor => ("bgcommon/hou/outdoor/general", "gar_b0_m"),
    };
    format!("{root}/{model_key:04}/asset/{file_prefix}{model_key:04}.sgb")
}

/// SGB 字符串区提取出的资源路径，按扩展名分类。路径统一为小写正斜杠。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SgbAssetPaths {
    /// 含 `.mdl` 的路径：家具本体与替换部件模型。
    pub models: Vec<String>,
    /// 含 `.sgb` 的路径：关联 SGB，需要递归提取。
    pub related_sgbs: Vec<String>,
    /// 含 `.avfx` 的路径：SGB 挂载的 VFX 资源。
    pub vfx: Vec<String>,
    /// 其余含 `.` 的路径：.mtrl/.tex 等引用文件。
    pub others: Vec<String>,
}

/// 将 SGB 实例的 TRS 变换合成为列主序 `Mat4`（对齐原生 Win32 SGB ZYX 欧拉角顺序）。
pub(crate) fn sgb_instance_matrix(transform: icexiv_data::sgb::Transform) -> Mat4 {
    let [x, y, z] = transform.rotation;
    Mat4::from_scale_rotation_translation(
        transform.scale.into(),
        Quat::from_euler(EulerRot::ZYX, z, y, x),
        transform.translation.into(),
    )
}

/// 家具 SGB 递归展开后的单个 BG 模型实例（含父级 SharedGroup 复合后的根 SGB 空间变换）。
#[derive(Clone, Debug, PartialEq)]
pub struct FurnitureSgbModelInstance {
    pub path: String,
    pub transform: Mat4,
}

/// 家具 SGB 递归展开后的单个 VFX 实例（含父级 SharedGroup 复合后的根 SGB 空间变换与元数据）。
#[derive(Clone, Debug, PartialEq)]
pub struct FurnitureSgbVfxInstance {
    pub path: String,
    pub local_transform: Mat4,
    pub soft_particle_fade_range: f32,
    pub color: [u8; 4],
    pub is_auto_play: bool,
    pub is_no_far_clip: bool,
    pub fade_near_start: f32,
    pub fade_near_end: f32,
    pub fade_far_start: f32,
    pub fade_far_end: f32,
    pub z_correct: f32,
    pub speed: f32,
}

/// 委托 `icexiv_data::sgb::Sgb` 解析 Win32 SGB1/SCN1 结构并按依赖类型分类资源路径。
/// 路径统一为小写正斜杠；无法解析的输入返回空表而不报错。
pub fn extract_sgb_asset_paths(bytes: &[u8]) -> SgbAssetPaths {
    let mut paths = SgbAssetPaths::default();
    let Ok(sgb) = icexiv_data::sgb::Sgb::parse(bytes) else {
        return paths;
    };
    for dep in sgb.dependencies() {
        let path = normalize_furniture_resource_path(&String::from_utf8_lossy(dep.path));
        if path.is_empty() {
            continue;
        }
        match dep.kind {
            icexiv_data::sgb::DependencyKind::Model => push_unique_path(&mut paths.models, path),
            icexiv_data::sgb::DependencyKind::SharedGroup => {
                push_unique_path(&mut paths.related_sgbs, path);
            }
            icexiv_data::sgb::DependencyKind::Vfx => {
                push_unique_path(&mut paths.vfx, path);
            }
            icexiv_data::sgb::DependencyKind::Collision => {
                if path.contains('.') {
                    push_unique_path(&mut paths.others, path);
                }
            }
        }
    }
    paths
}

/// 家具材质候选路径：SGB 给出的 MDL 路径是精确路径，材质优先按 SGB 引用文件
/// 列表（`sgb_files`，即 [`SgbAssetPaths::others`]）以文件名精确匹配；缺失时按
/// MDL 所在目录推导 `{object_root}/material/...` 兜底。
pub fn furniture_material_candidate_paths(
    model_path: &str,
    material_name: &str,
    sgb_files: &[String],
) -> Vec<String> {
    let mut candidates = Vec::new();
    let normalized_name = normalize_furniture_resource_path(material_name);
    if normalized_name.is_empty() {
        return candidates;
    }

    // 材质名本身可能已是完整路径（bg 模型常见），仅在包含目录前缀且非相对 v####/ 时优先原样尝试。
    if normalized_name.contains('/') && !normalized_name.starts_with('v') {
        push_unique_path(&mut candidates, normalized_name.clone());
    }
    let material_file = normalized_name
        .rsplit('/')
        .next()
        .unwrap_or(normalized_name.as_str());

    for sgb_file in sgb_files {
        let normalized = normalize_furniture_resource_path(sgb_file);
        if normalized.rsplit('/').next() == Some(material_file) {
            push_unique_path(&mut candidates, normalized);
        }
    }

    let normalized_model_path = normalize_furniture_resource_path(model_path);
    if let Some((object_root, _)) = normalized_model_path.split_once("/model/") {
        let material_root = format!("{object_root}/material");
        if normalized_name.starts_with('v') {
            push_unique_path(
                &mut candidates,
                format!("{material_root}/{normalized_name}"),
            );
        }
        push_unique_path(&mut candidates, format!("{material_root}/{material_file}"));
    }
    candidates
}

/// 解析后的 housing EXD 行（CSV 解析在 xtask 侧）。`item_id` 为 0 的行没有
/// 对应物品，构建目录时过滤。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FurnitureHousingRow {
    pub model_key: u16,
    pub item_id: u32,
}

/// 目录构建时按物品 id 查询的展示信息（来自 craft-data）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FurnitureItemInfo {
    pub name: String,
    pub icon: u32,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FurnitureCatalogPackage {
    pub schema_version: u32,
    pub generated_at: String,
    pub game_version: String,
    pub source: String,
    pub counts: FurnitureCatalogCounts,
    pub items: Vec<FurnitureCatalogItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FurnitureCatalogCounts {
    pub items: usize,
    pub indoor: usize,
    pub outdoor: usize,
    /// 物品 id 在 craft-data 中查不到（无法补全名称/图标）而被跳过的行数。
    pub skipped_missing_items: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FurnitureCatalogItem {
    pub id: u32,
    pub kind: FurnitureModelKind,
    pub name: String,
    pub icon: u32,
    pub model_key: u16,
}

/// 由 housing EXD 行构建家具目录：过滤 Item==0 的行，物品名/图标经
/// `item_info` 按物品 id 查询，查不到的行跳过并计数。条目按
/// (kind, model_key) 排序。
pub fn build_furniture_catalog(
    indoor_rows: &[FurnitureHousingRow],
    outdoor_rows: &[FurnitureHousingRow],
    item_info: impl Fn(u32) -> Option<FurnitureItemInfo>,
    generated_at: String,
    game_version: String,
    source: String,
) -> FurnitureCatalogPackage {
    let mut items = Vec::new();
    let mut skipped_missing_items = 0;
    for (kind, rows) in [
        (FurnitureModelKind::Indoor, indoor_rows),
        (FurnitureModelKind::Outdoor, outdoor_rows),
    ] {
        for row in rows {
            if row.item_id == 0 {
                continue;
            }
            let Some(info) = item_info(row.item_id) else {
                skipped_missing_items += 1;
                continue;
            };
            items.push(FurnitureCatalogItem {
                id: row.item_id,
                kind,
                name: info.name,
                icon: info.icon,
                model_key: row.model_key,
            });
        }
    }
    items.sort_by_key(|item| (item.kind, item.model_key));

    let indoor = items
        .iter()
        .filter(|item| item.kind == FurnitureModelKind::Indoor)
        .count();
    let outdoor = items.len() - indoor;
    FurnitureCatalogPackage {
        schema_version: FURNITURE_CATALOG_SCHEMA_VERSION,
        generated_at,
        game_version,
        source,
        counts: FurnitureCatalogCounts {
            items: items.len(),
            indoor,
            outdoor,
            skipped_missing_items,
        },
        items,
    }
}

pub(crate) fn normalize_furniture_resource_path(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let mut parts = Vec::new();
    for part in normalized.trim_start_matches('/').split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            value => parts.push(value),
        }
    }
    parts.join("/").to_ascii_lowercase()
}

fn push_unique_path(paths: &mut Vec<String>, path: String) {
    if !path.is_empty() && !paths.iter().any(|existing| existing == &path) {
        paths.push(path);
    }
}

#[cfg(test)]
pub(crate) enum SyntheticSgbAsset<'a> {
    Background {
        model_path: &'a str,
        collision_path: &'a str,
    },
    SharedGroup {
        path: &'a str,
    },
    Vfx {
        path: &'a str,
        color: [u8; 4],
        is_auto_play: bool,
        speed: f32,
    },
}

#[cfg(test)]
pub(crate) struct SyntheticSgbInstance<'a> {
    pub(crate) translation: [f32; 3],
    pub(crate) rotation: [f32; 3],
    pub(crate) scale: [f32; 3],
    pub(crate) asset: SyntheticSgbAsset<'a>,
}

#[cfg(test)]
pub(crate) fn synthetic_sgb_with_instances(instances: &[SyntheticSgbInstance<'_>]) -> Vec<u8> {
    let group_offset = 84usize;
    let layer_table_offset = 100usize;
    let layer_offset = 104usize;
    let instance_table_offset = 156usize;
    let instance_stride = 96usize;
    let instances_start = instance_table_offset + instances.len() * 4;
    let strings_start = instances_start + instances.len() * instance_stride;

    let mut string_pool = vec![0u8]; // offset 0 = empty NUL string
    let mut alloc_str = |text: &str| -> usize {
        if text.is_empty() {
            return strings_start;
        }
        let pos = strings_start + string_pool.len();
        string_pool.extend_from_slice(text.as_bytes());
        string_pool.push(0);
        pos
    };

    let mut instance_strings = Vec::with_capacity(instances.len());
    for item in instances {
        let offsets = match item.asset {
            SyntheticSgbAsset::Background {
                model_path,
                collision_path,
            } => (alloc_str(model_path), alloc_str(collision_path)),
            SyntheticSgbAsset::SharedGroup { path } => (alloc_str(path), strings_start),
            SyntheticSgbAsset::Vfx { path, .. } => (alloc_str(path), strings_start),
        };
        instance_strings.push(offsets);
    }

    let total_len = strings_start + string_pool.len();
    let mut bytes = vec![0u8; strings_start];

    // SGB1 header (12 bytes)
    bytes[0..4].copy_from_slice(b"SGB1");
    bytes[4..8].copy_from_slice(&(total_len as u32).to_le_bytes());
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());

    // SCN1 header (72 bytes at 12..84)
    bytes[12..16].copy_from_slice(b"SCN1");
    bytes[16..20].copy_from_slice(&72u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&((group_offset - 20) as i32).to_le_bytes());
    bytes[24..28].copy_from_slice(&1u32.to_le_bytes());

    // Group (16 bytes at 84..100)
    bytes[group_offset + 4..group_offset + 8]
        .copy_from_slice(&((strings_start - group_offset) as u32).to_le_bytes());
    bytes[group_offset + 8..group_offset + 12]
        .copy_from_slice(&((layer_table_offset - group_offset) as i32).to_le_bytes());
    bytes[group_offset + 12..group_offset + 16].copy_from_slice(&1u32.to_le_bytes());

    // Layer offset table (4 bytes at 100..104)
    bytes[layer_table_offset..layer_table_offset + 4]
        .copy_from_slice(&((layer_offset - layer_table_offset) as i32).to_le_bytes());

    // Layer (52 bytes at 104..156)
    bytes[layer_offset + 4..layer_offset + 8]
        .copy_from_slice(&((strings_start - layer_offset) as u32).to_le_bytes());
    bytes[layer_offset + 8..layer_offset + 12]
        .copy_from_slice(&((instance_table_offset - layer_offset) as i32).to_le_bytes());
    bytes[layer_offset + 12..layer_offset + 16]
        .copy_from_slice(&(instances.len() as u32).to_le_bytes());

    for (index, item) in instances.iter().enumerate() {
        let inst = instances_start + index * instance_stride;
        let table_pos = instance_table_offset + index * 4;
        bytes[table_pos..table_pos + 4]
            .copy_from_slice(&((inst - instance_table_offset) as i32).to_le_bytes());

        let empty_rel = (strings_start - inst) as u32;
        let (slot0_abs, slot1_abs) = instance_strings[index];
        let slot0 = (slot0_abs - inst) as u32;
        let slot1 = (slot1_abs - inst) as u32;

        bytes[inst + 4..inst + 8].copy_from_slice(&(index as u32 + 1).to_le_bytes());
        bytes[inst + 8..inst + 12].copy_from_slice(&empty_rel.to_le_bytes());
        for (lane, val) in item
            .translation
            .iter()
            .chain(&item.rotation)
            .chain(&item.scale)
            .enumerate()
        {
            let pos = inst + 12 + lane * 4;
            bytes[pos..pos + 4].copy_from_slice(&val.to_le_bytes());
        }
        match item.asset {
            SyntheticSgbAsset::Background { .. } => {
                bytes[inst..inst + 4].copy_from_slice(&1u32.to_le_bytes());
                bytes[inst + 48..inst + 52].copy_from_slice(&slot0.to_le_bytes());
                bytes[inst + 52..inst + 56].copy_from_slice(&slot1.to_le_bytes());
            }
            SyntheticSgbAsset::SharedGroup { .. } => {
                bytes[inst..inst + 4].copy_from_slice(&6u32.to_le_bytes());
                bytes[inst + 48..inst + 52].copy_from_slice(&slot0.to_le_bytes());
            }
            SyntheticSgbAsset::Vfx {
                color,
                is_auto_play,
                speed,
                ..
            } => {
                bytes[inst..inst + 4].copy_from_slice(&4u32.to_le_bytes());
                bytes[inst + 48..inst + 52].copy_from_slice(&slot0.to_le_bytes());
                bytes[inst + 60..inst + 64].copy_from_slice(&color);
                bytes[inst + 64] = u8::from(is_auto_play);
                bytes[inst + 88..inst + 92].copy_from_slice(&speed.to_le_bytes());
            }
        }
    }

    bytes.extend_from_slice(&string_pool);
    bytes
}

/// 构造符合 Win32 SGB1/SCN1 格式的最小合成 SGB 二进制，供本模块与加载链测试共用。
#[cfg(test)]
pub(crate) fn synthetic_sgb(entries: &[&str]) -> Vec<u8> {
    let group_offset = 84usize;
    let layer_table_offset = 100usize;
    let layer_offset = 104usize;
    let instance_table_offset = 156usize;
    let instance_stride = 56usize;
    let instances_start = instance_table_offset + entries.len() * 4;
    let strings_start = instances_start + entries.len() * instance_stride;

    let mut string_pool = vec![0u8]; // offset 0 = empty NUL string
    let mut entry_string_offsets = Vec::with_capacity(entries.len());
    for entry in entries {
        let pos = strings_start + string_pool.len();
        string_pool.extend_from_slice(entry.as_bytes());
        string_pool.push(0);
        entry_string_offsets.push(pos);
    }

    let total_len = strings_start + string_pool.len();
    let mut bytes = vec![0u8; strings_start];

    // SGB1 header (12 bytes)
    bytes[0..4].copy_from_slice(b"SGB1");
    bytes[4..8].copy_from_slice(&(total_len as u32).to_le_bytes());
    bytes[8..12].copy_from_slice(&1u32.to_le_bytes());

    // SCN1 header (72 bytes at 12..84)
    bytes[12..16].copy_from_slice(b"SCN1");
    bytes[16..20].copy_from_slice(&72u32.to_le_bytes());
    bytes[20..24].copy_from_slice(&((group_offset - 20) as i32).to_le_bytes());
    bytes[24..28].copy_from_slice(&1u32.to_le_bytes());

    // Group (16 bytes at 84..100)
    bytes[group_offset + 4..group_offset + 8]
        .copy_from_slice(&((strings_start - group_offset) as u32).to_le_bytes());
    bytes[group_offset + 8..group_offset + 12]
        .copy_from_slice(&((layer_table_offset - group_offset) as i32).to_le_bytes());
    bytes[group_offset + 12..group_offset + 16].copy_from_slice(&1u32.to_le_bytes());

    // Layer offset table (4 bytes at 100..104)
    bytes[layer_table_offset..layer_table_offset + 4]
        .copy_from_slice(&((layer_offset - layer_table_offset) as i32).to_le_bytes());

    // Layer (52 bytes at 104..156)
    bytes[layer_offset + 4..layer_offset + 8]
        .copy_from_slice(&((strings_start - layer_offset) as u32).to_le_bytes());
    bytes[layer_offset + 8..layer_offset + 12]
        .copy_from_slice(&((instance_table_offset - layer_offset) as i32).to_le_bytes());
    bytes[layer_offset + 12..layer_offset + 16]
        .copy_from_slice(&(entries.len() as u32).to_le_bytes());

    // Instance offset table + instances
    for (index, entry) in entries.iter().enumerate() {
        let inst = instances_start + index * instance_stride;
        let table_pos = instance_table_offset + index * 4;
        bytes[table_pos..table_pos + 4]
            .copy_from_slice(&((inst - instance_table_offset) as i32).to_le_bytes());

        let lower = entry.to_ascii_lowercase();
        let empty_rel = (strings_start - inst) as u32;
        let path_rel = (entry_string_offsets[index] - inst) as u32;
        let (typ, slot0, slot1) = if lower.contains(".mdl") {
            (1u32, path_rel, empty_rel)
        } else if lower.contains(".sgb") {
            (6u32, path_rel, 0u32)
        } else {
            (1u32, empty_rel, path_rel)
        };
        bytes[inst..inst + 4].copy_from_slice(&typ.to_le_bytes());
        bytes[inst + 4..inst + 8].copy_from_slice(&(index as u32 + 1).to_le_bytes());
        bytes[inst + 8..inst + 12].copy_from_slice(&empty_rel.to_le_bytes());
        for lane in 0..3 {
            let scale_pos = inst + 36 + lane * 4;
            bytes[scale_pos..scale_pos + 4].copy_from_slice(&1.0f32.to_le_bytes());
        }
        bytes[inst + 48..inst + 52].copy_from_slice(&slot0.to_le_bytes());
        if typ == 1 {
            bytes[inst + 52..inst + 56].copy_from_slice(&slot1.to_le_bytes());
        }
    }

    bytes.extend_from_slice(&string_pool);
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn furniture_sgb_paths_match_housing_layout() {
        assert_eq!(
            furniture_sgb_path(FurnitureModelKind::Indoor, 1),
            "bgcommon/hou/indoor/general/0001/asset/fun_b0_m0001.sgb"
        );
        assert_eq!(
            furniture_sgb_path(FurnitureModelKind::Outdoor, 1234),
            "bgcommon/hou/outdoor/general/1234/asset/gar_b0_m1234.sgb"
        );
    }

    #[test]
    fn sgb_extraction_classifies_strings_by_extension() {
        let bytes = synthetic_sgb(&[
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
            "bgcommon/hou/indoor/general/0001/material/v0001/mt_fun_b0_m0001_a.mtrl",
            "",
            "bgcommon/hou/indoor/general/0002/asset/fun_b0_m0002.sgb",
            "bgcommon/hou/indoor/general/0001/asset",
            "bgcommon/hou/indoor/general/0001/texture/fun_b0_m0001_d.tex",
        ]);
        let paths = extract_sgb_asset_paths(&bytes);
        assert_eq!(
            paths.models,
            ["bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl"]
        );
        assert_eq!(
            paths.related_sgbs,
            ["bgcommon/hou/indoor/general/0002/asset/fun_b0_m0002.sgb"]
        );
        assert_eq!(
            paths.others,
            [
                "bgcommon/hou/indoor/general/0001/material/v0001/mt_fun_b0_m0001_a.mtrl",
                "bgcommon/hou/indoor/general/0001/texture/fun_b0_m0001_d.tex",
            ]
        );
    }

    #[test]
    fn sgb_extraction_collects_vfx_dependencies() {
        let bytes = synthetic_sgb_with_instances(&[
            SyntheticSgbInstance {
                translation: [0.0; 3],
                rotation: [0.0; 3],
                scale: [1.0; 3],
                asset: SyntheticSgbAsset::Vfx {
                    path: "BGCOMMON\\HOU\\COMMON\\VFX\\EFF\\IGENE_1026_U.AVFX",
                    color: [255, 255, 255, 255],
                    is_auto_play: true,
                    speed: 1.0,
                },
            },
            SyntheticSgbInstance {
                translation: [0.0; 3],
                rotation: [0.0; 3],
                scale: [1.0; 3],
                asset: SyntheticSgbAsset::Vfx {
                    path: "bgcommon/hou/common/vfx/eff/igene_1026_u.avfx",
                    color: [255, 255, 255, 255],
                    is_auto_play: false,
                    speed: 1.0,
                },
            },
        ]);
        let paths = extract_sgb_asset_paths(&bytes);
        assert_eq!(paths.vfx, ["bgcommon/hou/common/vfx/eff/igene_1026_u.avfx"]);
    }

    #[test]
    fn sgb_extraction_normalizes_case_and_separators() {
        let bytes =
            synthetic_sgb(&["BGCOMMON\\HOU\\INDOOR\\GENERAL\\0001\\MODEL\\FUN_B0_M0001.MDL"]);
        let paths = extract_sgb_asset_paths(&bytes);
        assert_eq!(
            paths.models,
            ["bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl"]
        );
    }

    #[test]
    fn sgb_extraction_dedupes_and_rejects_trailing_garbage() {
        let bytes = synthetic_sgb(&[
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
        ]);
        let paths = extract_sgb_asset_paths(&bytes);
        assert_eq!(paths.models.len(), 1);
        // icexiv_data::sgb::Sgb 校验声明文件长度，附加尾部垃圾字节不会盲扫字符串。
        let mut bytes = synthetic_sgb(&["a/b/c.mdl"]);
        bytes.extend_from_slice(b"trailing/x.mdl\0");
        assert_eq!(extract_sgb_asset_paths(&bytes), SgbAssetPaths::default());
    }

    #[test]
    fn sgb_extraction_tolerates_truncated_buffers() {
        assert_eq!(extract_sgb_asset_paths(&[]), SgbAssetPaths::default());
        assert_eq!(
            extract_sgb_asset_paths(&[0u8; 24]),
            SgbAssetPaths::default()
        );
        // skip/strings_offset 指向缓冲区外、字符串区无 NUL 终止都不应 panic。
        let mut bytes = vec![0u8; 64];
        bytes[20..24].copy_from_slice(&(-4i32).to_le_bytes());
        assert_eq!(extract_sgb_asset_paths(&bytes), SgbAssetPaths::default());
        let mut bytes = synthetic_sgb(&["a/b/c.mdl"]);
        bytes.truncate(bytes.len() - 4);
        let _ = extract_sgb_asset_paths(&bytes);
    }

    #[test]
    fn furniture_material_candidates_prefer_sgb_file_matches() {
        let sgb_files = vec![
            "bgcommon/hou/indoor/general/0001/material/v0001/mt_fun_b0_m0001_a.mtrl".to_string(),
            "bgcommon/hou/indoor/general/0001/texture/fun_b0_m0001_d.tex".to_string(),
        ];
        let candidates = furniture_material_candidate_paths(
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
            "mt_fun_b0_m0001_a.mtrl",
            &sgb_files,
        );
        assert_eq!(
            candidates,
            [
                "bgcommon/hou/indoor/general/0001/material/v0001/mt_fun_b0_m0001_a.mtrl",
                "bgcommon/hou/indoor/general/0001/material/mt_fun_b0_m0001_a.mtrl",
            ]
        );
    }

    #[test]
    fn furniture_material_candidates_keep_full_paths_and_version_fallback() {
        let candidates = furniture_material_candidate_paths(
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
            "v0001/mt_fun_b0_m0001_a.mtrl",
            &[],
        );
        assert_eq!(
            candidates,
            [
                "bgcommon/hou/indoor/general/0001/material/v0001/mt_fun_b0_m0001_a.mtrl",
                "bgcommon/hou/indoor/general/0001/material/mt_fun_b0_m0001_a.mtrl",
            ]
        );
        let full = furniture_material_candidate_paths(
            "bgcommon/hou/indoor/general/0001/model/fun_b0_m0001.mdl",
            "bgcommon/hou/common/material/mt_shared.mtrl",
            &[],
        );
        assert_eq!(full[0], "bgcommon/hou/common/material/mt_shared.mtrl");
        assert!(furniture_material_candidate_paths("bgcommon/x/model/y.mdl", "", &[]).is_empty());
    }

    fn test_item_info(
        items: &'static [(u32, &'static str, u32)],
    ) -> impl Fn(u32) -> Option<FurnitureItemInfo> {
        move |id| {
            items
                .iter()
                .find(|(item_id, _, _)| *item_id == id)
                .map(|(_, name, icon)| FurnitureItemInfo {
                    name: name.to_string(),
                    icon: *icon,
                })
        }
    }

    #[test]
    fn furniture_catalog_filters_empty_rows_and_maps_kinds() {
        let catalog = build_furniture_catalog(
            &[
                FurnitureHousingRow {
                    model_key: 0,
                    item_id: 0,
                },
                FurnitureHousingRow {
                    model_key: 42,
                    item_id: 19770,
                },
            ],
            &[FurnitureHousingRow {
                model_key: 7,
                item_id: 9710,
            }],
            test_item_info(&[(19770, "测试木桌", 59001), (9710, "测试庭具石灯", 59002)]),
            "2026-09-11T00:00:00Z".to_string(),
            "game-2026.06.18.0000.0000".to_string(),
            "test".to_string(),
        );

        assert_eq!(catalog.schema_version, FURNITURE_CATALOG_SCHEMA_VERSION);
        assert_eq!(
            catalog.counts,
            FurnitureCatalogCounts {
                items: 2,
                indoor: 1,
                outdoor: 1,
                skipped_missing_items: 0,
            }
        );
        assert_eq!(
            catalog.items,
            [
                FurnitureCatalogItem {
                    id: 19770,
                    kind: FurnitureModelKind::Indoor,
                    name: "测试木桌".to_string(),
                    icon: 59001,
                    model_key: 42,
                },
                FurnitureCatalogItem {
                    id: 9710,
                    kind: FurnitureModelKind::Outdoor,
                    name: "测试庭具石灯".to_string(),
                    icon: 59002,
                    model_key: 7,
                },
            ]
        );
    }

    #[test]
    fn furniture_catalog_skips_items_missing_from_lookup() {
        let catalog = build_furniture_catalog(
            &[
                FurnitureHousingRow {
                    model_key: 3,
                    item_id: 1,
                },
                FurnitureHousingRow {
                    model_key: 1,
                    item_id: 404,
                },
            ],
            &[],
            test_item_info(&[(1, "存在的家具", 100)]),
            String::new(),
            String::new(),
            String::new(),
        );

        assert_eq!(catalog.counts.items, 1);
        assert_eq!(catalog.counts.skipped_missing_items, 1);
        assert_eq!(catalog.items[0].name, "存在的家具");
    }
}
