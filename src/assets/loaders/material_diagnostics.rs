use super::material::{
    CATEGORY_FLOW_MAP_TYPE, CATEGORY_SPECULAR_TYPE, ComposedMaterialSemantics, FLOW_MAP_FLOW,
    FLOW_MAP_STANDARD, G_VERTEX_ALPHA_TO_ONE, SPECULAR_TYPE_DEFAULT, SPECULAR_TYPE_MASK,
    checked_advance, classify_sampler_logical_role_name,
    load_composed_material_semantics_from_async_resource, material_constant_debug,
    normalize_game_resource_path, parse_material_sampler_records, parse_material_shader_flags,
    read_bytes, read_string_at, read_u16_le, read_u32_le,
    shader_package_material_parameters_for_platform,
};
use super::mtrl_adapter::{ParsedColorDyeTable, ParsedColorTable, ParsedMaterial};
use super::texture::dawntrail_tile_index;
use crate::assets::model::{
    ModelColorDyeTable, ModelDawntrailColorDyeTableRow, ModelLegacyColorDyeTableRow,
    ModelTextureKind,
};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderPackageSemanticDebug {
    pub path: String,
    pub name: String,
    pub sampler_resources: Vec<ShaderPackageSamplerResourceDebug>,
    pub material_keys: Vec<ShaderPackageKeyDefaultDebug>,
    pub system_keys: Vec<ShaderPackageKeyDefaultDebug>,
    pub scene_keys: Vec<ShaderPackageKeyDefaultDebug>,
    pub material_constants: Vec<ShaderPackageMaterialConstantDebug>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderPackageSamplerResourceDebug {
    pub name: String,
    pub crc: u32,
    pub crc_hex: String,
    pub slot: u16,
    pub size: u16,
    pub logical_role: Option<MaterialSamplerLogicalRole>,
    pub kind: Option<ModelTextureKind>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderPackageKeyDefaultDebug {
    pub id: u32,
    pub id_hex: String,
    pub name: Option<String>,
    pub default_value: u32,
    pub default_value_hex: String,
    pub default_value_name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShaderPackageMaterialConstantDebug {
    pub id: u32,
    pub id_hex: String,
    pub name: Option<String>,
    pub byte_offset: u16,
    pub byte_size: u16,
    pub default_values: Option<Vec<f32>>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialDebugInfo {
    pub path: String,
    pub summary: MaterialSemanticSummaryDebug,
    pub file_header: Option<MaterialFileHeaderDebug>,
    pub shader_package_name: String,
    pub shader_header: Option<MaterialShaderHeaderDebug>,
    pub shader_flags: u32,
    pub shader_flags_hex: String,
    pub texture_paths: Vec<String>,
    pub texture_offsets: Vec<MaterialTextureOffsetDebug>,
    pub uv_color_sets: Vec<MaterialNamedSetDebug>,
    pub color_sets: Vec<MaterialNamedSetDebug>,
    pub additional_data: Vec<u8>,
    pub data_set_size: usize,
    pub shader_keys: Vec<MaterialShaderKeyDebug>,
    pub shader_value_list_size: usize,
    pub shader_value_count: usize,
    pub constants: Vec<MaterialConstantDebug>,
    pub constants_debug: Vec<String>,
    pub samplers: Vec<MaterialSamplerDebug>,
    pub color_table: Option<MaterialColorTableDebug>,
    pub color_dye_table_kind: Option<String>,
    pub color_dye_table: Option<MaterialColorDyeTableDebug>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialSemanticSummaryDebug {
    pub shader_flags: u32,
    pub shader_flags_hex: String,
    pub shader_key_count: usize,
    pub resolved_shader_key_count: usize,
    pub resolved_constant_count: usize,
    pub texture_flag_count: usize,
    pub sampler_flag_count: usize,
    pub shader_keys: Vec<MaterialResolvedShaderKeyDebug>,
    pub constants: Vec<MaterialResolvedConstantDebug>,
    pub texture_flags: Vec<MaterialTextureFlagSummaryDebug>,
    pub sampler_flags: Vec<MaterialSamplerFlagSummaryDebug>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialResolvedShaderKeyDebug {
    pub category: u32,
    pub category_hex: String,
    pub category_name: Option<String>,
    pub value: u32,
    pub value_hex: String,
    pub value_name: Option<String>,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialResolvedConstantDebug {
    pub id: u32,
    pub id_hex: String,
    pub name: Option<String>,
    pub value_count: usize,
    pub values: Vec<f32>,
    pub source: String,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialTextureFlagSummaryDebug {
    pub index: usize,
    pub flags: u16,
    pub flags_hex: String,
    pub path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialSamplerFlagSummaryDebug {
    pub texture_index: usize,
    pub texture_path: Option<String>,
    pub texture_usage: u32,
    pub texture_usage_hex: String,
    pub texture_usage_name: Option<String>,
    pub flags: u32,
    pub flags_hex: String,
    pub logical_role: Option<MaterialSamplerLogicalRole>,
    pub kind: Option<ModelTextureKind>,
    pub kind_source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialFileHeaderDebug {
    pub version: u32,
    pub version_hex: String,
    pub file_size: u16,
    pub data_set_size: u16,
    pub string_table_size: u16,
    pub shader_package_name_offset: u16,
    pub texture_count: u8,
    pub uv_set_count: u8,
    pub color_set_count: u8,
    pub additional_data_size: u8,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialShaderHeaderDebug {
    pub shader_value_list_size: u16,
    pub shader_key_count: u16,
    pub constant_count: u16,
    pub sampler_count: u16,
    pub flags: u32,
    pub flags_hex: String,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialTextureOffsetDebug {
    pub index: usize,
    pub offset: u16,
    pub flags: u16,
    pub flags_hex: String,
    pub path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialNamedSetDebug {
    pub index: usize,
    pub name_offset: u16,
    pub set_index: u8,
    pub unknown1: u8,
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialShaderKeyDebug {
    pub category: u32,
    pub category_hex: String,
    pub value: u32,
    pub value_hex: String,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialConstantDebug {
    pub id: u32,
    pub id_hex: String,
    pub value_offset: u16,
    pub value_size: u16,
    pub value_count: usize,
    pub raw_values: Vec<u32>,
    pub raw_values_hex: Vec<String>,
    pub values: Vec<f32>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialSamplerDebug {
    pub texture_index: usize,
    pub texture_path: Option<String>,
    pub texture_usage: u32,
    pub texture_usage_hex: String,
    pub texture_usage_name: Option<String>,
    pub flags: u32,
    pub flags_hex: String,
    pub logical_role: Option<MaterialSamplerLogicalRole>,
    pub kind: Option<ModelTextureKind>,
    pub kind_source: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialSamplerLogicalRole {
    BaseColor,
    SecondaryBaseColor,
    Normal,
    SecondaryNormal,
    WrinklesMask,
    Mask,
    SkinDiffuse,
    SkinNormal,
    SkinMask,
    MaterialMap,
    MultiMap,
    Specular,
    SecondarySpecular,
    Emissive,
    Index,
    Environment,
    Catchlight,
    WaterWave,
    WaterWaveSecondary,
    WaterWhitecap,
}

impl MaterialSamplerLogicalRole {
    pub(super) fn texture_kind(self) -> ModelTextureKind {
        match self {
            Self::BaseColor | Self::SkinDiffuse => ModelTextureKind::BaseColor,
            Self::SecondaryBaseColor => ModelTextureKind::SecondaryBaseColor,
            Self::Normal | Self::SkinNormal => ModelTextureKind::Normal,
            Self::SecondaryNormal => ModelTextureKind::SecondaryNormal,
            Self::Mask | Self::SkinMask | Self::WrinklesMask => ModelTextureKind::Mask,
            Self::MaterialMap => ModelTextureKind::MaterialMap,
            Self::MultiMap => ModelTextureKind::MultiMap,
            Self::Specular => ModelTextureKind::Specular,
            Self::SecondarySpecular => ModelTextureKind::SecondarySpecular,
            Self::Emissive => ModelTextureKind::Emissive,
            Self::Index => ModelTextureKind::Index,
            Self::Environment => ModelTextureKind::Environment,
            Self::Catchlight => ModelTextureKind::Other,
            Self::WaterWave => ModelTextureKind::WaterWave,
            Self::WaterWaveSecondary => ModelTextureKind::WaterWaveSecondary,
            Self::WaterWhitecap => ModelTextureKind::WaterWhitecap,
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialColorTableDebug {
    pub kind: String,
    pub row_count: usize,
    pub rows: Vec<MaterialColorTableRowDebug>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialColorTableRowDebug {
    pub index: usize,
    pub diffuse_color: Option<[f32; 3]>,
    pub specular_color: Option<[f32; 3]>,
    pub emissive_color: Option<[f32; 3]>,
    pub specular_strength: Option<f32>,
    pub gloss_strength: Option<f32>,
    pub roughness: Option<f32>,
    pub metalness: Option<f32>,
    pub anisotropy: Option<f32>,
    pub tile_alpha: Option<f32>,
    pub tile_index: Option<f32>,
    pub sheen_rate: Option<f32>,
    pub sheen_tint: Option<f32>,
    pub sheen_aperture: Option<f32>,
    pub sphere_mask: Option<f32>,
    pub tile_set: Option<u16>,
    pub shader_index: Option<u16>,
    pub sphere_index: Option<u16>,
    pub tile_matrix: Option<[f32; 4]>,
    pub material_repeat: Option<[f32; 2]>,
    pub material_skew: Option<[f32; 2]>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialColorDyeTableDebug {
    pub kind: String,
    pub row_count: usize,
    pub rows: Vec<MaterialColorDyeTableRowDebug>,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialColorDyeTableRowDebug {
    pub index: usize,
    pub template: u16,
    pub channel: Option<u8>,
    pub diffuse: bool,
    pub specular: bool,
    pub emissive: bool,
    pub gloss: Option<bool>,
    pub specular_strength: Option<bool>,
    pub scalar3: Option<bool>,
    pub metalness: Option<bool>,
    pub roughness: Option<bool>,
    pub sheen_rate: Option<bool>,
    pub sheen_tint_rate: Option<bool>,
    pub sheen_aperture: Option<bool>,
    pub anisotropy: Option<bool>,
    pub sphere_map_index: Option<bool>,
    pub sphere_map_mask: Option<bool>,
}

pub fn shader_package_semantic_debug_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    shader_package_name: &str,
) -> anyhow::Result<ShaderPackageSemanticDebug> {
    block_on_ready(shader_package_semantic_debug_from_async_resource(
        &SyncResource::new(resource),
        shader_package_name,
    ))
}

pub async fn shader_package_semantic_debug_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    shader_package_name: &str,
) -> anyhow::Result<ShaderPackageSemanticDebug> {
    use anyhow::anyhow;

    let name = normalize_game_resource_path(shader_package_name);
    if name.is_empty() {
        return Err(anyhow!("shader package name is empty"));
    }
    let path = if name.contains('/') {
        name
    } else {
        format!("shader/sm5/shpk/{name}")
    };
    let bytes = resource
        .read(&path)
        .await
        .map_err(|error| anyhow!("failed to read shader package {path}: {error}"))?;

    shader_package_semantic_debug_from_bytes_for_platform(&path, &bytes, resource.platform())
}

pub fn shader_package_semantic_debug_from_shpk_bytes(
    path: &str,
    bytes: &[u8],
) -> anyhow::Result<ShaderPackageSemanticDebug> {
    shader_package_semantic_debug_from_bytes_for_platform(
        path,
        bytes,
        crate::assets::resource::Platform::Win32,
    )
}

fn shader_package_semantic_debug_from_bytes_for_platform(
    path: &str,
    bytes: &[u8],
    platform: crate::assets::resource::Platform,
) -> anyhow::Result<ShaderPackageSemanticDebug> {
    use anyhow::anyhow;
    use icexiv_data::shpk::{KeyGroup, ResourceKind, Shpk};

    let path = normalize_game_resource_path(path);
    let name = path.rsplit('/').next().unwrap_or_default().to_string();
    let shader_package = Shpk::parse(bytes)
        .map_err(|error| anyhow!("failed to parse shader package {path}: {error}"))?;

    let mut sampler_resources = Vec::new();
    for index in 0..shader_package.resource_count(ResourceKind::Sampler) {
        if let Ok(parameter) = shader_package.resource(ResourceKind::Sampler, index) {
            let param_name = String::from_utf8_lossy(parameter.name).into_owned();
            let crc = icexiv_data::shpk::name_id(parameter.name);
            let logical_role = classify_sampler_logical_role_name(&param_name);
            sampler_resources.push(ShaderPackageSamplerResourceDebug {
                name: param_name,
                crc,
                crc_hex: hex_u32(crc),
                slot: parameter.slot,
                size: parameter.size,
                logical_role,
                kind: logical_role.map(MaterialSamplerLogicalRole::texture_kind),
            });
        }
    }

    Ok(ShaderPackageSemanticDebug {
        path,
        name,
        sampler_resources,
        material_keys: shader_package_key_defaults_debug(&shader_package, KeyGroup::Material),
        system_keys: shader_package_key_defaults_debug(&shader_package, KeyGroup::System),
        scene_keys: shader_package_key_defaults_debug(&shader_package, KeyGroup::Scene),
        material_constants: shader_package_material_parameters_for_platform(bytes, platform)
            .into_iter()
            .map(|parameter| ShaderPackageMaterialConstantDebug {
                id: parameter.id,
                id_hex: hex_u32(parameter.id),
                name: known_material_constant_name(parameter.id),
                byte_offset: parameter.byte_offset,
                byte_size: parameter.byte_size,
                default_values: parameter.default_values,
            })
            .collect(),
    })
}

fn shader_package_key_defaults_debug(
    shader_package: &icexiv_data::shpk::Shpk<'_>,
    group: icexiv_data::shpk::KeyGroup,
) -> Vec<ShaderPackageKeyDefaultDebug> {
    (0..shader_package.key_count(group))
        .filter_map(|index| shader_package.key(group, index).ok())
        .map(|key| ShaderPackageKeyDefaultDebug {
            id: key.id,
            id_hex: hex_u32(key.id),
            name: known_shader_label(key.id),
            default_value: key.default_value,
            default_value_hex: hex_u32(key.default_value),
            default_value_name: known_shader_label(key.default_value),
        })
        .collect()
}

pub fn material_debug_info_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    path: &str,
) -> anyhow::Result<MaterialDebugInfo> {
    block_on_ready(material_debug_info_from_async_resource(
        &SyncResource::new(resource),
        path,
    ))
}

pub async fn material_debug_info_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    path: &str,
) -> anyhow::Result<MaterialDebugInfo> {
    use anyhow::{Context, anyhow};
    let bytes = resource
        .read(path)
        .await
        .map_err(|error| anyhow!("failed to read material {path}: {error}"))?;
    let material = ParsedMaterial::parse(&bytes)
        .map_err(|error| anyhow!("failed to parse material {path}: {error}"))?;
    let mut loaded_paths = Vec::new();
    let semantics = load_composed_material_semantics_from_async_resource(
        resource,
        &material.shader_package_name,
        &material,
        &bytes,
        &mut loaded_paths,
    )
    .await;

    material_debug_info_from_parsed_material(path, &bytes, material, &semantics)
        .with_context(|| format!("failed to build material debug info for {path}"))
}

pub fn material_debug_info_from_mtrl_bytes(
    path: &str,
    bytes: &[u8],
) -> anyhow::Result<MaterialDebugInfo> {
    use anyhow::anyhow;
    let material = ParsedMaterial::parse(bytes)
        .map_err(|error| anyhow!("failed to parse material {path}: {error}"))?;
    let mut semantics = ComposedMaterialSemantics::default();
    semantics.apply_material(&material);
    semantics.apply_material_constants(bytes);
    material_debug_info_from_parsed_material(path, bytes, material, &semantics)
}

fn material_debug_info_from_parsed_material(
    path: &str,
    bytes: &[u8],
    material: ParsedMaterial,
    semantics: &ComposedMaterialSemantics,
) -> anyhow::Result<MaterialDebugInfo> {
    let sampler_records = parse_material_sampler_records(bytes, semantics);
    let shader_flags = parse_material_shader_flags(bytes);
    let texture_paths = material_texture_paths_from_offsets(bytes, &material.texture_paths);
    let low_level = material_low_level_debug(bytes, &texture_paths);
    let texture_offsets = low_level
        .as_ref()
        .map(|debug| debug.texture_offsets.clone())
        .unwrap_or_default();
    let shader_keys = material
        .shader_keys
        .iter()
        .map(|key| MaterialShaderKeyDebug {
            category: key.category,
            category_hex: hex_u32(key.category),
            value: key.value,
            value_hex: hex_u32(key.value),
        })
        .collect::<Vec<_>>();
    let constants = material_constant_debug(bytes);
    let samplers = sampler_records
        .into_iter()
        .map(|record| MaterialSamplerDebug {
            texture_index: record.texture_index,
            texture_path: texture_paths.get(record.texture_index).cloned(),
            texture_usage: record.texture_usage,
            texture_usage_hex: hex_u32(record.texture_usage),
            texture_usage_name: record.texture_usage_name,
            flags: record.flags,
            flags_hex: hex_u32(record.flags),
            logical_role: record.logical_role,
            kind: record.kind,
            kind_source: record.kind_source.map(ToString::to_string),
        })
        .collect::<Vec<_>>();
    let summary = material_semantic_summary(
        shader_flags,
        &shader_keys,
        semantics,
        &texture_offsets,
        &samplers,
    );

    Ok(MaterialDebugInfo {
        path: path.to_string(),
        summary,
        file_header: low_level.as_ref().map(|debug| debug.file_header.clone()),
        shader_package_name: material.shader_package_name.clone(),
        shader_header: low_level
            .as_ref()
            .and_then(|debug| debug.shader_header.clone()),
        shader_flags,
        shader_flags_hex: hex_u32(shader_flags),
        texture_paths,
        texture_offsets,
        uv_color_sets: low_level
            .as_ref()
            .map(|debug| debug.uv_color_sets.clone())
            .unwrap_or_default(),
        color_sets: low_level
            .as_ref()
            .map(|debug| debug.color_sets.clone())
            .unwrap_or_default(),
        additional_data: low_level
            .as_ref()
            .map(|debug| debug.additional_data.clone())
            .unwrap_or_default(),
        data_set_size: low_level
            .as_ref()
            .map(|debug| debug.data_set_size)
            .unwrap_or_default(),
        shader_keys,
        shader_value_list_size: low_level
            .as_ref()
            .map(|debug| debug.shader_value_list_size)
            .unwrap_or_default(),
        shader_value_count: low_level
            .as_ref()
            .map(|debug| debug.shader_value_count)
            .unwrap_or_default(),
        constants,
        constants_debug: material
            .constants
            .iter()
            .map(|constant| format!("{constant:?}"))
            .collect(),
        samplers,
        color_table: material_color_table_debug(material.color_table.as_ref()),
        color_dye_table_kind: material
            .color_dye_table
            .as_ref()
            .map(material_color_dye_table_kind),
        color_dye_table: material_color_dye_table_debug(material.color_dye_table.as_ref()),
    })
}

pub(super) fn material_semantic_summary(
    shader_flags: u32,
    material_shader_keys: &[MaterialShaderKeyDebug],
    semantics: &ComposedMaterialSemantics,
    texture_offsets: &[MaterialTextureOffsetDebug],
    samplers: &[MaterialSamplerDebug],
) -> MaterialSemanticSummaryDebug {
    let mut shader_keys = semantics
        .material_keys
        .iter()
        .map(|(category, entry)| MaterialResolvedShaderKeyDebug {
            category: *category,
            category_hex: hex_u32(*category),
            category_name: known_shader_label(*category),
            value: entry.value,
            value_hex: hex_u32(entry.value),
            value_name: known_shader_label(entry.value),
            source: entry.source.to_string(),
        })
        .collect::<Vec<_>>();
    shader_keys.sort_by(|left, right| left.category.cmp(&right.category));

    let mut constants = semantics
        .material_constants
        .iter()
        .map(|(id, entry)| MaterialResolvedConstantDebug {
            id: *id,
            id_hex: hex_u32(*id),
            name: known_material_constant_name(*id),
            value_count: entry.value.len(),
            values: entry.value.clone(),
            source: entry.source.to_string(),
        })
        .collect::<Vec<_>>();
    constants.sort_by(|left, right| left.id.cmp(&right.id));

    let texture_flags = texture_offsets
        .iter()
        .map(|texture| MaterialTextureFlagSummaryDebug {
            index: texture.index,
            flags: texture.flags,
            flags_hex: texture.flags_hex.clone(),
            path: texture.path.clone(),
        })
        .collect::<Vec<_>>();

    let sampler_flags = samplers
        .iter()
        .map(|sampler| MaterialSamplerFlagSummaryDebug {
            texture_index: sampler.texture_index,
            texture_path: sampler.texture_path.clone(),
            texture_usage: sampler.texture_usage,
            texture_usage_hex: sampler.texture_usage_hex.clone(),
            texture_usage_name: sampler.texture_usage_name.clone(),
            flags: sampler.flags,
            flags_hex: sampler.flags_hex.clone(),
            logical_role: sampler.logical_role,
            kind: sampler.kind,
            kind_source: sampler.kind_source.clone(),
        })
        .collect::<Vec<_>>();

    MaterialSemanticSummaryDebug {
        shader_flags,
        shader_flags_hex: hex_u32(shader_flags),
        shader_key_count: material_shader_keys.len(),
        resolved_shader_key_count: shader_keys.len(),
        resolved_constant_count: constants.len(),
        texture_flag_count: texture_flags.len(),
        sampler_flag_count: sampler_flags.len(),
        shader_keys,
        constants,
        texture_flags,
        sampler_flags,
    }
}

pub(super) fn known_material_constant_name(id: u32) -> Option<String> {
    if id == 0xb8ac_ce58 {
        return Some("BG noise depth ranges (layers 0/1)".into());
    }
    if id == 0x9A69_6A17 {
        return Some("UvScrollMapping".to_string());
    }
    if id == G_VERTEX_ALPHA_TO_ONE {
        // Meddle still records this CRC as unknown. The descriptive label is
        // based on the installed DXBC formula, not claimed as an official name.
        return Some("VertexAlphaToOne".to_string());
    }
    known_crc_label(
        id,
        &[
            "g_NormalScale",
            "g_MultiNormalScale",
            "g_AlphaThreshold",
            "g_TileIndex",
            "g_TileAlpha",
            "g_TileScale",
            "g_ToonIndex",
            "g_ToonLightScale",
            "g_ToonLightSpecAperture",
            "g_ToonReflectionScale",
            "g_ToonSpecIndex",
            "g_SheenAperture",
            "g_SheenRate",
            "g_SheenTintRate",
            "g_SphereMapIndex",
            "g_DetailID",
            "g_MultiDetailID",
            "g_DetailColorUvScale",
            "g_DetailNormalUvScale",
            "g_DetailColor",
            "g_MultiDetailColor",
            "g_DetailNormalScale",
            "g_MultiDetailNormalScale",
            "g_AlphaAperture",
            "g_AlphaOffset",
            "g_ShadowAlphaThreshold",
            "g_Transparency",
            "g_WaterDeepColor",
            "g_RefractionColor",
            "g_WhitecapColor",
            "g_TexAnim",
            "g_TexU",
            "g_TexV",
            "g_Ray",
            "g_Color",
            "g_DiffuseColor",
            "g_EmissiveColor",
            "g_MultiDiffuseColor",
            "g_MultiEmissiveColor",
            "g_OutlineColor",
            "g_OutlineWidth",
            "g_SpecularColorMask",
            "g_SSAOMask",
            "g_AmbientOcclusionMask",
            "g_TextureMipBias",
            "g_TileMipBiasOffset",
            "g_VertexMovementScale",
            "g_VertexMovementMaxLength",
            "g_ShadowPosOffset",
            "g_GlassIOR",
            "g_GlassThicknessMax",
        ],
    )
}

pub(super) fn known_shader_label(id: u32) -> Option<String> {
    let fixed_label = match id {
        // Descriptive labels for selectors without a recovered source name.
        0x36f7_2d5f => Some("BG stochastic sampling"),
        0x88a3_965a => Some("Off"),
        0x1e31_4009 => Some("Primary layer"),
        0x6936_709f => Some("Secondary layer"),
        0x9807_bac4 => Some("Both layers"),
        CATEGORY_FLOW_MAP_TYPE => Some("CategoryFlowMapType"),
        FLOW_MAP_STANDARD => Some("Standard"),
        FLOW_MAP_FLOW => Some("Flow"),
        CATEGORY_SPECULAR_TYPE => Some("CategorySpecularType"),
        SPECULAR_TYPE_DEFAULT => Some("Default"),
        SPECULAR_TYPE_MASK => Some("Mask"),
        _ => None,
    };
    if let Some(label) = fixed_label {
        return Some(label.to_string());
    }
    known_crc_label(
        id,
        &[
            "ApplyAlphaTest",
            "ApplyAlphaTestOn",
            "ApplyAlphaTestOff",
            "ApplyAlphaClip",
            "ApplyAlphaClipOn",
            "ApplyAlphaClipOff",
            "ApplyVertexColor",
            "ApplyVertexColorOn",
            "ApplyVertexColorOff",
            "ApplyVertexMovement",
            "ApplyVertexMovementOff",
            "ApplyVertexMovementOn",
            "DrawDepthMode",
            "DrawDepthMode_Dither",
            "EnableLighting",
            "EnableLightingOff",
            "EnableLightingOn",
            "GetValues",
            "GetSingleValues",
            "GetMultiValues",
            "GetValuesMultiMaterial",
            "GetAlphaMultiValues",
            "GetAlphaMultiValues2",
            "GetAlphaMultiValues3",
            "GetValuesTextureType",
            "GetValuesCompatibility",
            "Compatibility",
            "GetMaterialValue",
            "GetMaterialValueFace",
            "GetMaterialValueBody",
            "GetMaterialValueBodyJJM",
            "GetMaterialValueFaceEmissive",
            "GetDecalColor",
            "GetDecalColorOff",
            "GetDecalColorAlpha",
            "GetDecalColorRGBA",
            "GetSubColor",
            "GetSubColorFace",
            "GetSubColorHair",
            "CategorySpecularType",
            "Default",
            "Mask",
            "CategoryFlowMapType",
            "Standard",
            "Flow",
        ],
    )
}

fn known_crc_label(id: u32, labels: &[&'static str]) -> Option<String> {
    labels
        .iter()
        .find(|label| icexiv_data::shpk::name_id((label).as_bytes()) == id)
        .map(|label| (*label).to_string())
}

pub(super) fn hex_u32(value: u32) -> String {
    format!("0x{value:08x}")
}

fn hex_u16(value: u16) -> String {
    format!("0x{value:04x}")
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct MaterialLowLevelDebug {
    pub(super) file_header: MaterialFileHeaderDebug,
    pub(super) shader_header: Option<MaterialShaderHeaderDebug>,
    pub(super) texture_offsets: Vec<MaterialTextureOffsetDebug>,
    pub(super) uv_color_sets: Vec<MaterialNamedSetDebug>,
    pub(super) color_sets: Vec<MaterialNamedSetDebug>,
    pub(super) additional_data: Vec<u8>,
    pub(super) data_set_size: usize,
    pub(super) shader_value_list_size: usize,
    pub(super) shader_value_count: usize,
}

pub(super) fn material_texture_paths_from_offsets(
    bytes: &[u8],
    fallback: &[String],
) -> Vec<String> {
    let Some(string_table_size) = read_u16_le(bytes, 8).map(usize::from) else {
        return fallback.to_vec();
    };
    let Some(texture_count) = bytes.get(12).copied().map(usize::from) else {
        return fallback.to_vec();
    };
    let Some(uv_set_count) = bytes.get(13).copied().map(usize::from) else {
        return fallback.to_vec();
    };
    let Some(color_set_count) = bytes.get(14).copied().map(usize::from) else {
        return fallback.to_vec();
    };

    let mut texture_offsets = Vec::with_capacity(texture_count);
    let mut offset = 16_usize;
    for _ in 0..texture_count {
        let Some(raw) = read_u32_le(bytes, offset) else {
            return fallback.to_vec();
        };
        texture_offsets.push(raw as u16);
        let Some(next) = checked_advance(offset, 4, bytes.len()) else {
            return fallback.to_vec();
        };
        offset = next;
    }

    let named_set_bytes = uv_set_count
        .checked_add(color_set_count)
        .and_then(|count| count.checked_mul(4));
    let Some(string_table_offset) =
        named_set_bytes.and_then(|size| checked_advance(offset, size, bytes.len()))
    else {
        return fallback.to_vec();
    };
    let Some(string_table) = read_bytes(bytes, string_table_offset, string_table_size) else {
        return fallback.to_vec();
    };

    let resolved = texture_offsets
        .into_iter()
        .enumerate()
        .map(|(index, string_offset)| {
            read_string_at(string_table, usize::from(string_offset))
                .or_else(|| fallback.get(index).cloned())
        })
        .collect::<Option<Vec<_>>>();

    resolved.unwrap_or_else(|| fallback.to_vec())
}

pub(super) fn material_low_level_debug(
    bytes: &[u8],
    texture_paths: &[String],
) -> Option<MaterialLowLevelDebug> {
    let version = read_u32_le(bytes, 0)?;
    let file_size = read_u16_le(bytes, 4)?;
    let data_set_size = read_u16_le(bytes, 6)?;
    let string_table_size = read_u16_le(bytes, 8)?;
    let shader_package_name_offset = read_u16_le(bytes, 10)?;
    let texture_count = *bytes.get(12)?;
    let uv_set_count = *bytes.get(13)?;
    let color_set_count = *bytes.get(14)?;
    let additional_data_size = *bytes.get(15)?;

    let mut offset = 16_usize;
    let mut texture_offsets_raw = Vec::with_capacity(usize::from(texture_count));
    for index in 0..usize::from(texture_count) {
        let raw = read_u32_le(bytes, offset)?;
        texture_offsets_raw.push((index, raw as u16, (raw >> 16) as u16));
        offset = checked_advance(offset, 4, bytes.len())?;
    }

    let mut uv_color_sets_raw = Vec::with_capacity(usize::from(uv_set_count));
    for index in 0..usize::from(uv_set_count) {
        uv_color_sets_raw.push((
            index,
            read_u16_le(bytes, offset)?,
            *bytes.get(offset + 2)?,
            *bytes.get(offset + 3)?,
        ));
        offset = checked_advance(offset, 4, bytes.len())?;
    }

    let mut color_sets_raw = Vec::with_capacity(usize::from(color_set_count));
    for index in 0..usize::from(color_set_count) {
        color_sets_raw.push((
            index,
            read_u16_le(bytes, offset)?,
            *bytes.get(offset + 2)?,
            *bytes.get(offset + 3)?,
        ));
        offset = checked_advance(offset, 4, bytes.len())?;
    }

    let string_table = read_bytes(bytes, offset, usize::from(string_table_size))?;
    offset = checked_advance(offset, usize::from(string_table_size), bytes.len())?;

    let additional_data = read_bytes(bytes, offset, usize::from(additional_data_size))?.to_vec();
    offset = checked_advance(offset, usize::from(additional_data_size), bytes.len())?;

    offset = checked_advance(offset, usize::from(data_set_size), bytes.len())?;

    let shader_header = if offset < bytes.len() {
        let shader_value_list_size = read_u16_le(bytes, offset)?;
        let shader_key_count = read_u16_le(bytes, offset + 2)?;
        let constant_count = read_u16_le(bytes, offset + 4)?;
        let sampler_count = read_u16_le(bytes, offset + 6)?;
        let flags = read_u32_le(bytes, offset + 8)?;
        let mut shader_offset = checked_advance(offset, 12, bytes.len())?;
        shader_offset = checked_advance(
            shader_offset,
            usize::from(shader_key_count) * 8,
            bytes.len(),
        )?;
        shader_offset =
            checked_advance(shader_offset, usize::from(constant_count) * 8, bytes.len())?;
        shader_offset =
            checked_advance(shader_offset, usize::from(sampler_count) * 12, bytes.len())?;
        checked_advance(
            shader_offset,
            usize::from(shader_value_list_size),
            bytes.len(),
        )?;

        Some(MaterialShaderHeaderDebug {
            shader_value_list_size,
            shader_key_count,
            constant_count,
            sampler_count,
            flags,
            flags_hex: hex_u32(flags),
        })
    } else {
        None
    };

    let texture_offsets = texture_offsets_raw
        .into_iter()
        .map(|(index, string_offset, flags)| MaterialTextureOffsetDebug {
            index,
            offset: string_offset,
            flags,
            flags_hex: hex_u16(flags),
            path: read_string_at(string_table, usize::from(string_offset))
                .or_else(|| texture_paths.get(index).cloned()),
        })
        .collect();
    let uv_color_sets = uv_color_sets_raw
        .into_iter()
        .map(
            |(index, name_offset, set_index, unknown1)| MaterialNamedSetDebug {
                index,
                name_offset,
                set_index,
                unknown1,
                name: read_string_at(string_table, usize::from(name_offset)),
            },
        )
        .collect();
    let color_sets = color_sets_raw
        .into_iter()
        .map(
            |(index, name_offset, set_index, unknown1)| MaterialNamedSetDebug {
                index,
                name_offset,
                set_index,
                unknown1,
                name: read_string_at(string_table, usize::from(name_offset)),
            },
        )
        .collect();
    let shader_value_list_size = shader_header
        .as_ref()
        .map(|header| usize::from(header.shader_value_list_size))
        .unwrap_or_default();

    Some(MaterialLowLevelDebug {
        file_header: MaterialFileHeaderDebug {
            version,
            version_hex: hex_u32(version),
            file_size,
            data_set_size,
            string_table_size,
            shader_package_name_offset,
            texture_count,
            uv_set_count,
            color_set_count,
            additional_data_size,
        },
        shader_header,
        texture_offsets,
        uv_color_sets,
        color_sets,
        additional_data,
        data_set_size: usize::from(data_set_size),
        shader_value_list_size,
        shader_value_count: shader_value_list_size / 4,
    })
}

pub(super) fn material_color_table_debug(
    color_table: Option<&ParsedColorTable>,
) -> Option<MaterialColorTableDebug> {
    match color_table? {
        ParsedColorTable::LegacyColorTable(table) => Some(MaterialColorTableDebug {
            kind: "Legacy".to_string(),
            row_count: table.rows.len(),
            rows: table
                .rows
                .iter()
                .enumerate()
                .map(|(index, row)| MaterialColorTableRowDebug {
                    index,
                    diffuse_color: Some(row.diffuse_color),
                    specular_color: Some(row.specular_color),
                    emissive_color: Some(row.emissive_color),
                    specular_strength: Some(row.specular_strength),
                    gloss_strength: Some(row.gloss_strength),
                    roughness: None,
                    metalness: None,
                    anisotropy: None,
                    tile_alpha: None,
                    tile_index: Some(dawntrail_tile_index(row.tile_set)),
                    sheen_rate: None,
                    sheen_tint: None,
                    sheen_aperture: None,
                    sphere_mask: None,
                    tile_set: Some(row.tile_set),
                    shader_index: None,
                    sphere_index: None,
                    tile_matrix: Some([
                        row.material_repeat_x,
                        row.material_skew[0],
                        row.material_skew[1],
                        row.material_repeat_y,
                    ]),
                    material_repeat: Some([row.material_repeat_x, row.material_repeat_y]),
                    material_skew: Some(row.material_skew),
                })
                .collect(),
        }),
        ParsedColorTable::DawntrailColorTable(table) => Some(MaterialColorTableDebug {
            kind: "Dawntrail".to_string(),
            row_count: table.rows.len(),
            rows: table
                .rows
                .iter()
                .enumerate()
                .map(|(index, row)| MaterialColorTableRowDebug {
                    index,
                    diffuse_color: Some(row.diffuse_color),
                    specular_color: Some(row.specular_color),
                    emissive_color: Some(row.emissive_color),
                    specular_strength: Some(row.unknown2),
                    gloss_strength: Some(row.unknown1),
                    roughness: Some(row.roughness),
                    metalness: Some(row.metalness),
                    anisotropy: Some(row.anisotropy),
                    tile_alpha: Some(row.tile_alpha),
                    tile_index: Some(dawntrail_tile_index(row.tile_set)),
                    sheen_rate: Some(row.sheen_rate),
                    sheen_tint: Some(row.sheen_tint),
                    sheen_aperture: Some(row.sheen_aperture),
                    sphere_mask: Some(row.sphere_mask),
                    tile_set: Some(row.tile_set),
                    shader_index: Some(row.shader_index),
                    sphere_index: Some(row.sphere_index),
                    tile_matrix: Some([
                        row.material_repeat[0],
                        row.material_repeat[1],
                        row.material_skew[0],
                        row.material_skew[1],
                    ]),
                    material_repeat: Some(row.material_repeat),
                    material_skew: Some(row.material_skew),
                })
                .collect(),
        }),
        ParsedColorTable::OpaqueColorTable(_) => Some(MaterialColorTableDebug {
            kind: "Opaque".to_string(),
            row_count: 0,
            rows: Vec::new(),
        }),
    }
}

fn material_color_dye_table_kind(color_dye_table: &ParsedColorDyeTable) -> String {
    match color_dye_table {
        ParsedColorDyeTable::LegacyColorDyeTable(_) => "Legacy".to_string(),
        ParsedColorDyeTable::DawntrailColorDyeTable(_) => "Dawntrail".to_string(),
        ParsedColorDyeTable::OpaqueColorDyeTable(_) => "Opaque".to_string(),
    }
}

pub(super) fn material_color_dye_table_debug(
    color_dye_table: Option<&ParsedColorDyeTable>,
) -> Option<MaterialColorDyeTableDebug> {
    match model_color_dye_table(color_dye_table)? {
        ModelColorDyeTable::Legacy(rows) => Some(MaterialColorDyeTableDebug {
            kind: "Legacy".to_string(),
            row_count: rows.len(),
            rows: rows
                .into_iter()
                .enumerate()
                .map(|(index, row)| MaterialColorDyeTableRowDebug {
                    index,
                    template: row.template,
                    channel: None,
                    diffuse: row.diffuse,
                    specular: row.specular,
                    emissive: row.emissive,
                    gloss: Some(row.gloss),
                    specular_strength: Some(row.specular_strength),
                    scalar3: None,
                    metalness: None,
                    roughness: None,
                    sheen_rate: None,
                    sheen_tint_rate: None,
                    sheen_aperture: None,
                    anisotropy: None,
                    sphere_map_index: None,
                    sphere_map_mask: None,
                })
                .collect(),
        }),
        ModelColorDyeTable::Dawntrail(rows) => Some(MaterialColorDyeTableDebug {
            kind: "Dawntrail".to_string(),
            row_count: rows.len(),
            rows: rows
                .into_iter()
                .enumerate()
                .map(|(index, row)| MaterialColorDyeTableRowDebug {
                    index,
                    template: row.template,
                    channel: Some(row.channel),
                    diffuse: row.diffuse,
                    specular: row.specular,
                    emissive: row.emissive,
                    gloss: None,
                    specular_strength: None,
                    scalar3: Some(row.scalar3),
                    metalness: Some(row.metalness),
                    roughness: Some(row.roughness),
                    sheen_rate: Some(row.sheen_rate),
                    sheen_tint_rate: Some(row.sheen_tint_rate),
                    sheen_aperture: Some(row.sheen_aperture),
                    anisotropy: Some(row.anisotropy),
                    sphere_map_index: Some(row.sphere_map_index),
                    sphere_map_mask: Some(row.sphere_map_mask),
                })
                .collect(),
        }),
        ModelColorDyeTable::Opaque => Some(MaterialColorDyeTableDebug {
            kind: "Opaque".to_string(),
            row_count: 0,
            rows: Vec::new(),
        }),
    }
}

pub(super) fn model_color_dye_table(
    color_dye_table: Option<&ParsedColorDyeTable>,
) -> Option<ModelColorDyeTable> {
    match color_dye_table? {
        ParsedColorDyeTable::LegacyColorDyeTable(table) => Some(ModelColorDyeTable::Legacy(
            table
                .rows
                .iter()
                .map(|row| ModelLegacyColorDyeTableRow {
                    template: row.template,
                    diffuse: row.diffuse,
                    specular: row.specular,
                    emissive: row.emissive,
                    gloss: row.gloss,
                    specular_strength: row.specular_strength,
                })
                .collect(),
        )),
        ParsedColorDyeTable::DawntrailColorDyeTable(table) => Some(ModelColorDyeTable::Dawntrail(
            table
                .rows
                .iter()
                .map(|row| ModelDawntrailColorDyeTableRow {
                    template: row.template,
                    channel: row.channel,
                    diffuse: row.diffuse,
                    specular: row.specular,
                    emissive: row.emissive,
                    scalar3: row.scalar3,
                    metalness: row.metalness,
                    roughness: row.roughness,
                    sheen_rate: row.sheen_rate,
                    sheen_tint_rate: row.sheen_tint_rate,
                    sheen_aperture: row.sheen_aperture,
                    anisotropy: row.anisotropy,
                    sphere_map_index: row.sphere_map_index,
                    sphere_map_mask: row.sphere_map_mask,
                })
                .collect(),
        )),
        ParsedColorDyeTable::OpaqueColorDyeTable(_) => Some(ModelColorDyeTable::Opaque),
    }
}
