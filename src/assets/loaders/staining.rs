use super::batch::ReadLayer;
use super::material::push_loaded_path;
use super::outfit::DressedCharacterData;
use super::texture::summarize_material_colors;
use crate::assets::model::{
    ColorTableRowColors, LoadedModel, ModelColorDyeTable, ModelMaterial, ModelStainingApplication,
    StainingApplicationReport,
};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use crate::assets::staining::{
    DAWNTRAIL_STAINING_TEMPLATE_PATH, LEGACY_STAINING_TEMPLATE_PATH, MAX_STAIN_ID,
    StainingTemplate, apply_staining_templates_to_rows,
};

pub(super) fn normalize_stain_ids(stain_ids: [u8; 2]) -> [u8; 2] {
    stain_ids.map(|stain_id| (stain_id <= MAX_STAIN_ID).then_some(stain_id).unwrap_or(0))
}

#[derive(Clone, Debug, Default)]
pub(super) struct StainingTemplateLoad {
    template: Option<StainingTemplate>,
    error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StainingTemplates {
    pub(super) stain_ids: [u8; 2],
    pub(super) legacy: StainingTemplateLoad,
    pub(super) dawntrail: StainingTemplateLoad,
}

impl StainingTemplates {
    pub(super) fn disabled(stain_ids: [u8; 2]) -> Self {
        Self {
            stain_ids,
            legacy: StainingTemplateLoad::default(),
            dawntrail: StainingTemplateLoad::default(),
        }
    }

    pub fn from_load_results(
        legacy: Result<Vec<u8>, String>,
        dawntrail: Result<Vec<u8>, String>,
    ) -> Self {
        Self {
            stain_ids: [0, 0],
            legacy: staining_template_load_from_result(LEGACY_STAINING_TEMPLATE_PATH, legacy),
            dawntrail: staining_template_load_from_result(
                DAWNTRAIL_STAINING_TEMPLATE_PATH,
                dawntrail,
            ),
        }
    }
}

fn staining_template_load_from_result(
    path: &str,
    result: Result<Vec<u8>, String>,
) -> StainingTemplateLoad {
    match result {
        Ok(bytes) => match StainingTemplate::from_bytes(&bytes) {
            Ok(template) => StainingTemplateLoad {
                template: Some(template),
                error: None,
            },
            Err(error) => StainingTemplateLoad {
                template: None,
                error: Some(format!("failed to parse {path}: {error:#}")),
            },
        },
        Err(error) => StainingTemplateLoad {
            template: None,
            error: Some(format!("failed to read {path}: {error}")),
        },
    }
}

#[derive(Clone)]
pub(super) struct LoadedMaterialColorTable {
    pub(super) slot: usize,
    pub(super) material_index: u16,
    pub(super) name: String,
    pub(super) path: String,
    pub(super) rows: Vec<ColorTableRowColors>,
    pub(super) dye_table: Option<ModelColorDyeTable>,
}

#[cfg(test)]
pub(super) fn load_staining_templates_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    stain_ids: [u8; 2],
    loaded_paths: &mut Vec<String>,
) -> StainingTemplates {
    block_on_ready(load_staining_templates_from_async_resource(
        &SyncResource::new(resource),
        stain_ids,
        loaded_paths,
    ))
}

/// Load both legacy and Dawntrail STM templates once so callers can cache and
/// reuse them across arbitrary in-place `setEquipmentStain` updates without
/// repeating VFS reads.
pub async fn load_staining_templates_all_async<R: AsyncResource + ?Sized>(
    resource: &R,
) -> StainingTemplates {
    let mut loaded_paths = Vec::new();
    let mut templates =
        load_staining_templates_from_async_resource(resource, [1, 0], &mut loaded_paths).await;
    templates.stain_ids = [0, 0];
    templates
}

/// Synchronous wrapper around [`load_staining_templates_all_async`].
pub fn load_staining_templates_all<R: crate::assets::resource::Resource>(
    resource: &mut R,
) -> StainingTemplates {
    block_on_ready(load_staining_templates_all_async(&SyncResource::new(
        resource,
    )))
}

pub(super) async fn load_staining_templates_from_async_resource<
    R: AsyncResource + ?Sized,
>(
    resource: &R,
    stain_ids: [u8; 2],
    loaded_paths: &mut Vec<String>,
) -> StainingTemplates {
    if !stain_ids.iter().any(|stain_id| *stain_id != 0) {
        return StainingTemplates::disabled(stain_ids);
    }

    let templates = ReadLayer::fetch(
        resource,
        [
            LEGACY_STAINING_TEMPLATE_PATH.to_owned(),
            DAWNTRAIL_STAINING_TEMPLATE_PATH.to_owned(),
        ],
    )
    .await;
    let resource = &templates;
    StainingTemplates {
        stain_ids,
        legacy: load_staining_template_from_async_resource(
            resource,
            LEGACY_STAINING_TEMPLATE_PATH,
            loaded_paths,
        )
        .await,
        dawntrail: load_staining_template_from_async_resource(
            resource,
            DAWNTRAIL_STAINING_TEMPLATE_PATH,
            loaded_paths,
        )
        .await,
    }
}

async fn load_staining_template_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    path: &str,
    loaded_paths: &mut Vec<String>,
) -> StainingTemplateLoad {
    let bytes = match resource.read(path).await {
        Ok(bytes) => bytes,
        Err(error) => {
            return StainingTemplateLoad {
                template: None,
                error: Some(format!("failed to read {path}: {error}")),
            };
        }
    };
    match StainingTemplate::from_bytes(&bytes) {
        Ok(template) => {
            push_loaded_path(loaded_paths, path.to_string());
            StainingTemplateLoad {
                template: Some(template),
                error: None,
            }
        }
        Err(error) => StainingTemplateLoad {
            template: None,
            error: Some(format!("failed to parse {path}: {error:#}")),
        },
    }
}

pub(super) fn apply_staining(
    rows: Option<&mut [ColorTableRowColors]>,
    dye_table: Option<&ModelColorDyeTable>,
    staining: &StainingTemplates,
) -> Option<ModelStainingApplication> {
    apply_staining_with_ids(rows, dye_table, staining.stain_ids, staining)
}

fn apply_staining_with_ids(
    rows: Option<&mut [ColorTableRowColors]>,
    dye_table: Option<&ModelColorDyeTable>,
    stain_ids: [u8; 2],
    staining: &StainingTemplates,
) -> Option<ModelStainingApplication> {
    if !stain_ids.iter().any(|stain_id| *stain_id != 0) {
        return None;
    }
    let dye_table = dye_table?;

    let (template_path, dawntrail_template, legacy_template, load_error) = match dye_table {
        ModelColorDyeTable::Legacy(_) => (
            LEGACY_STAINING_TEMPLATE_PATH,
            None,
            staining.legacy.template.as_ref(),
            staining.legacy.error.clone(),
        ),
        ModelColorDyeTable::Dawntrail(dye_rows) => {
            let uses_legacy_keys = dye_rows
                .iter()
                .any(|row| row.template > 0 && row.template < 1000);
            let uses_dawntrail_keys = dye_rows.iter().any(|row| row.template >= 1000);
            let preferred_path = if uses_legacy_keys && !uses_dawntrail_keys {
                LEGACY_STAINING_TEMPLATE_PATH
            } else if staining.dawntrail.template.is_some() {
                DAWNTRAIL_STAINING_TEMPLATE_PATH
            } else if staining.legacy.template.is_some() {
                LEGACY_STAINING_TEMPLATE_PATH
            } else {
                DAWNTRAIL_STAINING_TEMPLATE_PATH
            };
            let error =
                if staining.dawntrail.template.is_none() && staining.legacy.template.is_none() {
                    let joined = [
                        staining.dawntrail.error.as_deref(),
                        staining.legacy.error.as_deref(),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("; ");
                    (!joined.is_empty()).then_some(joined)
                } else {
                    None
                };
            (
                preferred_path,
                staining.dawntrail.template.as_ref(),
                staining.legacy.template.as_ref(),
                error,
            )
        }
        ModelColorDyeTable::Opaque => {
            return Some(ModelStainingApplication {
                stain_ids,
                template_path: String::new(),
                report: StainingApplicationReport::default(),
                error: Some("opaque ColorDyeTable cannot be applied".to_string()),
            });
        }
    };

    let Some(rows) = rows else {
        return Some(ModelStainingApplication {
            stain_ids,
            template_path: template_path.to_string(),
            report: StainingApplicationReport::default(),
            error: Some("material has no supported ColorTable rows".to_string()),
        });
    };
    if dawntrail_template.is_none() && legacy_template.is_none() {
        return Some(ModelStainingApplication {
            stain_ids,
            template_path: template_path.to_string(),
            report: StainingApplicationReport::default(),
            error: load_error.or_else(|| Some(format!("{template_path} is unavailable"))),
        });
    }

    Some(ModelStainingApplication {
        stain_ids,
        template_path: template_path.to_string(),
        report: apply_staining_templates_to_rows(
            rows,
            dye_table,
            &stain_ids,
            dawntrail_template,
            legacy_template,
        ),
        error: None,
    })
}

pub fn apply_model_stains(
    base: &LoadedModel,
    stain_ids: [u8; 2],
    staining: &StainingTemplates,
) -> LoadedModel {
    let stain_ids =
        stain_ids.map(|stain_id| (stain_id <= MAX_STAIN_ID).then_some(stain_id).unwrap_or(0));
    let mut model = base.clone();
    model.stain_ids = stain_ids;
    restain_materials_with_templates(
        &mut model.materials,
        stain_ids,
        staining,
    );
    model
}

/// 运行时染色落地的材质区间版：从各材质的未染色基准色表（`color_table_rows`）
/// 重新应用染色并更新 GPU 所需的行数据，仅作用于给定切片（着装装配的
/// 单件增量染色用；整模型染色 = 全切片）。
/// 语义与 `material.rs` 加载期色表摘要完全一致，确保原地换染与整场景重建逐像素一致。
pub(crate) fn restain_materials_with_templates(
    materials: &mut [ModelMaterial],
    stain_ids: [u8; 2],
    staining: &StainingTemplates,
) {
    let stain_ids = normalize_stain_ids(stain_ids);
    for material in materials {
        let mut rows = material.color_table_rows.clone();
        material.staining_application = apply_staining_with_ids(
            rows.as_deref_mut(),
            material.color_dye_table.as_ref(),
            stain_ids,
            staining,
        );

        material.stained_color_table_rows = rows.filter(|_| stain_ids != [0; 2]);
        let Some(rows) = material.active_color_table() else {
            continue;
        };
        let summary = summarize_material_colors(Some(rows), material.fallback_color);
        let has_indexed_color_table = material.index_texture.is_some()
            && (2..=32).contains(&rows.len())
            && rows.len() % 2 == 0;
        material.diffuse_color =
            if material.base_color_texture.is_some() || material.index_texture.is_some() {
                [1.0; 3]
            } else {
                summary.diffuse
            };
        material.specular_color = summary.specular;
        material.emissive_color =
            if has_indexed_color_table && material.emissive_texture.is_none() {
                [0.0; 3]
            } else {
                super::texture::preview_emissive_color(
                    summary.emissive,
                    material.emissive_texture.is_some(),
                    material.mask_texture.is_some(),
                )
            };
        material.roughness = summary.roughness;
        material.metalness = summary.metalness;
    }
}

/// 着装结果的单件增量染色：克隆合并模型，仅从各材质的未染色基准色表重新
/// 染色该件材质切片并更新其 ColorTable 行（其余部件不动）。
/// `item_id` 不在 `equipment_material_ranges` 中时原样返回克隆。
pub fn apply_dressed_piece_stains(
    base: &DressedCharacterData,
    item_id: u32,
    stain_ids: [u8; 2],
    staining: &StainingTemplates,
) -> LoadedModel {
    let mut model = base.model.clone();
    let Some(range) = base
        .equipment_material_ranges
        .iter()
        .find(|range| range.item_id == item_id)
    else {
        return model;
    };
    let start = range.material_start.min(model.materials.len());
    let end = range.material_end.min(model.materials.len());
    restain_materials_with_templates(
        &mut model.materials[start..end],
        normalize_stain_ids(stain_ids),
        staining,
    );
    model
}
