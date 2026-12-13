use serde::{Deserialize, Serialize};

use crate::assets::character_make::CharacterAppearanceColors;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeaponCatalogPackage {
    pub generated_at: String,
    pub game_version: String,
    pub source: String,
    pub counts: WeaponCatalogCounts,
    #[serde(default)]
    pub stains: Vec<Stain>,
    pub items: Vec<WeaponCatalogItem>,
}

pub const WEAPON_CATALOG_SCHEMA_REVISION: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeaponCatalogCounts {
    pub items: usize,
    #[serde(default)]
    pub stains: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stain {
    pub id: u8,
    pub name: String,
    pub se_color: u32,
    pub ui_color: [u8; 4],
    pub shade: u8,
    pub sub_order: u8,
    pub metallic: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeaponCatalogItem {
    pub id: u32,
    pub name: String,
    pub description: String,
    pub icon: u32,
    pub item_ui_category: u32,
    pub item_search_category: u32,
    pub equip_slot_category: u32,
    pub price_mid: u32,
    pub price_low: u32,
    pub model_main: u64,
    pub model_sub: u64,
}

impl WeaponCatalogItem {
    pub fn primary_model(&self) -> PackedModelId {
        PackedModelId::from_raw(self.model_main)
    }

    pub fn secondary_model(&self) -> Option<PackedModelId> {
        (self.model_sub != 0).then(|| PackedModelId::from_raw(self.model_sub))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackedModelId {
    pub raw: u64,
    pub model_id: u16,
    pub variant_id: u16,
    pub body_id: u16,
}

impl PackedModelId {
    pub fn from_raw(raw: u64) -> Self {
        Self {
            raw,
            model_id: (raw & 0xffff) as u16,
            // Weapon Model{Main/Sub} 三段为 (model_id, body_id, variant_id)。
            // 例如 "w2001 b0102 v0001" 的 CSV 为 "2001, 102, 1, 0"。
            body_id: ((raw >> 16) & 0xffff) as u16,
            variant_id: ((raw >> 32) & 0xffff) as u16,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelData {
    pub bounds: ModelBounds,
    #[serde(default)]
    pub materials: Vec<ModelMaterial>,
    #[serde(default)]
    pub textures: Vec<ModelTexture>,
    pub meshes: Vec<ModelMesh>,
}

/// Pure renderable CPU model asset stored in [`Assets`](crate::assets::Assets).
///
/// Strips display metadata, source file lists, and load diagnostics so two
/// models with identical visual content share the same content-addressed
/// [`AssetId`](crate::assets::AssetId) and GPU cache entry.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAsset {
    pub bounds: ModelBounds,
    #[serde(default)]
    pub materials: Vec<ModelMaterial>,
    #[serde(default)]
    pub textures: Vec<ModelTexture>,
    #[serde(default)]
    pub meshes: Vec<ModelMesh>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mesh_components: Vec<u16>,
}

impl From<ModelData> for ModelAsset {
    fn from(value: ModelData) -> Self {
        Self {
            bounds: value.bounds,
            materials: value.materials,
            textures: value.textures,
            meshes: value.meshes,
            mesh_components: Vec::new(),
        }
    }
}

impl From<&ModelData> for ModelAsset {
    fn from(value: &ModelData) -> Self {
        value.clone().into()
    }
}

/// Loaded FFXIV model together with source metadata, resolved paths, and
/// structured load diagnostics.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedModel {
    pub item_id: u32,
    pub item_name: String,
    pub model_main: PackedModelId,
    pub model_sub: Option<PackedModelId>,
    #[serde(default)]
    pub stain_ids: [u8; 2],
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub load_diagnostics: Vec<ModelLoadDiagnostic>,
    pub loaded_paths: Vec<String>,
    pub bounds: ModelBounds,
    #[serde(default)]
    pub materials: Vec<ModelMaterial>,
    #[serde(default)]
    pub textures: Vec<ModelTexture>,
    pub meshes: Vec<ModelMesh>,
}

impl LoadedModel {
    pub fn to_model_data(&self) -> ModelData {
        ModelData {
            bounds: self.bounds,
            materials: self.materials.clone(),
            textures: self.textures.clone(),
            meshes: self.meshes.clone(),
        }
    }

    /// Convert to a pure visual [`ModelAsset`] suitable for [`Assets`](crate::assets::Assets).
    pub fn to_asset(&self) -> ModelAsset {
        let mesh_components = self
            .meshes
            .iter()
            .map(|mesh| weapon_model_mesh_component_index(self, mesh))
            .collect();
        ModelAsset {
            bounds: self.bounds,
            materials: self.materials.clone(),
            textures: self.textures.clone(),
            meshes: self.meshes.clone(),
            mesh_components,
        }
    }

    /// Consume this loaded model into a pure visual [`ModelAsset`] without cloning textures/meshes.
    pub fn into_asset(self) -> ModelAsset {
        let mesh_components = self
            .meshes
            .iter()
            .map(|mesh| weapon_model_mesh_component_index(&self, mesh))
            .collect();
        ModelAsset {
            bounds: self.bounds,
            materials: self.materials,
            textures: self.textures,
            meshes: self.meshes,
            mesh_components,
        }
    }

    /// Convert loader diagnostics into structured [`DiagnosticEvent`](crate::diagnostics::DiagnosticEvent)s.
    pub fn diagnostic_events(&self) -> Vec<crate::diagnostics::DiagnosticEvent> {
        use crate::diagnostics::{DiagnosticCode, DiagnosticDomain, DiagnosticEvent};
        let mut events = Vec::new();
        for diag in &self.load_diagnostics {
            if diag.candidates.is_empty() {
                events.push(DiagnosticEvent::warning(
                    DiagnosticDomain::Asset,
                    DiagnosticCode::MissingResource,
                    diag.error.clone(),
                ));
                continue;
            }
            for candidate in &diag.candidates {
                let code = match candidate.status {
                    ModelLoadCandidateStatus::Missing => DiagnosticCode::MissingResource,
                    ModelLoadCandidateStatus::ReadError => DiagnosticCode::ResourceReadFailed,
                    ModelLoadCandidateStatus::ParseError => DiagnosticCode::ParseFailed,
                };
                events.push(
                    DiagnosticEvent::warning(
                        DiagnosticDomain::Asset,
                        code,
                        candidate.error.clone(),
                    )
                    .with_path(candidate.path.clone()),
                );
            }
        }
        events
    }
}

impl From<LoadedModel> for ModelAsset {
    fn from(value: LoadedModel) -> Self {
        value.into_asset()
    }
}

impl From<&LoadedModel> for ModelAsset {
    fn from(value: &LoadedModel) -> Self {
        value.to_asset()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelLoadRole {
    Primary,
    Secondary,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelLoadDiagnostic {
    pub role: ModelLoadRole,
    pub model: PackedModelId,
    pub candidates: Vec<ModelLoadCandidateDiagnostic>,
    pub error: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelLoadCandidateStatus {
    Missing,
    ReadError,
    ParseError,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelLoadCandidateDiagnostic {
    pub path: String,
    pub status: ModelLoadCandidateStatus,
    pub error: String,
}

impl From<&LoadedModel> for ModelData {
    fn from(value: &LoadedModel) -> Self {
        value.to_model_data()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelBounds {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub center: [f32; 3],
    pub radius: f32,
}

impl Default for ModelBounds {
    fn default() -> Self {
        Self {
            min: [0.0; 3],
            max: [0.0; 3],
            center: [0.0; 3],
            radius: 1.0,
        }
    }
}

/// Authored mesh level and the squared transition distances of the renderable
/// levels in its source MDL. A missing level has no geometry.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMeshLod {
    pub level: u8,
    pub ranges: [Option<f32>; 3],
}

impl Default for ModelMeshLod {
    fn default() -> Self {
        Self { level: 0, ranges: [Some(0.0), None, None] }
    }
}

impl ModelMeshLod {
    pub(crate) fn selected_level(self, distance_squared: f32, forced: Option<u8>) -> Option<u8> {
        let mut available = self.ranges.iter().enumerate()
            .filter_map(|(i, range)| range.map(|range| (i as u8, range)));
        let (mut selected, mut end) = available.next()?;
        for (level, next_end) in available {
            let advance = match forced {
                Some(request) => level <= request,
                // The resource loader adds 25 to each authored squared range
                // before the selector compares it with the squared distance.
                None => distance_squared >= end + 25.0,
            };
            if !advance { break; }
            selected = level;
            end = next_end;
        }
        Some(selected)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMesh {
    #[serde(default)]
    pub lod: ModelMeshLod,
    pub path: String,
    pub part_index: u32,
    #[serde(default)]
    pub mesh_category: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submesh: Option<ModelSubmeshInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shape_influences: Vec<ModelShapeInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shape_targets: Vec<ModelShapeTarget>,
    pub material_index: u16,
    #[serde(default)]
    pub material_slot: usize,
    pub material_name: String,
    pub color: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bone_table: Option<ModelBoneTable>,
    pub vertices: Vec<ModelVertex>,
    pub indices: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSubmeshInfo {
    pub index: usize,
    pub table_index: usize,
    pub attribute_index_mask: u32,
    /// 10-bit IMC variant mask (`A..=J` -> bits `0..=9`) from this model component's IMC entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imc_attribute_mask: Option<u16>,
    pub attribute_index_mask_hex: String,
    pub attribute_names: Vec<String>,
    pub bone_start_index: u16,
    pub bone_count: u16,
}

impl ModelSubmeshInfo {
    /// MDL names are stored only for the set bits, in ascending bit order.
    pub fn attribute_entries(&self) -> impl Iterator<Item = (u32, &str)> {
        (0..u32::BITS)
            .map(|bit| 1u32 << bit)
            .filter(|bit| self.attribute_index_mask & bit != 0)
            .zip(self.attribute_names.iter().map(String::as_str))
    }

    /// Project a 10-bit IMC variant mask (`A..=J` -> bits `0..=9`) onto this
    /// submesh's MDL-local `attribute_index_mask` space by attribute name.
    /// Non-variant attributes (`atr_lod`, `atr_ude`, `atr_hij`, `atr_arm`, etc.)
    /// remain enabled so IMC never hides them.
    pub fn imc_enabled_attribute_mask(&self, imc_mask: u16) -> u32 {
        let mut enabled = self.attribute_index_mask;
        for (local_bit, name) in self.attribute_entries() {
            if !crate::assets::imc::is_attribute_enabled_by_imc(name, Some(imc_mask)) {
                enabled &= !local_bit;
            }
        }
        enabled
    }

    /// Whether every IMC variant attribute required by this submesh is enabled
    /// by `imc_mask` (non-variant attributes are unaffected; `None` keeps all).
    pub fn is_visible_for_imc(&self, imc_mask: Option<u16>) -> bool {
        imc_mask.is_none_or(|mask| {
            self.attribute_index_mask & !self.imc_enabled_attribute_mask(mask) == 0
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelShapeInfo {
    pub index: usize,
    pub name: Option<String>,
    pub shape_index_mask: u32,
    pub shape_index_mask_hex: String,
    pub shape_mesh_index: usize,
    pub shape_value_count: u32,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelShapeTarget {
    pub shape: ModelShapeInfo,
    pub vertex_deltas: Vec<ModelShapeVertexDelta>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelShapeVertexDelta {
    pub vertex_index: u32,
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelMeshDrawRole {
    #[default]
    Normal,
    Glass,
    LightShaft,
    ShadowOnly,
    VerticalFog,
    MaterialChange,
    CrestChange,
}

impl ModelMeshDrawRole {
    pub fn renders_in_main_pass(self) -> bool {
        matches!(
            self,
            ModelMeshDrawRole::Normal
                | ModelMeshDrawRole::Glass
                | ModelMeshDrawRole::VerticalFog
                | ModelMeshDrawRole::MaterialChange
                | ModelMeshDrawRole::CrestChange
        )
    }

    pub fn forces_transparent_pass(self) -> bool {
        matches!(self, ModelMeshDrawRole::Glass)
    }
}

pub fn mesh_draw_role_for_category(category: Option<&str>) -> ModelMeshDrawRole {
    let Some(category) = category else {
        return ModelMeshDrawRole::Normal;
    };

    match category.to_ascii_lowercase().as_str() {
        "glass" => ModelMeshDrawRole::Glass,
        "lightshaft" | "light_shaft" => ModelMeshDrawRole::LightShaft,
        "shadow" | "terrainshadow" | "terrain_shadow" => ModelMeshDrawRole::ShadowOnly,
        "verticalfog" | "vertical_fog" => ModelMeshDrawRole::VerticalFog,
        "materialchange" | "material_change" => ModelMeshDrawRole::MaterialChange,
        "crestchange" | "crest_change" => ModelMeshDrawRole::CrestChange,
        _ => ModelMeshDrawRole::Normal,
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelBoneTable {
    pub index: usize,
    pub bone_count: u32,
    pub bone_indices: Vec<u16>,
    pub bone_names: Vec<Option<String>>,
}

/// Per-instance terrain.shpk plate edge constants in model space.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerrainPlateEdges {
    pub x: [f32; 4],
    pub z: [f32; 4],
    pub normal_bias: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WaterOptics {
    pub color_mode: WaterColorMode,
    /// Retail PS multiplies the depth difference by this coefficient.
    pub depth_rate: f32,
    pub reflection_power: f32,
    #[serde(default)]
    pub caustics_power: f32,
    pub distance_offset: f32,
    pub shore_rate: f32,
    pub sea_wave_scale: f32,
    pub wave_time: [f32; 2],
    pub wave_scale: [f32; 4],
    pub wave_speed: [f32; 2],
    pub second_normal_scale: f32,
    #[serde(default)]
    pub shore_foam: Option<ShoreFoam>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShoreFoam {
    pub scale: f32,
    pub speed: f32,
    pub depth_rate: f32,
    pub distortion: [f32; 2],
}

impl WaterOptics {
    pub(crate) fn package_default(river: bool) -> Self {
        Self {
            color_mode: WaterColorMode::Distance,
            depth_rate: if river { 50. } else { 100. },
            reflection_power: 0.25,
            caustics_power: if river { 0.75 } else { 0.5 },
            distance_offset: 50.,
            shore_rate: 0.3,
            sea_wave_scale: 50.,
            wave_time: [15.; 2],
            wave_scale: [1., 1., 2., 2.],
            wave_speed: [1.; 2],
            second_normal_scale: 1.,
            shore_foam: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterColorMode {
    #[default]
    Distance,
    Depth,
    WaterDepth,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RiverWhitecap {
    pub uv_scales: [[f32; 2]; 3],
    pub scroll_speeds: [f32; 3],
    pub time_scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVertex {
    pub position: [f32; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_weights: Option<ModelBlendWeights>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend_indices: Option<ModelBlendIndices>,
    pub normal: [f32; 3],
    #[serde(default)]
    pub uv0: [f32; 2],
    #[serde(default)]
    pub uv1: [f32; 2],
    #[serde(default)]
    pub uv2: [f32; 2],
    #[serde(default)]
    pub uv3: [f32; 2],
    /// MDL TEXCOORD2.xy, used by river whitecaps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texcoord2: Option<[f32; 2]>,
    /// MDL TEXCOORD5, the terrain plate edge weights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub texcoord5: Option<[f32; 4]>,
    #[serde(default)]
    pub bitangent: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal1: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitangent1: Option<[f32; 4]>,
    #[serde(default)]
    pub color: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color1: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow0: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow1: Option<[f32; 4]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelBlendWeights {
    pub count: u8,
    pub values: [f32; 8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelBlendIndices {
    pub count: u8,
    pub values: [u8; 8],
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelLegacyColorDyeTableRow {
    pub template: u16,
    pub diffuse: bool,
    pub specular: bool,
    pub emissive: bool,
    pub gloss: bool,
    pub specular_strength: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDawntrailColorDyeTableRow {
    pub template: u16,
    pub channel: u8,
    pub diffuse: bool,
    pub specular: bool,
    pub emissive: bool,
    pub scalar3: bool,
    pub metalness: bool,
    pub roughness: bool,
    pub sheen_rate: bool,
    pub sheen_tint_rate: bool,
    pub sheen_aperture: bool,
    pub anisotropy: bool,
    pub sphere_map_index: bool,
    pub sphere_map_mask: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", content = "rows", rename_all = "camelCase")]
pub enum ModelColorDyeTable {
    Legacy(Vec<ModelLegacyColorDyeTableRow>),
    Dawntrail(Vec<ModelDawntrailColorDyeTableRow>),
    Opaque,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StainingApplicationReport {
    pub rows_considered: usize,
    pub rows_changed: usize,
    pub rows_skipped_no_stain: usize,
    pub rows_skipped_missing_template: usize,
    pub rows_unavailable: usize,
    pub template_kind_mismatch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelStainingApplication {
    pub stain_ids: [u8; 2],
    pub template_path: String,
    pub report: StainingApplicationReport,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMaterialReferenceFallback {
    pub kind: ModelMaterialReferenceFallbackKind,
    pub requested_name: String,
    pub source_slot: usize,
    pub source_material_index: u16,
    pub source_name: String,
    pub source_path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelMaterialReferenceFallbackKind {
    SameIndexLoadedMaterial,
    SameIndexLoadedColorTable,
}

/// 角色级颜色在单个材质上的落地：数据侧只存储（按 shader family 决定的
/// 全量角色色 + 面妆 decal 贴图索引），哪些通道被消费由渲染侧按
/// family/GetMaterialValue 判定（skin 全收；hair 收 main/mesh；iris 收
/// 眼色；charactertattoo 收 option）。
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMaterialCharacterColors {
    pub colors: CharacterAppearanceColors,
    /// 面妆 decal 贴图（`chara/common/texture/decal_face/_decal_*.tex`）在
    /// 模型纹理列表中的索引；仅脸部件的 skin family 材质可能携带。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decal_texture: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct VerticalFogMaterial {
    pub layer_color: [f32; 4],
    pub scroll: [f32; 2],
    pub layer_depth: f32,
    pub layer_spread: f32,
    pub uv_scale: f32,
    pub layer_density: f32,
    pub color_falloff: f32,
    pub color: [f32; 4],
    pub density: f32,
    pub radial_fade: Option<[f32; 2]>,
    pub vertex_alpha: bool,
}

impl Default for VerticalFogMaterial {
    fn default() -> Self {
        Self {
            layer_color: [1.; 4],
            scroll: [10., 0.],
            layer_depth: 10.,
            layer_spread: 0.5,
            uv_scale: 0.01,
            layer_density: 0.05,
            color_falloff: 0.5,
            color: [0.8, 0.8, 0.8, 1.0],
            density: 0.01,
            radial_fade: None,
            vertex_alpha: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMaterial {
    /// Preview toon diffuse levels. Zero (default) keeps the retail material path.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub toon_bands: u8,
    /// Retail characterinc diffuse/specular ramp, selected by the two ToonIndex constants.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toon_ramp_texture: Option<usize>,
    /// Composed company crest on this material's second UV set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crest_texture: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertical_fog: Option<VerticalFogMaterial>,
    pub slot: usize,
    pub material_index: u16,
    pub name: String,
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_fallback: Option<ModelMaterialReferenceFallback>,
    pub shader_package_name: Option<String>,
    #[serde(default)]
    pub render_mode: MaterialRenderMode,
    #[serde(default)]
    pub alpha_mode: MaterialAlphaMode,
    #[serde(default)]
    pub alpha_threshold: f32,
    #[serde(default)]
    pub draw_depth_mode: MaterialDrawDepthMode,
    #[serde(default)]
    pub lighting_mode: MaterialLightingMode,
    #[serde(default)]
    pub specular_type: MaterialSpecularType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specular_type_raw: Option<u32>,
    #[serde(default)]
    pub flow_mode: MaterialFlowMode,
    #[serde(default)]
    pub value_mode: MaterialValueMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_mode_raw: Option<u32>,
    #[serde(default)]
    pub sub_color_mode: MaterialSubColorMode,
    #[serde(default)]
    pub decal_color_mode: MaterialDecalColorMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decal_color_mode_raw: Option<u32>,
    #[serde(default)]
    pub skin_value_mode: MaterialSkinValueMode,
    #[serde(default)]
    pub character_scroll_variant: MaterialCharacterScrollVariant,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_scroll_variant_raw: Option<u32>,
    /// `characterscroll.shpk` UV1 scroll slot 0 (`[scale_u, scale_v, speed_u, speed_v]`).
    #[serde(default = "default_material_character_scroll_slot")]
    pub character_scroll_slot0: [f32; 4],
    /// `characterscroll.shpk` UV1 scroll slot 1 (`[scale_u, scale_v, speed_u, speed_v]`).
    #[serde(default = "default_material_character_scroll_slot")]
    pub character_scroll_slot1: [f32; 4],
    #[serde(default)]
    pub transparency: f32,
    #[serde(default = "default_material_water_deep_color")]
    pub water_deep_color: [f32; 4],
    #[serde(default = "default_material_water_refraction_color")]
    pub water_refraction_color: [f32; 4],
    #[serde(default = "default_material_water_whitecap_color")]
    pub water_whitecap_color: [f32; 4],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub river_whitecap: Option<RiverWhitecap>,
    #[serde(default)]
    pub water_optics: Option<WaterOptics>,
    #[serde(default = "default_lip_roughness_scale")]
    pub lip_roughness_scale: f32,
    #[serde(default = "default_material_alpha_aperture")]
    pub alpha_aperture: f32,
    #[serde(default)]
    pub alpha_offset: f32,
    /// Descriptive name for material constant 0xAD94E254. Installed character
    /// pixel shaders use it as `mix(vertex_alpha, 1, value)` before combining
    /// vertex alpha with the selected texture alpha channel.
    #[serde(default)]
    pub vertex_alpha_to_one: f32,
    #[serde(default = "default_material_shadow_alpha_threshold")]
    pub shadow_alpha_threshold: f32,
    #[serde(default = "default_material_glass_ior")]
    pub glass_ior: f32,
    #[serde(default = "default_material_glass_thickness_max")]
    pub glass_thickness_max: f32,
    #[serde(default)]
    pub vertex_color_emissive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_surface: Option<BgSurfaceParameters>,
    /// crystal.shpk material buffer byte 356 (0xEEF5665F).
    #[serde(default)]
    pub crystal_env_blend: f32,
    #[serde(default = "default_material_normal_scale")]
    pub normal_scale: f32,
    #[serde(default = "default_material_normal_scale")]
    pub multi_normal_scale: f32,
    #[serde(default = "default_material_normal_scale")]
    pub detail_normal_scale: f32,
    #[serde(default = "default_material_normal_scale")]
    pub multi_detail_normal_scale: f32,
    #[serde(default)]
    pub tile_index: f32,
    #[serde(default = "default_material_tile_alpha")]
    pub tile_alpha: f32,
    #[serde(default = "default_material_tile_scale")]
    pub tile_scale: [f32; 2],
    #[serde(default)]
    pub toon_index: f32,
    #[serde(default = "default_material_toon_light_scale")]
    pub toon_light_scale: f32,
    #[serde(default = "default_material_toon_light_spec_aperture")]
    pub toon_light_spec_aperture: f32,
    #[serde(default = "default_material_toon_reflection_scale")]
    pub toon_reflection_scale: f32,
    #[serde(default = "default_material_toon_spec_index")]
    pub toon_spec_index: f32,
    #[serde(default)]
    pub sheen_rate: f32,
    #[serde(default)]
    pub sheen_tint_rate: f32,
    #[serde(default = "default_material_sheen_aperture")]
    pub sheen_aperture: f32,
    #[serde(default)]
    pub sphere_map_index: f32,
    #[serde(default)]
    pub detail_id: f32,
    #[serde(default)]
    pub multi_detail_id: f32,
    #[serde(default = "default_material_detail_color")]
    pub detail_color: [f32; 4],
    #[serde(default = "default_material_detail_color")]
    pub multi_detail_color: [f32; 4],
    #[serde(default = "default_material_detail_color_strength")]
    pub detail_color_strength: [f32; 4],
    #[serde(default = "default_material_shader_diffuse_color")]
    pub shader_diffuse_color: [f32; 4],
    #[serde(default = "default_material_shader_diffuse_color")]
    pub shader_multi_diffuse_color: [f32; 4],
    #[serde(default = "default_material_shader_emissive_color")]
    pub shader_emissive_color: [f32; 4],
    #[serde(default = "default_material_shader_emissive_color")]
    pub shader_multi_emissive_color: [f32; 4],
    #[serde(default = "default_material_outline_color")]
    pub outline_color: [f32; 4],
    #[serde(default)]
    pub outline_width: f32,
    #[serde(default = "default_material_specular_color_mask")]
    pub specular_color_mask: [f32; 4],
    #[serde(default = "default_material_ssao_mask")]
    pub ssao_mask: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient_occlusion_mask: Option<f32>,
    #[serde(default)]
    pub texture_mip_bias: f32,
    #[serde(default)]
    pub tile_mip_bias_offset: f32,
    #[serde(default)]
    pub shadow_pos_offset: f32,
    #[serde(default = "default_material_vertex_movement")]
    pub vertex_movement_scale: f32,
    #[serde(default = "default_material_vertex_movement")]
    pub vertex_movement_max_length: f32,
    #[serde(default = "default_material_detail_uv_scale")]
    pub detail_color_uv_scale: [f32; 4],
    #[serde(default = "default_material_detail_uv_scale")]
    pub detail_normal_uv_scale: [f32; 4],
    #[serde(default)]
    pub uv_scroll: [f32; 4],
    /// bg 域逐贴图 UV 缩放:每常量 4 浮点 = map0.xy + map1.xy(缺省 1)。
    #[serde(default = "default_material_uv_scale")]
    pub color_uv_scale: [f32; 4],
    #[serde(default = "default_material_uv_scale")]
    pub normal_uv_scale: [f32; 4],
    #[serde(default = "default_material_uv_scale")]
    pub specular_uv_scale: [f32; 4],
    /// iris.shpk 眼白 g_WhiteEyeColor(iris 家族消费;缺省恒等白)。
    #[serde(default = "default_material_white_eye_color")]
    pub white_eye_color: [f32; 4],
    /// iris.shpk 角膜环:g_IrisRingColor(rgb;a 为渲染侧启用标记)。
    #[serde(default = "default_material_iris_ring_color")]
    pub iris_ring_color: [f32; 4],
    /// g_IrisRingEmissiveIntensity(缺省 0.25,同 MeddleTools)。
    #[serde(default = "default_material_iris_ring_emissive_intensity")]
    pub iris_ring_emissive_intensity: f32,
    /// g_IrisRingUvRadius.xy(环带内/外半径,uv 空间)。
    #[serde(default = "default_material_iris_ring_uv_radius")]
    pub iris_ring_uv_radius: [f32; 2],
    /// g_IrisRingUvFadeWidth.xy(内/外缘渐变宽)。
    #[serde(default = "default_material_iris_ring_uv_fade_width")]
    pub iris_ring_uv_fade_width: [f32; 2],
    #[serde(default = "default_material_lightshaft_color")]
    pub lightshaft_color: [f32; 4],
    #[serde(default)]
    pub lightshaft_tex_anim: [f32; 4],
    #[serde(default = "default_material_lightshaft_tex_u")]
    pub lightshaft_tex_u: [f32; 4],
    #[serde(default = "default_material_lightshaft_tex_v")]
    pub lightshaft_tex_v: [f32; 4],
    #[serde(default)]
    pub lightshaft_ray: [f32; 4],
    #[serde(default)]
    pub lightshaft_type: MaterialLightShaftType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightshaft_type_raw: Option<u32>,
    #[serde(default)]
    pub lightshaft_angle_clip: f32,
    #[serde(default = "default_material_lightshaft_near_clip")]
    pub lightshaft_near_clip: f32,
    #[serde(default = "default_material_opacity")]
    pub opacity: f32,
    #[serde(default = "default_render_backfaces")]
    pub render_backfaces: bool,
    #[serde(default)]
    pub apply_vertex_color: bool,
    #[serde(default)]
    pub has_color_dye_table: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_dye_table: Option<ModelColorDyeTable>,
    /// Unstained ColorTable rows retained for fast runtime dye previews.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_table_rows: Option<Vec<ColorTableRowColors>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staining_application: Option<ModelStainingApplication>,
    /// 角色级颜色（仅角色拼装加载提供 appearance 时写入；武器/装备渲染恒为
    /// None，uniform 尾部角色色通道全零，对现有渲染零影响）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_colors: Option<ModelMaterialCharacterColors>,
    #[serde(default)]
    pub texture_arrays: ModelMaterialTextureArrays,
    pub fallback_color: [f32; 3],
    pub diffuse_color: [f32; 3],
    pub specular_color: [f32; 3],
    pub emissive_color: [f32; 3],
    pub roughness: f32,
    pub metalness: f32,
    #[serde(default)]
    pub texture_indices: Vec<usize>,
    #[serde(default)]
    pub base_color_texture: Option<usize>,
    /// Compatibility `base × colorset` 组合在 shader 内逐像素执行时的
    /// ColorTable diffuse ramp（`baked://…#colorset-diffuse`）；base 保持
    /// 原始全分辨率 diffuse。无真实 diffuse 的材质不设置此字段，base 即 ramp。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colorset_diffuse_texture: Option<usize>,
    #[serde(default)]
    pub secondary_base_color_texture: Option<usize>,
    #[serde(default)]
    pub normal_texture: Option<usize>,
    #[serde(default)]
    pub secondary_normal_texture: Option<usize>,
    #[serde(default)]
    pub mask_texture: Option<usize>,
    #[serde(default)]
    pub skin_diffuse_texture: Option<usize>,
    #[serde(default)]
    pub skin_normal_texture: Option<usize>,
    #[serde(default)]
    pub skin_mask_texture: Option<usize>,
    #[serde(default)]
    pub material_map_texture: Option<usize>,
    #[serde(default)]
    pub multi_map_texture: Option<usize>,
    #[serde(default)]
    pub specular_texture: Option<usize>,
    #[serde(default)]
    pub secondary_specular_texture: Option<usize>,
    #[serde(default)]
    pub emissive_texture: Option<usize>,
    #[serde(default)]
    pub environment_texture: Option<usize>,
    /// Explicit `g_SamplerCatchlight` (`0xFEA0F3D2`) texture used by
    /// `characterscroll.shpk` (2D scroll source) and `characterreflection.shpk`
    /// (view-space normal MatCap reflection map).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catchlight_texture: Option<usize>,
    #[serde(default)]
    pub material_properties_texture: Option<usize>,
    #[serde(default)]
    pub tile_properties_texture: Option<usize>,
    #[serde(default)]
    pub sheen_properties_texture: Option<usize>,
    #[serde(default)]
    pub sphere_properties_texture: Option<usize>,
    #[serde(default)]
    pub tile_matrix_texture: Option<usize>,
    #[serde(default)]
    pub index_texture: Option<usize>,
    #[serde(default)]
    pub water_wave_texture: Option<usize>,
    #[serde(default)]
    pub water_wave1_texture: Option<usize>,
    #[serde(default)]
    pub water_whitecap_texture: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_caustics_texture: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrinkle_mask_texture: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BgSurfaceParameters {
    /// Enabled stochastic texture layers, from bg.shpk selector 0x36f72d5f.
    #[serde(default)]
    pub noise_layers: u8,
    #[serde(default = "default_bg_noise_range")]
    pub noise_range: [f32; 4],
    pub specular: [f32; 3],
    pub multi_specular: [f32; 3],
    #[serde(default)]
    pub alpha_multi_param: [f32; 4],
    pub emissive_glare_power: f32,
}

pub(crate) fn default_bg_noise_range() -> [f32; 4] {
    [50., 100., 50., 100.]
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelMaterialTextureArrays {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_normal: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile_orb: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail_diffuse: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail_normal: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sphere_map: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialRenderMode {
    #[default]
    Opaque,
    Transparent,
    Glass,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialAlphaMode {
    #[default]
    Opaque,
    Mask,
    Blend,
    Glass,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialDrawDepthMode {
    #[default]
    None,
    Dither,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialLightingMode {
    #[default]
    Default,
    Enabled,
    Disabled,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialSpecularType {
    #[default]
    Default,
    Mask,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialFlowMode {
    #[default]
    Standard,
    Flow,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialValueMode {
    #[default]
    Single,
    Multi,
    AlphaMulti,
    AlphaMulti2,
    AlphaMulti3,
    MultiMaterial,
    Compatibility,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialSubColorMode {
    #[default]
    None,
    Face,
    Hair,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialDecalColorMode {
    #[default]
    Off,
    Alpha,
    Rgba,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialSkinValueMode {
    #[default]
    None,
    Face,
    Body,
    BodyJjm,
    FaceEmissive,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialCharacterScrollVariant {
    #[default]
    None,
    Value69eb4ae0,
    ValueD21b9bed,
    Value9a8a46f5,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialLightShaftType {
    #[default]
    None,
    Type0,
    Type1,
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum MaterialShaderFamily {
    Character,
    Skin,
    Hair,
    Iris,
    CharacterStockings,
    CharacterGlass,
    CharacterReflection,
    CharacterTransparency,
    CharacterScroll,
    CharacterTattoo,
    CharacterOcclusion,
    Bg,
    BgUvScroll,
    Crystal,
    LightShaft,
    VerticalFog,
    Water,
    #[default]
    Unknown,
}

impl MaterialShaderFamily {
    pub(crate) fn has_vertex_color_mode(self) -> bool {
        matches!(
            self,
            Self::Character
                | Self::CharacterScroll
                | Self::CharacterStockings
                | Self::CharacterTransparency
        )
    }

    pub(crate) fn has_cloth_lighting(self) -> bool {
        matches!(
            self,
            Self::Character
                | Self::CharacterGlass
                | Self::CharacterStockings
                | Self::CharacterTransparency
                | Self::CharacterScroll
        )
    }

    pub(crate) fn uses_sphere_map(self) -> bool {
        self.has_cloth_lighting() || self == Self::Iris
    }

    pub(crate) fn has_character_wind(self) -> bool {
        self.has_cloth_lighting()
            || matches!(
                self,
                Self::Hair
                    | Self::Skin
                    | Self::Iris
                    | Self::CharacterOcclusion
                    | Self::CharacterTattoo
                    | Self::CharacterReflection
            )
    }
}

pub fn material_shader_family(shader_package_name: Option<&str>) -> MaterialShaderFamily {
    let Some(shader_package_name) = shader_package_name else {
        return MaterialShaderFamily::Unknown;
    };
    let normalized = shader_package_name.replace('\\', "/");
    let file_name = normalized
        .rsplit('/')
        .next()
        .unwrap_or(normalized.as_str())
        .trim_start_matches("meddle ")
        .trim()
        .to_ascii_lowercase();

    match file_name.as_str() {
        "character.shpk" | "characterlegacy.shpk" | "characterinc.shpk" => {
            MaterialShaderFamily::Character
        }
        "verticalfog.shpk" => MaterialShaderFamily::VerticalFog,
        "skin.shpk" => MaterialShaderFamily::Skin,
        "hair.shpk" => MaterialShaderFamily::Hair,
        "iris.shpk" => MaterialShaderFamily::Iris,
        "characterstockings.shpk" => MaterialShaderFamily::CharacterStockings,
        "characterglass.shpk" => MaterialShaderFamily::CharacterGlass,
        "characterreflection.shpk" => MaterialShaderFamily::CharacterReflection,
        "charactertransparency.shpk" => MaterialShaderFamily::CharacterTransparency,
        "characterscroll.shpk" => MaterialShaderFamily::CharacterScroll,
        "charactertattoo.shpk" => MaterialShaderFamily::CharacterTattoo,
        "characterocclusion.shpk" => MaterialShaderFamily::CharacterOcclusion,
        // bgprop(家具/物件简单 PBR)与 bgcrestchange(纹章)按 MeddleTools
        // 消费与 bg.shpk 相同的 PBR 通道(specmap.G→roughness、B→metallic),
        // 并入 Bg 家族走同一渲染路径。
        "bg.shpk" | "bgcolorchange.shpk" | "bgprop.shpk" | "bgcrestchange.shpk" => {
            MaterialShaderFamily::Bg
        }
        "bguvscroll.shpk" => MaterialShaderFamily::BgUvScroll,
        "crystal.shpk" => MaterialShaderFamily::Crystal,
        "lightshaft.shpk" => MaterialShaderFamily::LightShaft,
        "water.shpk" | "river.shpk" => MaterialShaderFamily::Water,
        _ => MaterialShaderFamily::Unknown,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedModel {
    pub meshes: Vec<PreparedMesh>,
    #[serde(default)]
    pub runtime_geometry_requirements: PreparedModelRuntimeGeometryRequirements,
}

/// 模型运行时要正确呈现所需的运行时几何能力。`skeleton_pose`/
/// `skinning_matrices` 表示**模型含蒙皮负载**（bone_table + 顶点 blend 数据），
/// 不是“渲染器尚未支持”的缺项清单：当调用方把 `ModelSkeleton` 传入渲染 API
/// 开启蒙皮（`ModelRenderContext::create_model_with_skeleton`）时，这两位
/// 由调用方视为已满足；race_deformer（装备骨骼形变）无对应实现，仍是真实缺项。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedModelRuntimeGeometryRequirements {
    pub shape_name_id_mapping: bool,
    pub enabled_shape_mask: bool,
    pub enabled_attribute_mask: bool,
    pub skeleton_pose: bool,
    pub skinning_matrices: bool,
    pub race_deformer: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedModelOptions {
    /// 显式启用的 submesh attribute 位。缺省时按各 MDL 的 IMC 掩码选择；
    /// 无 IMC 的 submesh 缺省启用位为 0。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_attribute_mask: Option<u32>,
    /// 按 attribute **名**启用：submesh 的必需位逐一映射回其 MDL 本地 attribute
    /// 名，全部落在启用集合内才可见。角色拼装专用——attribute 位是各 MDL 本地
    /// attribute 表序，跨 MDL 数值不可比（如 c0101 脸 bit0=atr_mim、c1401 脸
    /// bit0=atr_kao），合并装配后只能按名判定。`Some` 时优先于
    /// `enabled_attribute_mask`。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_attribute_names: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_shape_mask: Option<u32>,
    /// 隔离预览：为 true 且模型含 attribute submesh 时，无 attribute 的 submesh
    /// （本体）一律隐藏，只渲染带 attribute 的部件（部件仍按
    /// `enabled_attribute_mask` 判定显隐）；模型无 attribute submesh 或为
    /// false 时行为完全不变。
    #[serde(default)]
    pub attribute_parts_only: bool,
    /// 多 component 模型的预览布局：true（默认）把各 component 沿 X 轴平铺拆开
    /// （武器主/副模型、家具多 MDL）；false 返回全零偏移，部件原位重叠
    /// （角色拼装的全部件即按游戏原位叠加）。
    #[serde(default = "default_component_preview_layout")]
    pub component_preview_layout: bool,
    /// 整网格隐藏标签（模型 mesh 下标）：着装遮蔽等场景下标记"该网格本轮
    /// 不渲染"，数据本体不动（件级缓存可复用，遮蔽组合变化只改标签）。
    /// `None`/空 = 全部可见；隐藏网格连同其透明/加色批次一并跳过。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden_mesh_indices: Option<Vec<usize>>,
}

fn default_component_preview_layout() -> bool {
    true
}

impl Default for PreparedModelOptions {
    fn default() -> Self {
        Self {
            enabled_attribute_mask: None,
            enabled_attribute_names: None,
            enabled_shape_mask: None,
            attribute_parts_only: false,
            component_preview_layout: true,
            hidden_mesh_indices: None,
        }
    }
}

impl PreparedModelOptions {
    pub fn with_enabled_attribute_mask(mut self, enabled_attribute_mask: u32) -> Self {
        self.enabled_attribute_mask = Some(enabled_attribute_mask);
        self
    }

    pub fn with_enabled_attribute_names(mut self, enabled_attribute_names: Vec<String>) -> Self {
        self.enabled_attribute_names = Some(enabled_attribute_names);
        self
    }

    pub fn with_enabled_shape_mask(mut self, enabled_shape_mask: u32) -> Self {
        self.enabled_shape_mask = Some(enabled_shape_mask);
        self
    }

    pub fn with_attribute_parts_only(mut self, attribute_parts_only: bool) -> Self {
        self.attribute_parts_only = attribute_parts_only;
        self
    }

    pub fn with_component_preview_layout(mut self, component_preview_layout: bool) -> Self {
        self.component_preview_layout = component_preview_layout;
        self
    }

    pub fn with_hidden_mesh_indices(mut self, hidden_mesh_indices: Vec<usize>) -> Self {
        self.hidden_mesh_indices = Some(hidden_mesh_indices);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMesh {
    pub mesh_index: usize,
    pub material_slot: usize,
    pub draw_role: ModelMeshDrawRole,
    pub renders_in_main_pass: bool,
    /// 整网格隐藏标签（来自 `PreparedModelOptions::hidden_mesh_indices`）：
    /// true 时渲染层连网格带全部透明/加色批次一并跳过（遮蔽组合变化不
    /// 动模型数据本体）。
    #[serde(default)]
    pub mesh_hidden: bool,
    #[serde(default)]
    pub visibility: PreparedMeshVisibility,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submesh: Option<ModelSubmeshInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shape_influences: Vec<ModelShapeInfo>,
    #[serde(default)]
    pub shape_influence_state: PreparedMeshShapeInfluences,
    pub prepared_material: PreparedMaterial,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMeshVisibility {
    pub submesh_attributes_visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_attribute_mask: Option<u32>,
    pub missing_attribute_mask: u32,
}

impl Default for PreparedMeshVisibility {
    fn default() -> Self {
        Self {
            submesh_attributes_visible: true,
            enabled_attribute_mask: None,
            missing_attribute_mask: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMeshShapeInfluences {
    pub available_shape_mask: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled_shape_mask: Option<u32>,
    pub active_shape_mask: u32,
    pub inactive_shape_mask: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMaterial {
    pub render_pass: PreparedRenderPass,
    pub shader_family: MaterialShaderFamily,
    #[serde(default)]
    pub flow_mode: MaterialFlowMode,
    #[serde(default)]
    pub value_mode: MaterialValueMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value_mode_raw: Option<u32>,
    #[serde(default)]
    pub sub_color_mode: MaterialSubColorMode,
    #[serde(default)]
    pub decal_color_mode: MaterialDecalColorMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decal_color_mode_raw: Option<u32>,
    #[serde(default)]
    pub skin_value_mode: MaterialSkinValueMode,
    #[serde(default)]
    pub lightshaft_type: MaterialLightShaftType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lightshaft_type_raw: Option<u32>,
    #[serde(default)]
    pub alpha_policy: PreparedMaterialAlphaPolicy,
    pub texture_bindings: PreparedTextureBindings,
    pub texture_sampling: PreparedTextureSamplingSet,
    #[serde(default)]
    pub uv_sources: PreparedMaterialUvSources,
    #[serde(default)]
    pub feature_flags: PreparedMaterialFeatureFlags,
    #[serde(default)]
    pub unsupported_inputs: PreparedMaterialUnsupportedInputs,
    #[serde(default)]
    pub resource_availability: PreparedMaterialResourceAvailability,
    #[serde(default)]
    pub runtime_fallbacks: PreparedMaterialRuntimeFallbacks,
    #[serde(default)]
    pub runtime_input_requirements: PreparedMaterialRuntimeInputRequirements,
    pub render_backfaces: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMaterialAlphaPolicy {
    pub source: PreparedAlphaSource,
    pub draw_depth_mode: MaterialDrawDepthMode,
    pub lighting_enabled: bool,
}

impl Default for PreparedMaterialAlphaPolicy {
    fn default() -> Self {
        Self {
            source: PreparedAlphaSource::Opaque,
            draw_depth_mode: MaterialDrawDepthMode::None,
            lighting_enabled: true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreparedAlphaSource {
    #[default]
    Opaque,
    BaseColorAlpha,
    NormalBlue,
    MaterialTransparency,
    NormalAlpha,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMaterialUvSources {
    pub textures: PreparedTextureUvSources,
    #[serde(default)]
    pub scroll: PreparedTextureScrollSet,
    pub uv0_scroll: PreparedUvSource,
    pub uv1_scroll: PreparedUvSource,
}

impl Default for PreparedMaterialUvSources {
    fn default() -> Self {
        Self {
            textures: PreparedTextureUvSources::default(),
            scroll: PreparedTextureScrollSet::default(),
            uv0_scroll: PreparedUvSource::Uv0,
            uv1_scroll: PreparedUvSource::Uv1,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PreparedTextureScrollSet {
    pub base_color: bool,
    pub secondary_base_color: bool,
    pub normal: bool,
    pub secondary_normal: bool,
    pub mask: bool,
    pub material_map: bool,
    pub multi_map: bool,
    pub specular: bool,
    pub secondary_specular: bool,
    pub emissive: bool,
    pub environment: bool,
    pub material_properties: bool,
    pub tile_properties: bool,
    pub sheen_properties: bool,
    pub sphere_properties: bool,
    pub tile_matrix: bool,
    pub index: bool,
    pub other: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedTextureUvSources {
    pub base_color: PreparedUvSource,
    pub secondary_base_color: PreparedUvSource,
    pub normal: PreparedUvSource,
    pub secondary_normal: PreparedUvSource,
    pub mask: PreparedUvSource,
    #[serde(default = "default_skin_texture_uv_source")]
    pub skin_diffuse: PreparedUvSource,
    #[serde(default = "default_skin_texture_uv_source")]
    pub skin_normal: PreparedUvSource,
    #[serde(default = "default_skin_texture_uv_source")]
    pub skin_mask: PreparedUvSource,
    pub material_map: PreparedUvSource,
    pub multi_map: PreparedUvSource,
    pub specular: PreparedUvSource,
    pub secondary_specular: PreparedUvSource,
    pub emissive: PreparedUvSource,
    #[serde(default)]
    pub environment: PreparedUvSource,
    pub material_properties: PreparedUvSource,
    pub tile_properties: PreparedUvSource,
    pub sheen_properties: PreparedUvSource,
    pub sphere_properties: PreparedUvSource,
    pub tile_matrix: PreparedUvSource,
    pub index: PreparedUvSource,
    pub other: PreparedUvSource,
}

impl Default for PreparedTextureUvSources {
    fn default() -> Self {
        Self {
            base_color: PreparedUvSource::Uv0,
            secondary_base_color: PreparedUvSource::Uv0,
            normal: PreparedUvSource::Uv0,
            secondary_normal: PreparedUvSource::Uv0,
            mask: PreparedUvSource::Uv0,
            skin_diffuse: PreparedUvSource::Uv2,
            skin_normal: PreparedUvSource::Uv2,
            skin_mask: PreparedUvSource::Uv2,
            material_map: PreparedUvSource::Uv0,
            multi_map: PreparedUvSource::Uv0,
            specular: PreparedUvSource::Uv0,
            secondary_specular: PreparedUvSource::Uv0,
            emissive: PreparedUvSource::Uv0,
            environment: PreparedUvSource::Uv0,
            material_properties: PreparedUvSource::Uv0,
            tile_properties: PreparedUvSource::Uv0,
            sheen_properties: PreparedUvSource::Uv0,
            sphere_properties: PreparedUvSource::Uv0,
            tile_matrix: PreparedUvSource::Uv0,
            index: PreparedUvSource::Uv0,
            other: PreparedUvSource::Uv0,
        }
    }
}

fn default_skin_texture_uv_source() -> PreparedUvSource {
    PreparedUvSource::Uv2
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreparedUvSource {
    #[default]
    Uv0,
    Uv1,
    Uv2,
    Uv3,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMaterialFeatureFlags {
    pub uses_vertex_color: bool,
    pub uses_color_table: bool,
    pub uses_tile: bool,
    pub uses_detail: bool,
    pub uses_scroll: bool,
    pub uses_flow: bool,
    pub uses_dye: bool,
    pub uses_outline: bool,
    pub uses_toon: bool,
    pub uses_secondary_maps: bool,
    pub uses_environment_map: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMaterialUnsupportedInputs {
    pub dye_application: bool,
    pub runtime_color_table: bool,
    pub decal_or_crest: bool,
    pub runtime_material_change: bool,
    pub runtime_option_color: bool,
    pub runtime_decal_color: bool,
    #[serde(default)]
    pub runtime_decal_texture: bool,
    #[serde(default)]
    pub runtime_skin_color: bool,
    pub runtime_skin_material: bool,
    #[serde(default)]
    pub skin_sampler_composition: bool,
    pub runtime_sub_color: bool,
    pub tile_array: bool,
    pub detail_array: bool,
    /// BG detail layers can be selected and sampled, but MeddleTools marks
    /// their final terrain influence as broken and does not establish a
    /// trustworthy base-color or normal composition formula.
    #[serde(default)]
    pub detail_composition: bool,
    pub incomplete_shader_family_logic: bool,
    pub secondary_map_blend: bool,
    pub environment_mapping: bool,
    pub multi_map_interpretation: bool,
    /// Non-default multi diffuse/emissive constants without a verified
    /// primary/secondary color composition path.
    #[serde(default)]
    pub multi_color_composition: bool,
    pub character_reflection: bool,
    #[serde(default)]
    pub character_scroll_variant: bool,
    #[serde(default)]
    pub glass_shader_parameters: bool,
    #[serde(default)]
    pub ambient_occlusion_mask: bool,
    #[serde(default)]
    pub ssao_mask: bool,
    /// Active sheen inputs on a family without the character cloth lighting path.
    #[serde(default)]
    pub sheen_lighting: bool,
    /// Active sphere inputs without a supported family or shared array.
    #[serde(default)]
    pub sphere_lighting: bool,
    /// Non-default toon constants without a ramp or a host-selected style.
    #[serde(default)]
    pub toon_lighting: bool,
    #[serde(default)]
    pub lightshaft_clip: bool,
    #[serde(default)]
    pub decal_color_mode: bool,
    #[serde(default)]
    pub alpha_multi_values: bool,
    /// Alpha aperture/offset constants are preserved, but neither Meddle nor
    /// MeddleTools establishes their final alpha shaping equation.
    #[serde(default)]
    pub alpha_shaping: bool,
    /// `ApplyVertexColorOn` is retained as a feature/key, but its RGB
    /// composition is not established by the checked MeddleTools graphs.
    #[serde(default)]
    pub vertex_color_composition: bool,
    /// `g_SpecularColorMask` is preserved, but the checked references do not
    /// establish either RGB multiplication or a fourth scalar channel.
    #[serde(default)]
    pub specular_color_mask_composition: bool,
    /// Authored outline inputs with neither a retail toon ramp nor a host-selected style.
    #[serde(default)]
    pub outline_composition: bool,
    #[serde(default)]
    pub legacy_specular_type: bool,
    /// Legacy ColorTable GlossStrength is consumed by installed
    /// `characterlegacy.shpk` through pass-specific exponent/specular paths.
    /// The preview uses the proven MRT exponent as its environment roughness,
    /// reproduces the installed camera-reflection direct lobe, and retains the
    /// raw channel, but does not reproduce the remaining environment/color
    /// composition around those consumers.
    #[serde(default)]
    pub legacy_gloss_composition: bool,
    #[serde(default)]
    pub tile_mip_bias_offset: bool,
    #[serde(default)]
    pub vertex_movement_parameters: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMaterialResourceAvailability {
    pub tile_array_complete: bool,
    pub detail_array_complete: bool,
    #[serde(default)]
    pub tile_array: PreparedTextureArrayResource,
    #[serde(default)]
    pub detail_array: PreparedTextureArrayResource,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedTextureArrayResource {
    pub status: PreparedTextureArrayStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer_count: Option<u16>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreparedTextureArrayStatus {
    #[default]
    MissingBindings,
    Unvalidated,
    MissingTexture,
    WrongTextureKind,
    NonCanonicalBinding,
    InvalidLayout,
    IncompatiblePair,
    Ready,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMaterialRuntimeFallbacks {
    pub decal_or_crest: PreparedRuntimeFallback,
    pub material_change: PreparedRuntimeFallback,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedMaterialRuntimeInputRequirements {
    pub character_instance_state: bool,
    pub on_render_material_output: bool,
    /// Runtime `g_MaterialParameterDynamic.m_EmissiveColor`. Installed
    /// Character and Legacy ColorTable Final shaders consume this distinct
    /// 16-byte cbuffer; it is not the static MTRL `g_EmissiveColor`.
    #[serde(default)]
    pub material_dynamic_emissive_color: bool,
    /// Runtime `g_InstanceParameter.m_MulColor`, which scales installed Legacy
    /// Final RGB after the material/environment accumulation.
    #[serde(default)]
    pub instance_mul_color: bool,
    /// Runtime `g_InstanceParameter.m_CameraLight.m_DiffuseSpecular/m_Rim`.
    /// These per-instance camera-light controls are not static MTRL fields.
    #[serde(default)]
    pub instance_camera_light_parameters: bool,
    pub gpu_color_table_texture: bool,
    pub resolved_resource_handles: bool,
    /// Runtime `g_InstanceParameter.m_Wetness` and
    /// `g_ModelParameter.m_Params.x` values. These are render-object state and
    /// are not stored in static MDL or MTRL data.
    #[serde(default)]
    pub model_wetness_parameters: bool,
    /// Scene-owned `g_AmbientParam`, including sphere harmonics, environment
    /// location interpolation and reflection/baked-light controls.
    #[serde(default)]
    pub scene_ambient_parameters: bool,
    /// The scene ReflectionArray cube-array resource selected by
    /// `g_AmbientParam` environment location indices.
    #[serde(default)]
    pub reflection_array_texture: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreparedRuntimeFallback {
    #[default]
    NotRequired,
    TransparentTexture,
    BaseMaterial,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedTextureBindings {
    pub base_color: Option<usize>,
    #[serde(default)]
    pub colorset_diffuse: Option<usize>,
    pub secondary_base_color: Option<usize>,
    pub normal: Option<usize>,
    pub secondary_normal: Option<usize>,
    pub mask: Option<usize>,
    #[serde(default)]
    pub skin_diffuse: Option<usize>,
    #[serde(default)]
    pub skin_normal: Option<usize>,
    #[serde(default)]
    pub skin_mask: Option<usize>,
    pub material_map: Option<usize>,
    pub multi_map: Option<usize>,
    pub specular: Option<usize>,
    pub secondary_specular: Option<usize>,
    pub emissive: Option<usize>,
    #[serde(default)]
    pub environment: Option<usize>,
    pub material_properties: Option<usize>,
    pub tile_properties: Option<usize>,
    pub sheen_properties: Option<usize>,
    pub sphere_properties: Option<usize>,
    pub tile_matrix: Option<usize>,
    pub index: Option<usize>,
    #[serde(default)]
    pub water_wave: Option<usize>,
    #[serde(default)]
    pub water_wave1: Option<usize>,
    #[serde(default)]
    pub water_whitecap: Option<usize>,
    pub tile_normal_array: Option<usize>,
    pub tile_orb_array: Option<usize>,
    pub detail_diffuse_array: Option<usize>,
    pub detail_normal_array: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedTextureSamplingSet {
    pub base_color: PreparedTextureSampling,
    pub secondary_base_color: PreparedTextureSampling,
    pub normal: PreparedTextureSampling,
    pub secondary_normal: PreparedTextureSampling,
    pub mask: PreparedTextureSampling,
    #[serde(default = "default_skin_diffuse_texture_sampling")]
    pub skin_diffuse: PreparedTextureSampling,
    #[serde(default = "default_skin_normal_texture_sampling")]
    pub skin_normal: PreparedTextureSampling,
    #[serde(default = "default_skin_mask_texture_sampling")]
    pub skin_mask: PreparedTextureSampling,
    pub material_map: PreparedTextureSampling,
    pub multi_map: PreparedTextureSampling,
    pub specular: PreparedTextureSampling,
    pub secondary_specular: PreparedTextureSampling,
    pub emissive: PreparedTextureSampling,
    #[serde(default = "default_environment_texture_sampling")]
    pub environment: PreparedTextureSampling,
    pub material_properties: PreparedTextureSampling,
    pub tile_properties: PreparedTextureSampling,
    pub sheen_properties: PreparedTextureSampling,
    pub sphere_properties: PreparedTextureSampling,
    pub tile_matrix: PreparedTextureSampling,
    pub index: PreparedTextureSampling,
    #[serde(default = "default_water_texture_sampling")]
    pub water_wave: PreparedTextureSampling,
    #[serde(default = "default_water_texture_sampling")]
    pub water_wave1: PreparedTextureSampling,
    #[serde(default = "default_water_texture_sampling")]
    pub water_whitecap: PreparedTextureSampling,
    #[serde(default = "default_texture_array_sampling")]
    pub tile_normal_array: PreparedTextureSampling,
    #[serde(default = "default_texture_array_sampling")]
    pub tile_orb_array: PreparedTextureSampling,
    #[serde(default = "default_texture_array_sampling")]
    pub detail_diffuse_array: PreparedTextureSampling,
    #[serde(default = "default_texture_array_sampling")]
    pub detail_normal_array: PreparedTextureSampling,
    pub other: PreparedTextureSampling,
}

impl Default for PreparedTextureSamplingSet {
    fn default() -> Self {
        Self {
            base_color: prepared_texture_sampling_for_kind(ModelTextureKind::BaseColor),
            secondary_base_color: prepared_texture_sampling_for_kind(
                ModelTextureKind::SecondaryBaseColor,
            ),
            normal: prepared_texture_sampling_for_kind(ModelTextureKind::Normal),
            secondary_normal: prepared_texture_sampling_for_kind(ModelTextureKind::SecondaryNormal),
            mask: prepared_texture_sampling_for_kind(ModelTextureKind::Mask),
            skin_diffuse: default_skin_diffuse_texture_sampling(),
            skin_normal: default_skin_normal_texture_sampling(),
            skin_mask: default_skin_mask_texture_sampling(),
            material_map: prepared_texture_sampling_for_kind(ModelTextureKind::MaterialMap),
            multi_map: prepared_texture_sampling_for_kind(ModelTextureKind::MultiMap),
            specular: prepared_texture_sampling_for_kind(ModelTextureKind::Specular),
            secondary_specular: prepared_texture_sampling_for_kind(
                ModelTextureKind::SecondarySpecular,
            ),
            emissive: prepared_texture_sampling_for_kind(ModelTextureKind::Emissive),
            environment: prepared_texture_sampling_for_kind(ModelTextureKind::Environment),
            material_properties: prepared_texture_sampling_for_kind(
                ModelTextureKind::MaterialProperties,
            ),
            tile_properties: prepared_texture_sampling_for_kind(ModelTextureKind::TileProperties),
            sheen_properties: prepared_texture_sampling_for_kind(ModelTextureKind::SheenProperties),
            sphere_properties: prepared_texture_sampling_for_kind(
                ModelTextureKind::SphereProperties,
            ),
            tile_matrix: prepared_texture_sampling_for_kind(ModelTextureKind::TileMatrixProperties),
            index: prepared_texture_sampling_for_kind(ModelTextureKind::Index),
            water_wave: prepared_texture_sampling_for_kind(ModelTextureKind::WaterWave),
            water_wave1: prepared_texture_sampling_for_kind(ModelTextureKind::WaterWaveSecondary),
            water_whitecap: prepared_texture_sampling_for_kind(ModelTextureKind::WaterWhitecap),
            tile_normal_array: prepared_texture_sampling_for_kind(
                ModelTextureKind::TileNormalArray,
            ),
            tile_orb_array: prepared_texture_sampling_for_kind(ModelTextureKind::TileOrbArray),
            detail_diffuse_array: prepared_texture_sampling_for_kind(
                ModelTextureKind::DetailDiffuseArray,
            ),
            detail_normal_array: prepared_texture_sampling_for_kind(
                ModelTextureKind::DetailNormalArray,
            ),
            other: prepared_texture_sampling_for_kind(ModelTextureKind::Other),
        }
    }
}

fn default_skin_diffuse_texture_sampling() -> PreparedTextureSampling {
    prepared_texture_sampling_for_kind(ModelTextureKind::BaseColor)
}

fn default_skin_normal_texture_sampling() -> PreparedTextureSampling {
    prepared_texture_sampling_for_kind(ModelTextureKind::Normal)
}

fn default_skin_mask_texture_sampling() -> PreparedTextureSampling {
    prepared_texture_sampling_for_kind(ModelTextureKind::Mask)
}

fn default_texture_array_sampling() -> PreparedTextureSampling {
    prepared_texture_sampling_for_kind(ModelTextureKind::TileNormalArray)
}

fn default_water_texture_sampling() -> PreparedTextureSampling {
    prepared_texture_sampling_for_kind(ModelTextureKind::WaterWave)
}

fn default_environment_texture_sampling() -> PreparedTextureSampling {
    prepared_texture_sampling_for_kind(ModelTextureKind::Environment)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedTextureSampling {
    pub color_space: PreparedTextureColorSpace,
    pub filter: PreparedTextureFilter,
    pub address_mode: PreparedTextureAddressMode,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreparedTextureColorSpace {
    #[default]
    Srgb,
    NonColor,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreparedTextureFilter {
    #[default]
    Linear,
    Nearest,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreparedTextureAddressMode {
    #[default]
    Repeat,
    ClampToEdge,
    Clip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PreparedRenderPass {
    #[default]
    Opaque,
    Cutout,
    Transparent,
    Glass,
    AdditiveLightShaft,
    VerticalFog,
}

impl PreparedRenderPass {
    pub fn uses_opaque_pipeline(self) -> bool {
        matches!(self, PreparedRenderPass::Opaque)
    }

    pub fn uses_cutout_pipeline(self) -> bool {
        matches!(self, PreparedRenderPass::Cutout)
    }

    pub fn uses_transparent_pipeline(self) -> bool {
        matches!(self, PreparedRenderPass::Transparent)
    }

    pub fn uses_glass_pipeline(self) -> bool {
        matches!(self, PreparedRenderPass::Glass)
    }

    pub fn uses_additive_pipeline(self) -> bool {
        matches!(self, PreparedRenderPass::AdditiveLightShaft)
    }

    pub fn sorts_back_to_front(self) -> bool {
        self.uses_transparent_pipeline() || self.uses_glass_pipeline()
    }
}

pub fn prepare_model_for_render<M: ModelRenderData + ?Sized>(model: &M) -> PreparedModel {
    prepare_model_for_render_with_options(model, PreparedModelOptions::default())
}

pub fn model_mesh_vertices_with_shape_mask(
    mesh: &ModelMesh,
    enabled_shape_mask: Option<u32>,
) -> Vec<ModelVertex> {
    let Some(enabled_shape_mask) = enabled_shape_mask else {
        return mesh.vertices.clone();
    };
    let mut vertices = mesh.vertices.clone();
    for target in &mesh.shape_targets {
        if target.shape.shape_index_mask & enabled_shape_mask == 0 {
            continue;
        }
        for delta in &target.vertex_deltas {
            let Some(vertex) = vertices.get_mut(delta.vertex_index as usize) else {
                continue;
            };
            for axis in 0..3 {
                vertex.position[axis] += delta.position[axis];
                vertex.normal[axis] += delta.normal[axis];
            }
        }
    }
    vertices
}

/// 模型的 attribute 部件变体选项：`bit` 是单 bit 掩码值（`1 << attribute index`），
/// `names` 是该 bit 涉及的属性名（通常 1 个；多个 submesh 以不同名字引用同一
/// bit 时全部列出）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAttributeOption {
    pub bit: u32,
    pub names: Vec<String>,
}

/// 枚举模型全部 mesh 的 submesh attribute 选项：按 bit 聚合所有
/// [`ModelSubmeshInfo::attribute_index_mask`] 非 0 的 submesh，名字去重，按
/// bit 升序返回；无 attribute submesh 时返回空。submesh 的 `attribute_names`
/// 按 mask 置位升序与 bit 一一对应（第 k 个置位 ↔ names\[k\]，见
/// `mdl_metadata::attribute_names`）。
pub fn model_attribute_options<M: ModelRenderData + ?Sized>(
    model: &M,
) -> Vec<ModelAttributeOption> {
    let mut options: Vec<ModelAttributeOption> = Vec::new();
    for mesh in model.meshes() {
        let Some(submesh) = &mesh.submesh else {
            continue;
        };
        let mask = submesh.attribute_index_mask;
        if mask == 0 {
            continue;
        }
        let mut names = submesh.attribute_names.iter();
        for bit_index in 0..u32::BITS {
            let bit = 1_u32 << bit_index;
            if mask & bit == 0 {
                continue;
            }
            let position = options
                .iter()
                .position(|option| option.bit == bit)
                .unwrap_or(options.len());
            if position == options.len() {
                options.push(ModelAttributeOption {
                    bit,
                    names: Vec::new(),
                });
            }
            let Some(name) = names.next() else {
                continue;
            };
            if !options[position]
                .names
                .iter()
                .any(|existing| existing == name)
            {
                options[position].names.push(name.clone());
            }
        }
    }
    options.sort_by_key(|option| option.bit);
    options
}

pub fn prepare_model_for_render_with_options<M: ModelRenderData + ?Sized>(
    model: &M,
    options: PreparedModelOptions,
) -> PreparedModel {
    let runtime_geometry_requirements =
        prepared_model_runtime_geometry_requirements(model, &options);
    let has_attribute_submeshes = model.meshes().iter().any(|mesh| {
        mesh.submesh
            .as_ref()
            .is_some_and(|submesh| submesh.attribute_index_mask != 0)
    });
    PreparedModel {
        meshes: model
            .meshes()
            .iter()
            .enumerate()
            .map(|(mesh_index, mesh)| {
                let draw_role = mesh_draw_role_for_category(mesh.mesh_category.as_deref());
                let visibility = if has_attribute_submeshes {
                    let enabled = options
                        .enabled_attribute_mask
                        .or_else(|| {
                            mesh.submesh.as_ref().and_then(|submesh| {
                                submesh
                                    .imc_attribute_mask
                                    .map(|mask| submesh.imc_enabled_attribute_mask(mask))
                            })
                        })
                        .unwrap_or(0);
                    let mut visibility = prepared_mesh_visibility(
                        mesh.submesh.as_ref(),
                        options.enabled_attribute_names.as_deref(),
                        Some(enabled),
                    );
                    // 隔离预览：只渲染带 attribute 的部件，无属性本体隐藏。
                    if options.attribute_parts_only
                        && mesh
                            .submesh
                            .as_ref()
                            .map(|submesh| submesh.attribute_index_mask)
                            .unwrap_or(0)
                            == 0
                    {
                        visibility.submesh_attributes_visible = false;
                    }
                    visibility
                } else {
                    PreparedMeshVisibility::default()
                };
                let shape_influence_state = prepared_mesh_shape_influences(
                    &mesh.shape_influences,
                    options.enabled_shape_mask,
                );
                let mut prepared_material = prepare_material_for_draw_role(
                    model.materials().get(mesh.material_slot),
                    draw_role,
                );
                prepared_material.feature_flags.uses_flow =
                    matches!(prepared_material.flow_mode, MaterialFlowMode::Flow)
                        && mesh_has_primary_flow_attribute(mesh);
                prepared_material.resource_availability =
                    prepared_material_resource_availability_for_model(
                        model.materials().get(mesh.material_slot),
                        model.textures(),
                    );
                prepared_material.texture_sampling.specular.color_space =
                    prepared_specular_texture_color_space(
                        model.materials().get(mesh.material_slot),
                        model.textures(),
                    );
                let (sheen_lighting, sphere_lighting) = material_extra_lighting_inputs(
                    model.materials().get(mesh.material_slot),
                    model.textures(),
                );
                if prepared_material.shader_family == MaterialShaderFamily::Crystal
                    && prepared_material.texture_bindings.environment
                        .and_then(|i| model.textures().get(i)).is_some_and(ModelTexture::has_valid_cube)
                {
                    prepared_material.unsupported_inputs.environment_mapping = false;
                }
                let supported_family = prepared_material.shader_family.has_cloth_lighting();
                prepared_material.unsupported_inputs.sheen_lighting =
                    sheen_lighting && !supported_family;
                let sphere_ready = model
                    .materials()
                    .get(mesh.material_slot)
                    .and_then(|m| m.texture_arrays.sphere_map)
                    .and_then(|i| model.textures().get(i))
                    .is_some_and(|texture| {
                        texture.kind == ModelTextureKind::SphereMapArray
                            && texture_array_layout_is_valid(texture)
                    });
                prepared_material.unsupported_inputs.sphere_lighting = sphere_lighting
                    && !(prepared_material.shader_family.uses_sphere_map() && sphere_ready);
                prepared_material.unsupported_inputs.tile_array =
                    prepared_material.feature_flags.uses_tile
                        && !matches!(
                            prepared_material.resource_availability.tile_array.status,
                            PreparedTextureArrayStatus::Ready
                        );
                prepared_material.unsupported_inputs.detail_array =
                    prepared_material.feature_flags.uses_detail
                        && !matches!(
                            prepared_material.resource_availability.detail_array.status,
                            PreparedTextureArrayStatus::Ready
                        );
                PreparedMesh {
                    mesh_index,
                    material_slot: mesh.material_slot,
                    draw_role,
                    renders_in_main_pass: draw_role.renders_in_main_pass()
                        && (draw_role != ModelMeshDrawRole::VerticalFog
                            || prepared_material.render_pass == PreparedRenderPass::VerticalFog)
                        && visibility.submesh_attributes_visible,
                    mesh_hidden: options
                        .hidden_mesh_indices
                        .as_ref()
                        .is_some_and(|hidden| hidden.contains(&mesh_index)),
                    visibility,
                    submesh: mesh.submesh.clone(),
                    shape_influences: mesh.shape_influences.clone(),
                    shape_influence_state,
                    prepared_material,
                }
            })
            .collect(),
        runtime_geometry_requirements,
    }
}

/// 运行时几何需求位：纯数据判定（模型是否携带对应负载/选项是否缺省）。
/// `skeleton_pose`/`skinning_matrices` 为“模型含蒙皮负载”标记——调用方把
/// 骨架传入渲染 API 开启蒙皮后即视为满足（见
/// [`PreparedModelRuntimeGeometryRequirements`]）。
pub fn prepared_model_runtime_geometry_requirements<M: ModelRenderData + ?Sized>(
    model: &M,
    options: &PreparedModelOptions,
) -> PreparedModelRuntimeGeometryRequirements {
    let has_shapes = model
        .meshes()
        .iter()
        .any(|mesh| !mesh.shape_influences.is_empty() || !mesh.shape_targets.is_empty());
    let needs_attribute_mask = model.meshes().iter().any(|mesh| {
        mesh.submesh
            .as_ref()
            .is_some_and(|submesh| submesh.attribute_index_mask != 0 && submesh.imc_attribute_mask.is_none())
    });
    let has_skinning = model.meshes().iter().any(model_mesh_has_skinning_payload);
    let has_equipment_skinning = model.meshes().iter().any(|mesh| {
        mesh.path.starts_with("chara/equipment/") && model_mesh_has_skinning_payload(mesh)
    });

    PreparedModelRuntimeGeometryRequirements {
        shape_name_id_mapping: has_shapes,
        enabled_shape_mask: has_shapes && options.enabled_shape_mask.is_none(),
        enabled_attribute_mask: needs_attribute_mask
            && options.enabled_attribute_mask.is_none()
            && options.enabled_attribute_names.is_none(),
        skeleton_pose: has_skinning,
        skinning_matrices: has_skinning,
        race_deformer: has_equipment_skinning,
    }
}

fn model_mesh_has_skinning_payload(mesh: &ModelMesh) -> bool {
    mesh.bone_table.is_some()
        && mesh
            .vertices
            .iter()
            .any(|vertex| vertex.blend_weights.is_some() && vertex.blend_indices.is_some())
}

fn prepared_mesh_shape_influences(
    shape_influences: &[ModelShapeInfo],
    enabled_shape_mask: Option<u32>,
) -> PreparedMeshShapeInfluences {
    let available_shape_mask = shape_influences
        .iter()
        .fold(0_u32, |mask, shape| mask | shape.shape_index_mask);
    let Some(enabled_shape_mask) = enabled_shape_mask else {
        return PreparedMeshShapeInfluences {
            available_shape_mask,
            ..PreparedMeshShapeInfluences::default()
        };
    };

    PreparedMeshShapeInfluences {
        available_shape_mask,
        enabled_shape_mask: Some(enabled_shape_mask),
        active_shape_mask: available_shape_mask & enabled_shape_mask,
        inactive_shape_mask: available_shape_mask & !enabled_shape_mask,
    }
}

fn prepared_mesh_visibility(
    submesh: Option<&ModelSubmeshInfo>,
    enabled_attribute_names: Option<&[String]>,
    enabled_attribute_mask: Option<u32>,
) -> PreparedMeshVisibility {
    // 按名启用（角色拼装）：必需位映射回 attribute 名逐名核对。`attribute_names`
    // 与掩码置位按位升序 zip 对应（见 `model_attribute_options`）；置位多于
    // 名表（数据不完整）按未启用处理。
    if let Some(enabled_attribute_names) = enabled_attribute_names {
        let missing_attribute_mask = submesh
            .map(|submesh| {
                let mut names = submesh.attribute_names.iter();
                let mut missing = 0_u32;
                for bit in 0..u32::BITS {
                    if submesh.attribute_index_mask & (1 << bit) == 0 {
                        continue;
                    }
                    let enabled = names.next().is_some_and(|name| {
                        enabled_attribute_names
                            .iter()
                            .any(|enabled_name| enabled_name == name)
                    });
                    if !enabled {
                        missing |= 1 << bit;
                    }
                }
                missing
            })
            .unwrap_or(0);
        return PreparedMeshVisibility {
            submesh_attributes_visible: missing_attribute_mask == 0,
            enabled_attribute_mask: None,
            missing_attribute_mask,
        };
    }
    let Some(enabled_attribute_mask) = enabled_attribute_mask else {
        return PreparedMeshVisibility::default();
    };
    let required_attribute_mask = submesh
        .map(|submesh| submesh.attribute_index_mask)
        .unwrap_or(0);
    let missing_attribute_mask = required_attribute_mask & !enabled_attribute_mask;

    PreparedMeshVisibility {
        submesh_attributes_visible: missing_attribute_mask == 0,
        enabled_attribute_mask: Some(enabled_attribute_mask),
        missing_attribute_mask,
    }
}

fn mesh_has_primary_flow_attribute(mesh: &ModelMesh) -> bool {
    mesh.vertices.iter().any(|vertex| vertex.flow0.is_some())
}

pub fn prepare_material_for_draw_role(
    material: Option<&ModelMaterial>,
    draw_role: ModelMeshDrawRole,
) -> PreparedMaterial {
    let shader_family = material_shader_family(
        material.and_then(|material| material.shader_package_name.as_deref()),
    );
    let texture_bindings = prepared_texture_bindings(material);
    let uv_sources = prepared_material_uv_sources(material, shader_family, texture_bindings);
    let texture_sampling = prepared_material_texture_sampling(material, shader_family);
    let unsupported_inputs =
        prepared_material_unsupported_inputs(material, draw_role, shader_family, texture_bindings);

    PreparedMaterial {
        render_pass: prepared_render_pass(material, draw_role, shader_family),
        shader_family,
        flow_mode: material
            .map(|material| material.flow_mode)
            .unwrap_or_default(),
        value_mode: material
            .map(|material| material.value_mode)
            .unwrap_or_default(),
        value_mode_raw: material.and_then(|material| material.value_mode_raw),
        sub_color_mode: material
            .map(|material| material.sub_color_mode)
            .unwrap_or_default(),
        decal_color_mode: material
            .map(|material| material.decal_color_mode)
            .unwrap_or_default(),
        decal_color_mode_raw: material.and_then(|material| material.decal_color_mode_raw),
        skin_value_mode: material
            .map(|material| material.skin_value_mode)
            .unwrap_or_default(),
        lightshaft_type: material
            .map(|material| material.lightshaft_type)
            .unwrap_or_default(),
        lightshaft_type_raw: material.and_then(|material| material.lightshaft_type_raw),
        alpha_policy: prepared_material_alpha_policy(material, shader_family),
        texture_bindings,
        texture_sampling,
        uv_sources,
        feature_flags: prepared_material_feature_flags(material, shader_family, texture_bindings),
        unsupported_inputs,
        resource_availability: prepared_material_resource_availability(material),
        runtime_fallbacks: prepared_material_runtime_fallbacks(draw_role, material),
        runtime_input_requirements: prepared_material_runtime_input_requirements(
            shader_family,
            unsupported_inputs,
            material.is_some_and(|material| material.color_table_rows.is_some()),
        ),
        render_backfaces: material
            .map(|material| material.render_backfaces)
            .unwrap_or(true),
    }
}

fn prepared_material_texture_sampling(
    material: Option<&ModelMaterial>,
    shader_family: MaterialShaderFamily,
) -> PreparedTextureSamplingSet {
    let mut sampling = PreparedTextureSamplingSet::default();
    if shader_family == MaterialShaderFamily::Skin
        && material.is_some_and(|material| material.skin_value_mode == MaterialSkinValueMode::Face)
    {
        sampling.base_color.address_mode = PreparedTextureAddressMode::ClampToEdge;
    }
    sampling
}

/// Baked ColorTable specular ramps are identified separately from the original
/// packed `g_SamplerSpecularMap0`. Their compatibility bytes are sRGB-encoded,
/// while canonical loader output also carries linear float RGB plus unclamped
/// anisotropy Alpha; the renderer prefers that float payload.
fn prepared_specular_texture_color_space(
    material: Option<&ModelMaterial>,
    textures: &[ModelTexture],
) -> PreparedTextureColorSpace {
    let is_baked_color_table_ramp = material
        .and_then(|material| material.specular_texture)
        .and_then(|index| textures.get(index))
        .is_some_and(|texture| {
            texture.kind == ModelTextureKind::Specular
                && texture.path.starts_with("baked://")
                && texture.path.contains("#colorset-")
        });
    if is_baked_color_table_ramp {
        PreparedTextureColorSpace::Srgb
    } else {
        PreparedTextureColorSpace::NonColor
    }
}

fn material_extra_lighting_inputs(
    material: Option<&ModelMaterial>,
    textures: &[ModelTexture],
) -> (bool, bool) {
    let Some(material) = material else {
        return (false, false);
    };
    let sheen_lighting = material_scalar_differs(material.sheen_rate, 0.0)
        || prepared_texture_channel_has_nonzero_value(
            material.sheen_properties_texture,
            textures,
            ModelTextureKind::SheenProperties,
            0,
        );
    (
        sheen_lighting,
        material_has_sphere_input(material, textures),
    )
}

pub(crate) fn material_has_sphere_input(
    material: &ModelMaterial,
    textures: &[ModelTexture],
) -> bool {
    let iris_layer = material_shader_family(material.shader_package_name.as_deref())
        == MaterialShaderFamily::Iris
        && material.sphere_map_index >= 0.0;
    iris_layer
        || prepared_texture_channel_has_nonzero_value(
            material.sphere_properties_texture,
            textures,
            ModelTextureKind::SphereProperties,
            1,
        )
}

fn prepared_texture_channel_has_nonzero_value(
    texture_index: Option<usize>,
    textures: &[ModelTexture],
    expected_kind: ModelTextureKind,
    channel: usize,
) -> bool {
    texture_index
        .and_then(|index| textures.get(index))
        .filter(|texture| texture.kind == expected_kind)
        .is_some_and(|texture| {
            texture
                .rgba
                .chunks_exact(4)
                .any(|pixel| pixel[channel] != 0)
                || texture.rgba_f32.as_ref().is_some_and(|pixels| {
                    pixels
                        .iter()
                        .any(|pixel| pixel[channel].is_finite() && pixel[channel].abs() > 0.000_001)
                })
        })
}

fn material_has_nondefault_toon_inputs(material: &ModelMaterial) -> bool {
    material_scalar_differs(material.toon_index, 0.0)
        || material_scalar_differs(material.toon_light_scale, 2.0)
        || material_scalar_differs(material.toon_light_spec_aperture, 50.0)
        || material_scalar_differs(material.toon_reflection_scale, 2.5)
        || material_scalar_differs(material.toon_spec_index, 4.0e-45)
}

pub fn prepared_material_alpha_policy(
    material: Option<&ModelMaterial>,
    shader_family: MaterialShaderFamily,
) -> PreparedMaterialAlphaPolicy {
    let Some(material) = material else {
        return PreparedMaterialAlphaPolicy::default();
    };
    let is_character_family = matches!(
        shader_family,
        MaterialShaderFamily::Character
            | MaterialShaderFamily::CharacterGlass
            | MaterialShaderFamily::CharacterTransparency
            | MaterialShaderFamily::CharacterScroll
            | MaterialShaderFamily::CharacterTattoo
            | MaterialShaderFamily::CharacterOcclusion
    );
    let source = if shader_family == MaterialShaderFamily::Skin {
        match material.alpha_mode {
            MaterialAlphaMode::Mask => PreparedAlphaSource::BaseColorAlpha,
            _ => PreparedAlphaSource::Opaque,
        }
    } else if matches!(shader_family, MaterialShaderFamily::Water) {
        PreparedAlphaSource::MaterialTransparency
    } else if matches!(shader_family, MaterialShaderFamily::CharacterStockings) {
        PreparedAlphaSource::Opaque
    } else if matches!(shader_family, MaterialShaderFamily::CharacterReflection) {
        // Installed characterreflection.shpk PS1/PS3/PS4 never sample normal.b
        // for alpha clipping; keep it opaque unless explicitly flagged Blend/Glass.
        match material.alpha_mode {
            MaterialAlphaMode::Blend | MaterialAlphaMode::Glass => {
                PreparedAlphaSource::BaseColorAlpha
            }
            MaterialAlphaMode::Opaque | MaterialAlphaMode::Mask => PreparedAlphaSource::Opaque,
        }
    } else if matches!(
        shader_family,
        MaterialShaderFamily::CharacterTattoo
            | MaterialShaderFamily::CharacterOcclusion
            | MaterialShaderFamily::Hair
    ) {
        // charactertattoo.shpk / characterocclusion.shpk 按 DXBC PS0 从法线贴图
        // Alpha * vertex.a 取透明度；hair.shpk 同理。
        PreparedAlphaSource::NormalAlpha
    } else if matches!(
        shader_family,
        MaterialShaderFamily::CharacterGlass | MaterialShaderFamily::CharacterTransparency
    ) || (is_character_family
        && !matches!(material.alpha_mode, MaterialAlphaMode::Opaque))
    {
        // MeddleTools proves Normal Blue for the shared character surface, and
        // the installed 45059 glass normal contains a real Blue payload while
        // Alpha is constant. Installed characterglass permutations do not share
        // one output-alpha formula, so glass keeps this as an explicit preview
        // fallback under `glass_shader_parameters`, not as a recovered game formula.
        PreparedAlphaSource::NormalBlue
    } else {
        match material.alpha_mode {
            MaterialAlphaMode::Opaque => PreparedAlphaSource::Opaque,
            MaterialAlphaMode::Mask | MaterialAlphaMode::Blend | MaterialAlphaMode::Glass => {
                PreparedAlphaSource::BaseColorAlpha
            }
        }
    };
    let lighting_enabled = !matches!(
        (shader_family, material.lighting_mode),
        (
            MaterialShaderFamily::CharacterTransparency,
            MaterialLightingMode::Disabled
        )
    );

    PreparedMaterialAlphaPolicy {
        source,
        // 脸部毛发（obj/face 下的 hair 材质）走 Transparent 真混合（见
        // prepared_render_pass）：dither 深度会把半透明发丝带打成稀疏点，
        // 这里同步关闭 dither 深度预通道；头部毛发保持 Cutout+dither。
        draw_depth_mode: if matches!(shader_family, MaterialShaderFamily::Hair)
            && material
                .path
                .as_deref()
                .is_some_and(|path| path.contains("/obj/face/"))
        {
            MaterialDrawDepthMode::None
        } else {
            material.draw_depth_mode
        },
        lighting_enabled,
    }
}

pub fn prepared_texture_bindings(material: Option<&ModelMaterial>) -> PreparedTextureBindings {
    let Some(material) = material else {
        return PreparedTextureBindings::default();
    };

    PreparedTextureBindings {
        base_color: material.base_color_texture,
        colorset_diffuse: material.colorset_diffuse_texture,
        secondary_base_color: material.secondary_base_color_texture,
        normal: material.normal_texture,
        secondary_normal: material.secondary_normal_texture,
        mask: material.mask_texture,
        skin_diffuse: material.skin_diffuse_texture,
        skin_normal: material.skin_normal_texture,
        skin_mask: material.skin_mask_texture,
        material_map: material.material_map_texture,
        multi_map: material.multi_map_texture,
        specular: material.specular_texture,
        secondary_specular: material.secondary_specular_texture,
        emissive: material.emissive_texture,
        environment: material.environment_texture,
        material_properties: material.material_properties_texture,
        tile_properties: material.tile_properties_texture,
        sheen_properties: material.sheen_properties_texture,
        sphere_properties: material.sphere_properties_texture,
        tile_matrix: material.tile_matrix_texture,
        index: material.index_texture,
        water_wave: material.water_wave_texture,
        water_wave1: material.water_wave1_texture,
        water_whitecap: material.water_whitecap_texture,
        tile_normal_array: material.texture_arrays.tile_normal,
        tile_orb_array: material.texture_arrays.tile_orb,
        detail_diffuse_array: material.texture_arrays.detail_diffuse,
        detail_normal_array: material.texture_arrays.detail_normal,
    }
}

pub fn prepared_material_uv_sources(
    material: Option<&ModelMaterial>,
    shader_family: MaterialShaderFamily,
    texture_bindings: PreparedTextureBindings,
) -> PreparedMaterialUvSources {
    let mut sources = PreparedMaterialUvSources::default();
    if matches!(shader_family, MaterialShaderFamily::BgUvScroll) {
        // MeddleTools bguvscroll connects Map0 to UV0Scroll and Map1 to UV1Scroll.
        sources.scroll.base_color = texture_bindings.base_color.is_some();
        sources.scroll.normal = texture_bindings.normal.is_some();
        sources.scroll.specular = texture_bindings.specular.is_some();
        sources.scroll.secondary_base_color = texture_bindings.secondary_base_color.is_some();
        sources.scroll.secondary_normal = texture_bindings.secondary_normal.is_some();
        sources.scroll.secondary_specular = texture_bindings.secondary_specular.is_some();
    }
    if shader_family == MaterialShaderFamily::BgUvScroll
        || material.is_some_and(|m| m.bg_surface.is_some())
    {
        sources.textures.secondary_base_color = PreparedUvSource::Uv1;
        sources.textures.secondary_normal = PreparedUvSource::Uv1;
        sources.textures.secondary_specular = PreparedUvSource::Uv1;
    }
    sources
}

fn prepared_material_uses_scroll(
    material: &ModelMaterial,
    uv_sources: PreparedMaterialUvSources,
) -> bool {
    let textures = uv_sources.textures;
    let scroll = uv_sources.scroll;
    let secondary_scroll = matches!(
        material.value_mode,
        MaterialValueMode::Multi
            | MaterialValueMode::AlphaMulti2
            | MaterialValueMode::AlphaMulti3
    );
    [
        (scroll.base_color, textures.base_color),
        (
            scroll.secondary_base_color && secondary_scroll,
            textures.secondary_base_color,
        ),
        (scroll.normal, textures.normal),
        (
            scroll.secondary_normal && secondary_scroll,
            textures.secondary_normal,
        ),
        (scroll.mask, textures.mask),
        (scroll.material_map, textures.material_map),
        (scroll.multi_map, textures.multi_map),
        (scroll.specular, textures.specular),
        (
            scroll.secondary_specular && secondary_scroll,
            textures.secondary_specular,
        ),
        (scroll.emissive, textures.emissive),
        (scroll.environment, textures.environment),
        (scroll.material_properties, textures.material_properties),
        (scroll.tile_properties, textures.tile_properties),
        (scroll.sheen_properties, textures.sheen_properties),
        (scroll.sphere_properties, textures.sphere_properties),
        (scroll.tile_matrix, textures.tile_matrix),
        (scroll.index, textures.index),
        (scroll.other, textures.other),
    ]
    .into_iter()
    .any(|(enabled, source)| enabled && prepared_uv_source_has_scroll(material.uv_scroll, source))
}

fn prepared_uv_source_has_scroll(uv_scroll: [f32; 4], source: PreparedUvSource) -> bool {
    match source {
        PreparedUvSource::Uv0 => material_vec2_differs([uv_scroll[0], uv_scroll[1]], [0.0; 2]),
        PreparedUvSource::Uv1 => material_vec2_differs([uv_scroll[2], uv_scroll[3]], [0.0; 2]),
        PreparedUvSource::Uv2 | PreparedUvSource::Uv3 => false,
    }
}

pub fn prepared_material_feature_flags(
    material: Option<&ModelMaterial>,
    shader_family: MaterialShaderFamily,
    texture_bindings: PreparedTextureBindings,
) -> PreparedMaterialFeatureFlags {
    let uv_sources = prepared_material_uv_sources(material, shader_family, texture_bindings);
    let mut flags = PreparedMaterialFeatureFlags {
        uses_color_table: texture_bindings.index.is_some()
            || texture_bindings.material_properties.is_some()
            || texture_bindings.tile_properties.is_some()
            || texture_bindings.sheen_properties.is_some()
            || texture_bindings.sphere_properties.is_some()
            || texture_bindings.tile_matrix.is_some(),
        uses_tile: texture_bindings.tile_properties.is_some(),
        uses_detail: texture_bindings.multi_map.is_some(),
        uses_environment_map: texture_bindings.environment.is_some(),
        uses_secondary_maps: (material.is_some_and(|m| {
            (shader_family == MaterialShaderFamily::BgUvScroll
                && matches!(
                    m.value_mode,
                    MaterialValueMode::Multi
                        | MaterialValueMode::AlphaMulti2
                        | MaterialValueMode::AlphaMulti3
                ))
                || (m.bg_surface.is_some()
                    && matches!(
                        m.value_mode,
                        MaterialValueMode::Multi
                            | MaterialValueMode::AlphaMulti
                            | MaterialValueMode::AlphaMulti2
                            | MaterialValueMode::AlphaMulti3
                    ))
        })
            && (texture_bindings.secondary_base_color.is_some()
                || texture_bindings.secondary_normal.is_some()
                || texture_bindings.secondary_specular.is_some()))
            || (matches!(shader_family, MaterialShaderFamily::LightShaft)
                && texture_bindings.secondary_base_color.is_some()),
        ..PreparedMaterialFeatureFlags::default()
    };

    let Some(material) = material else {
        return flags;
    };

    flags.uses_vertex_color = material.apply_vertex_color || shader_family.has_vertex_color_mode();
    flags.uses_dye = material_has_color_dye_table(material);
    flags.uses_tile |= material_scalar_differs(material.tile_index, 0.0)
        || material_scalar_differs(material.tile_alpha, 1.0)
        || material_vec2_differs(material.tile_scale, [16.0, 16.0]);
    flags.uses_detail |= material_scalar_differs(material.multi_normal_scale, 1.0)
        || material_scalar_differs(material.detail_normal_scale, 1.0)
        || material_scalar_differs(material.multi_detail_normal_scale, 1.0)
        || material_scalar_differs(material.detail_id, 0.0)
        || material_scalar_differs(material.multi_detail_id, 0.0)
        || material_vec4_differs(material.detail_color, [0.5, 0.5, 0.5, 1.0])
        || material_vec4_differs(material.multi_detail_color, [0.5, 0.5, 0.5, 1.0])
        || material_vec4_differs(material.detail_color_uv_scale, [4.0; 4])
        || material_vec4_differs(material.detail_normal_uv_scale, [4.0; 4]);
    flags.uses_scroll = prepared_material_uses_scroll(material, uv_sources);
    flags.uses_toon = material.toon_bands > 0 || material.toon_ramp_texture.is_some();
    flags.uses_outline = flags.uses_toon && material.outline_width.is_finite() && material.outline_width > 0.;

    flags
}

pub fn prepared_material_unsupported_inputs(
    material: Option<&ModelMaterial>,
    draw_role: ModelMeshDrawRole,
    shader_family: MaterialShaderFamily,
    texture_bindings: PreparedTextureBindings,
) -> PreparedMaterialUnsupportedInputs {
    let feature_flags = prepared_material_feature_flags(material, shader_family, texture_bindings);
    let resource_availability = prepared_material_resource_availability(material);
    let dye_application = material
        .and_then(|material| material.staining_application.as_ref())
        .is_some_and(staining_application_is_incomplete);

    PreparedMaterialUnsupportedInputs {
        dye_application,
        runtime_color_table: feature_flags.uses_color_table,
        decal_or_crest: matches!(draw_role, ModelMeshDrawRole::CrestChange) && material.is_none_or(|m| m.crest_texture.is_none()),
        runtime_material_change: false,
        runtime_option_color: matches!(shader_family, MaterialShaderFamily::CharacterTattoo),
        runtime_decal_color: matches!(shader_family, MaterialShaderFamily::CharacterTattoo)
            || (matches!(shader_family, MaterialShaderFamily::Skin)
                && material.is_some_and(|material| {
                    !matches!(material.decal_color_mode, MaterialDecalColorMode::Off)
                })),
        runtime_decal_texture: matches!(shader_family, MaterialShaderFamily::Skin)
            && material.is_some_and(|material| {
                !matches!(material.decal_color_mode, MaterialDecalColorMode::Off)
            }),
        runtime_skin_color: matches!(shader_family, MaterialShaderFamily::Skin),
        runtime_skin_material: matches!(shader_family, MaterialShaderFamily::CharacterStockings),
        skin_sampler_composition: texture_bindings.skin_diffuse.is_some()
            || texture_bindings.skin_normal.is_some()
            || texture_bindings.skin_mask.is_some(),
        runtime_sub_color: matches!(shader_family, MaterialShaderFamily::CharacterOcclusion)
            || material.is_some_and(|material| {
                matches!(
                    material.sub_color_mode,
                    MaterialSubColorMode::Face | MaterialSubColorMode::Hair
                )
            }),
        tile_array: feature_flags.uses_tile && !resource_availability.tile_array_complete,
        detail_array: feature_flags.uses_detail && !resource_availability.detail_array_complete,
        detail_composition: false,
        incomplete_shader_family_logic: prepared_shader_family_needs_more_logic(shader_family),
        secondary_map_blend: material.is_some_and(|material| {
            matches!(shader_family, MaterialShaderFamily::BgUvScroll)
                && (texture_bindings.secondary_base_color.is_some()
                    || texture_bindings.secondary_normal.is_some()
                    || texture_bindings.secondary_specular.is_some())
                && !matches!(
                    material.value_mode,
                    MaterialValueMode::Single
                        | MaterialValueMode::Multi
                        | MaterialValueMode::AlphaMulti2
                        | MaterialValueMode::AlphaMulti3
                )
        }),
        environment_mapping: texture_bindings.environment.is_some(),
        multi_map_interpretation: texture_bindings.multi_map.is_some(),
        multi_color_composition: material.is_some_and(|material| {
            material_has_unverified_multi_color_inputs(material, shader_family, texture_bindings)
        }),
        character_reflection: matches!(shader_family, MaterialShaderFamily::CharacterReflection),
        character_scroll_variant: matches!(shader_family, MaterialShaderFamily::CharacterScroll),
        glass_shader_parameters: matches!(shader_family, MaterialShaderFamily::CharacterGlass),
        ambient_occlusion_mask: material.is_some_and(|m| m.ambient_occlusion_mask.is_some()),
        ssao_mask: false,
        sheen_lighting: !shader_family.has_cloth_lighting() && material
            .is_some_and(|material| material_scalar_differs(material.sheen_rate, 0.0)),
        sphere_lighting: false, // Resolved from the signed mask and array in model preparation.
        toon_lighting: !feature_flags.uses_toon && shader_family.has_character_wind()
            && material.is_some_and(material_has_nondefault_toon_inputs),
        lightshaft_clip: shader_family == MaterialShaderFamily::LightShaft
            && material.is_some_and(|m| {
                matches!(
                    m.lightshaft_type,
                    MaterialLightShaftType::Unknown
                )
            }),
        decal_color_mode: material.is_some_and(|material| {
            !matches!(material.decal_color_mode, MaterialDecalColorMode::Off)
        }),
        alpha_multi_values: material.is_some_and(|material| {
            let supported_alpha_multi = feature_flags.uses_secondary_maps
                && ((material.bg_surface.is_some()
                    && material.value_mode == MaterialValueMode::AlphaMulti)
                    || matches!(
                        material.value_mode,
                        MaterialValueMode::AlphaMulti2 | MaterialValueMode::AlphaMulti3
                    ));
            !supported_alpha_multi
                && matches!(
                    material.value_mode,
                    MaterialValueMode::AlphaMulti
                        | MaterialValueMode::AlphaMulti2
                        | MaterialValueMode::AlphaMulti3
                )
        }),
        alpha_shaping: material.is_some_and(|material| {
            material_scalar_differs(material.alpha_aperture, 2.0)
                || material_scalar_differs(material.alpha_offset, 0.0)
        }),
        vertex_color_composition: material.is_some_and(|material| material.apply_vertex_color),
        specular_color_mask_composition: material.is_some_and(|material| {
            material_vec4_differs(
                material.specular_color_mask,
                default_material_specular_color_mask(),
            )
        }),
        outline_composition: material.is_some_and(|material| {
            !feature_flags.uses_toon && (material_scalar_differs(material.outline_width, 0.0)
                || material_vec4_differs(material.outline_color, default_material_outline_color()))
        }),
        legacy_specular_type: material.is_some_and(material_has_unsupported_legacy_specular_type),
        legacy_gloss_composition: material.is_some_and(|material| {
            material
                .shader_package_name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("characterlegacy.shpk"))
                && material.color_table_rows.is_some()
        }),
        // Installed character DXBC proves this value is the additive bias for
        // the Tile Normal/ORB array LOD path; the renderer consumes it.
        tile_mip_bias_offset: false,
        vertex_movement_parameters: !shader_family.has_character_wind() && material.is_some_and(|material| {
            material_scalar_differs(material.vertex_movement_scale, 1.0)
                || material_scalar_differs(material.vertex_movement_max_length, 1.0)
        }),
    }
}

pub fn prepared_material_resource_availability(
    material: Option<&ModelMaterial>,
) -> PreparedMaterialResourceAvailability {
    let Some(material) = material else {
        return PreparedMaterialResourceAvailability::default();
    };
    let tile_array_complete =
        material.texture_arrays.tile_normal.is_some() && material.texture_arrays.tile_orb.is_some();
    let detail_array_complete = material.texture_arrays.detail_diffuse.is_some()
        && material.texture_arrays.detail_normal.is_some();
    PreparedMaterialResourceAvailability {
        tile_array_complete,
        detail_array_complete,
        tile_array: unvalidated_texture_array_resource(tile_array_complete),
        detail_array: unvalidated_texture_array_resource(detail_array_complete),
    }
}

fn unvalidated_texture_array_resource(bindings_complete: bool) -> PreparedTextureArrayResource {
    PreparedTextureArrayResource {
        status: if bindings_complete {
            PreparedTextureArrayStatus::Unvalidated
        } else {
            PreparedTextureArrayStatus::MissingBindings
        },
        layer_count: None,
    }
}

fn prepared_material_resource_availability_for_model(
    material: Option<&ModelMaterial>,
    textures: &[ModelTexture],
) -> PreparedMaterialResourceAvailability {
    let mut availability = prepared_material_resource_availability(material);
    let Some(material) = material else {
        return availability;
    };
    availability.tile_array = prepared_texture_array_resource(
        material.texture_arrays.tile_normal,
        material.texture_arrays.tile_orb,
        textures,
        ModelTextureKind::TileNormalArray,
        ModelTextureKind::TileOrbArray,
    );
    availability.detail_array = prepared_texture_array_resource(
        material.texture_arrays.detail_diffuse,
        material.texture_arrays.detail_normal,
        textures,
        ModelTextureKind::DetailDiffuseArray,
        ModelTextureKind::DetailNormalArray,
    );
    availability
}

fn prepared_texture_array_resource(
    first_index: Option<usize>,
    second_index: Option<usize>,
    textures: &[ModelTexture],
    first_kind: ModelTextureKind,
    second_kind: ModelTextureKind,
) -> PreparedTextureArrayResource {
    let (Some(first_index), Some(second_index)) = (first_index, second_index) else {
        return PreparedTextureArrayResource::default();
    };
    let (Some(first), Some(second)) = (textures.get(first_index), textures.get(second_index))
    else {
        return PreparedTextureArrayResource {
            status: PreparedTextureArrayStatus::MissingTexture,
            layer_count: None,
        };
    };
    if first.kind != first_kind || second.kind != second_kind {
        return PreparedTextureArrayResource {
            status: PreparedTextureArrayStatus::WrongTextureKind,
            layer_count: None,
        };
    }
    if textures
        .iter()
        .position(|texture| texture.kind == first_kind)
        != Some(first_index)
        || textures
            .iter()
            .position(|texture| texture.kind == second_kind)
            != Some(second_index)
    {
        return PreparedTextureArrayResource {
            status: PreparedTextureArrayStatus::NonCanonicalBinding,
            layer_count: None,
        };
    }
    if !texture_array_layout_is_valid(first) || !texture_array_layout_is_valid(second) {
        return PreparedTextureArrayResource {
            status: PreparedTextureArrayStatus::InvalidLayout,
            layer_count: None,
        };
    }
    if first.width != second.width
        || first.height != second.height
        || first.array_size != second.array_size
        || first.array_layer_height != second.array_layer_height
    {
        return PreparedTextureArrayResource {
            status: PreparedTextureArrayStatus::IncompatiblePair,
            layer_count: None,
        };
    }
    PreparedTextureArrayResource {
        status: PreparedTextureArrayStatus::Ready,
        layer_count: Some(first.array_size),
    }
}

pub(crate) fn texture_array_layout_is_valid(texture: &ModelTexture) -> bool {
    let expected_rgba_len = usize::from(texture.width)
        .checked_mul(usize::from(texture.height))
        .and_then(|pixel_count| pixel_count.checked_mul(4));
    texture.width != 0
        && texture.array_size > 1
        && texture.array_layer_height != 0
        && u32::from(texture.height)
            == u32::from(texture.array_size) * u32::from(texture.array_layer_height)
        && expected_rgba_len == Some(texture.rgba.len())
}

pub fn prepared_material_runtime_fallbacks(
    draw_role: ModelMeshDrawRole,
    material: Option<&ModelMaterial>,
) -> PreparedMaterialRuntimeFallbacks {
    PreparedMaterialRuntimeFallbacks {
        decal_or_crest: if matches!(draw_role, ModelMeshDrawRole::CrestChange) && material.is_none_or(|m| m.crest_texture.is_none()) {
            PreparedRuntimeFallback::TransparentTexture
        } else {
            PreparedRuntimeFallback::NotRequired
        },
        material_change: if matches!(draw_role, ModelMeshDrawRole::MaterialChange) {
            PreparedRuntimeFallback::BaseMaterial
        } else {
            PreparedRuntimeFallback::NotRequired
        },
    }
}

pub fn prepared_material_runtime_input_requirements(
    shader_family: MaterialShaderFamily,
    unsupported: PreparedMaterialUnsupportedInputs,
    has_color_table_rows: bool,
) -> PreparedMaterialRuntimeInputRequirements {
    let tattoo_decal_color = matches!(shader_family, MaterialShaderFamily::CharacterTattoo)
        && unsupported.runtime_decal_color;
    let skin_decal_color =
        matches!(shader_family, MaterialShaderFamily::Skin) && unsupported.runtime_decal_color;
    let on_render_material_output = unsupported.decal_or_crest
        || unsupported.runtime_skin_material
        || unsupported.runtime_decal_texture
        || skin_decal_color;
    let character_color_table_final =
        matches!(shader_family, MaterialShaderFamily::Character) && has_color_table_rows;

    PreparedMaterialRuntimeInputRequirements {
        character_instance_state: unsupported.runtime_option_color
            || tattoo_decal_color
            || unsupported.runtime_skin_color
            || unsupported.runtime_sub_color,
        on_render_material_output,
        material_dynamic_emissive_color: character_color_table_final,
        instance_mul_color: character_color_table_final,
        instance_camera_light_parameters: character_color_table_final,
        gpu_color_table_texture: unsupported.runtime_color_table,
        resolved_resource_handles: on_render_material_output || unsupported.runtime_material_change,
        model_wetness_parameters: unsupported.legacy_gloss_composition,
        scene_ambient_parameters: unsupported.legacy_gloss_composition,
        reflection_array_texture: unsupported.legacy_gloss_composition,
    }
}

fn material_has_color_dye_table(material: &ModelMaterial) -> bool {
    material.has_color_dye_table || material.color_dye_table.is_some()
}

fn staining_application_is_incomplete(application: &ModelStainingApplication) -> bool {
    application.error.is_some()
        || application.report.template_kind_mismatch
        || application.report.rows_skipped_missing_template != 0
        || application.report.rows_unavailable != 0
}

fn prepared_shader_family_needs_more_logic(shader_family: MaterialShaderFamily) -> bool {
    matches!(
        shader_family,
        MaterialShaderFamily::Skin
            | MaterialShaderFamily::CharacterStockings
            | MaterialShaderFamily::CharacterGlass
            | MaterialShaderFamily::CharacterReflection
            | MaterialShaderFamily::CharacterTransparency
            | MaterialShaderFamily::CharacterScroll
            | MaterialShaderFamily::CharacterTattoo
            | MaterialShaderFamily::CharacterOcclusion
            | MaterialShaderFamily::Crystal
            | MaterialShaderFamily::LightShaft
    )
}

pub fn prepared_texture_sampling_for_kind(kind: ModelTextureKind) -> PreparedTextureSampling {
    match kind {
        ModelTextureKind::BaseColor
        | ModelTextureKind::SecondaryBaseColor
        | ModelTextureKind::Emissive => PreparedTextureSampling {
            color_space: PreparedTextureColorSpace::Srgb,
            filter: PreparedTextureFilter::Linear,
            address_mode: PreparedTextureAddressMode::Repeat,
        },
        ModelTextureKind::SphereMapArray => PreparedTextureSampling {
            color_space: PreparedTextureColorSpace::NonColor,
            filter: PreparedTextureFilter::Linear,
            address_mode: PreparedTextureAddressMode::ClampToEdge,
        },
        ModelTextureKind::Index
        | ModelTextureKind::TileProperties
        | ModelTextureKind::SheenProperties
        | ModelTextureKind::SphereProperties
        | ModelTextureKind::TileMatrixProperties
        | ModelTextureKind::TileNormalArray
        | ModelTextureKind::TileOrbArray
        | ModelTextureKind::DetailDiffuseArray
        | ModelTextureKind::DetailNormalArray => PreparedTextureSampling {
            color_space: PreparedTextureColorSpace::NonColor,
            filter: PreparedTextureFilter::Nearest,
            address_mode: PreparedTextureAddressMode::Repeat,
        },
        ModelTextureKind::Normal
        | ModelTextureKind::SecondaryNormal
        | ModelTextureKind::Specular
        | ModelTextureKind::SecondarySpecular
        | ModelTextureKind::Mask
        | ModelTextureKind::MaterialMap
        | ModelTextureKind::MultiMap
        | ModelTextureKind::MaterialProperties
        | ModelTextureKind::WaterWave
        | ModelTextureKind::WaterWaveSecondary
        | ModelTextureKind::WaterWhitecap
        | ModelTextureKind::Environment
        | ModelTextureKind::Other => PreparedTextureSampling {
            color_space: PreparedTextureColorSpace::NonColor,
            filter: PreparedTextureFilter::Linear,
            address_mode: PreparedTextureAddressMode::Repeat,
        },
    }
}

fn material_scalar_differs(value: f32, default: f32) -> bool {
    value.is_finite() && (value - default).abs() > 0.000_001
}

fn material_has_unsupported_legacy_specular_type(material: &ModelMaterial) -> bool {
    match material.specular_type {
        MaterialSpecularType::Default => false,
        MaterialSpecularType::Unknown => true,
        MaterialSpecularType::Mask => {
            let is_character_legacy = material
                .shader_package_name
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("characterlegacy.shpk"));
            !(is_character_legacy
                && matches!(
                    material.value_mode,
                    MaterialValueMode::MultiMaterial | MaterialValueMode::Compatibility
                ))
        }
    }
}

fn material_vec2_differs(value: [f32; 2], default: [f32; 2]) -> bool {
    value
        .into_iter()
        .zip(default)
        .any(|(value, default)| material_scalar_differs(value, default))
}

fn material_vec4_differs(value: [f32; 4], default: [f32; 4]) -> bool {
    value
        .into_iter()
        .zip(default)
        .any(|(value, default)| material_scalar_differs(value, default))
}

fn material_has_unverified_multi_color_inputs(
    material: &ModelMaterial,
    shader_family: MaterialShaderFamily,
    texture_bindings: PreparedTextureBindings,
) -> bool {
    let has_multi_diffuse = material_vec4_differs(
        material.shader_multi_diffuse_color,
        default_material_shader_diffuse_color(),
    );
    let verified_multi_diffuse = matches!(shader_family, MaterialShaderFamily::BgUvScroll)
        && matches!(material.value_mode, MaterialValueMode::Multi)
        && texture_bindings.secondary_base_color.is_some();
    let has_multi_emissive = material_vec4_differs(
        material.shader_multi_emissive_color,
        default_material_shader_emissive_color(),
    );
    let verified_bg_layers = material.bg_surface.is_some()
        && matches!(
            material.value_mode,
            MaterialValueMode::Multi | MaterialValueMode::AlphaMulti
        )
        && texture_bindings.secondary_base_color.is_some();
    !verified_bg_layers && ((has_multi_diffuse && !verified_multi_diffuse) || has_multi_emissive)
}

fn prepared_render_pass(
    material: Option<&ModelMaterial>,
    draw_role: ModelMeshDrawRole,
    shader_family: MaterialShaderFamily,
) -> PreparedRenderPass {
    // Keep depth writes for lips and internal mouth surfaces even on imported
    // models that inferred Blend from unused transparent atlas texels.
    if shader_family == MaterialShaderFamily::Skin {
        return match material.map(|m| m.alpha_mode) {
            Some(MaterialAlphaMode::Mask) => PreparedRenderPass::Cutout,
            _ => PreparedRenderPass::Opaque,
        };
    }
    if draw_role == ModelMeshDrawRole::VerticalFog
        && shader_family == MaterialShaderFamily::VerticalFog
    {
        return PreparedRenderPass::VerticalFog;
    }
    if draw_role == ModelMeshDrawRole::LightShaft
        || shader_family == MaterialShaderFamily::LightShaft
    {
        return PreparedRenderPass::AdditiveLightShaft;
    }
    if matches!(draw_role, ModelMeshDrawRole::CrestChange) {
        return PreparedRenderPass::Transparent;
    }
    if matches!(draw_role, ModelMeshDrawRole::Glass) {
        return PreparedRenderPass::Glass;
    }
    if matches!(shader_family, MaterialShaderFamily::CharacterGlass) {
        return PreparedRenderPass::Glass;
    }
    if matches!(
        shader_family,
        MaterialShaderFamily::CharacterTransparency
            | MaterialShaderFamily::CharacterTattoo
            | MaterialShaderFamily::CharacterOcclusion
    ) {
        return PreparedRenderPass::Transparent;
    }
    if matches!(shader_family, MaterialShaderFamily::CharacterStockings) {
        return PreparedRenderPass::Opaque;
    }

    let Some(material) = material else {
        return PreparedRenderPass::Opaque;
    };
    if matches!(shader_family, MaterialShaderFamily::Water) {
        return PreparedRenderPass::Transparent;
    }

    match material.alpha_mode {
        MaterialAlphaMode::Glass => PreparedRenderPass::Glass,
        // hair.shpk 的 Blend 在游戏内表现为 alpha clip（发丝覆盖头皮，真实
        // 纹理解码：normal A 为发丝透明度图）；头部毛发走 true blend 会透出
        // 头皮鳞片/皮肤纹理（敖龙前额鳞片透出实证），按 Cutout。
        MaterialAlphaMode::Blend
            if matches!(shader_family, MaterialShaderFamily::Hair)
                && !material
                    .path
                    .as_deref()
                    .is_some_and(|path| path.contains("/obj/face/")) =>
        {
            PreparedRenderPass::Cutout
        }
        // 脸部毛发（眉毛/睫毛，obj/face 下的 hair 材质）：下方是平滑皮肤而非
        // 头皮，细发丝在 mipmap 下溶成半透明渐变带，screen-door 抖动会把它打
        // 成稀疏白点（敖龙女睫毛实证）；游戏内表现为柔和半透明，走
        // Transparent（按三角形排序的真混合）。
        MaterialAlphaMode::Blend => PreparedRenderPass::Transparent,
        MaterialAlphaMode::Mask => PreparedRenderPass::Cutout,
        MaterialAlphaMode::Opaque => match material.render_mode {
            MaterialRenderMode::Glass => PreparedRenderPass::Glass,
            MaterialRenderMode::Transparent => PreparedRenderPass::Transparent,
            MaterialRenderMode::Opaque => PreparedRenderPass::Opaque,
        },
    }
}

fn default_material_opacity() -> f32 {
    1.0
}

fn default_lip_roughness_scale() -> f32 {
    0.7
}

fn default_material_water_deep_color() -> [f32; 4] {
    [0.3529, 0.372_549, 0.3921, 1.0]
}

fn default_material_water_refraction_color() -> [f32; 4] {
    [0.4117, 0.4313, 0.4509, 1.0]
}

fn default_material_water_whitecap_color() -> [f32; 4] {
    [0.4509, 0.4705, 0.4901, 0.3]
}

fn default_material_normal_scale() -> f32 {
    1.0
}

fn default_material_vertex_movement() -> f32 {
    1.0
}

fn default_material_alpha_aperture() -> f32 {
    2.0
}

fn default_material_character_scroll_slot() -> [f32; 4] {
    [1.0, 1.0, 0.0, 0.0]
}

fn default_material_shadow_alpha_threshold() -> f32 {
    0.5
}

fn default_material_glass_ior() -> f32 {
    1.0
}

fn default_material_glass_thickness_max() -> f32 {
    0.01
}

fn default_material_tile_alpha() -> f32 {
    1.0
}

fn default_material_tile_scale() -> [f32; 2] {
    [16.0, 16.0]
}

fn is_zero_u8(value: &u8) -> bool { *value == 0 }

fn default_material_toon_light_scale() -> f32 {
    2.0
}

fn default_material_toon_light_spec_aperture() -> f32 {
    50.0
}

fn default_material_toon_reflection_scale() -> f32 {
    2.5
}

fn default_material_toon_spec_index() -> f32 {
    4.0e-45
}

fn default_material_sheen_aperture() -> f32 {
    1.0
}

fn default_material_detail_uv_scale() -> [f32; 4] {
    [4.0, 4.0, 4.0, 4.0]
}

fn default_material_detail_color() -> [f32; 4] {
    [0.5, 0.5, 0.5, 1.0]
}

fn default_material_detail_color_strength() -> [f32; 4] {
    [0.3; 4]
}

fn default_material_shader_diffuse_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_material_shader_emissive_color() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn default_material_outline_color() -> [f32; 4] {
    [0.0, 0.0, 0.0, 1.0]
}

fn default_material_specular_color_mask() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_material_ssao_mask() -> f32 {
    1.0
}

fn default_material_uv_scale() -> [f32; 4] {
    [1.0; 4]
}

fn default_material_white_eye_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 0.0]
}

fn default_material_iris_ring_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_material_iris_ring_emissive_intensity() -> f32 {
    0.25
}

fn default_material_iris_ring_uv_radius() -> [f32; 2] {
    [0.158, 0.174]
}

fn default_material_iris_ring_uv_fade_width() -> [f32; 2] {
    [0.04, 0.02]
}

fn default_material_lightshaft_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

fn default_material_lightshaft_tex_u() -> [f32; 4] {
    [1.0, 0.0, 0.0, 0.0]
}

fn default_material_lightshaft_tex_v() -> [f32; 4] {
    [0.0, 1.0, 0.0, 0.0]
}

fn default_material_lightshaft_near_clip() -> f32 {
    0.25
}

fn default_render_backfaces() -> bool {
    true
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelTextureBcFormat {
    Bc1,
    Bc2,
    Bc3,
    Bc5,
    Bc7,
}

impl ModelTextureBcFormat {
    pub fn block_bytes(self) -> u32 {
        match self {
            Self::Bc1 => 8,
            Self::Bc2 | Self::Bc3 | Self::Bc5 | Self::Bc7 => 16,
        }
    }

    pub fn raw_tex_format_id(self) -> u32 {
        match self {
            Self::Bc1 => 0x3420,
            Self::Bc2 => 0x3430,
            Self::Bc3 => 0x3431,
            Self::Bc5 => 0x6230,
            Self::Bc7 => 0x6432,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelTextureBcMip {
    pub width: u16,
    pub height: u16,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelTextureBc {
    pub format: ModelTextureBcFormat,
    pub mips: Vec<ModelTextureBcMip>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelTexture {
    pub path: String,
    pub kind: ModelTextureKind,
    #[serde(default, skip_serializing_if = "ModelTextureTexelLayout::is_standard")]
    pub texel_layout: ModelTextureTexelLayout,
    pub width: u16,
    pub height: u16,
    #[serde(default = "default_texture_array_size")]
    pub array_size: u16,
    #[serde(default)]
    pub array_layer_height: u16,
    /// Authored RGBA8 cube levels, each containing +X, -X, +Y, -Y, +Z, -Z.
    /// Width and height describe one base face. Empty for flat textures.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cube_mips: Vec<Vec<u8>>,
    pub rgba: Vec<u8>,
    /// Optional per-pixel float channels for non-unorm semantic data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rgba_f32: Option<Vec<[f32; 4]>>,
    /// Optional hardware BC-compressed mip chain for direct WebGPU upload (zero CPU decode).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bc: Option<ModelTextureBc>,
}

impl ModelTexture {
    pub(crate) fn has_valid_cube(&self) -> bool {
        self.width > 0 && self.width == self.height && !self.cube_mips.is_empty()
            && self.cube_mips.len() <= self.width.ilog2() as usize + 1
            && self.cube_mips.iter().enumerate().all(|(level, mip)| {
                let side = u64::from(self.width >> level);
                mip.len() as u64 == side * side * 24
            })
    }

    /// Base-mip pixels in source layer order, decoding flat BC textures on demand.
    pub fn decoded_rgba(&self) -> std::borrow::Cow<'_, [u8]> {
        if let Some(base) = self.cube_mips.first() {
            return std::borrow::Cow::Borrowed(base);
        }
        if !self.rgba.is_empty() {
            return std::borrow::Cow::Borrowed(&self.rgba);
        }
        if let Some(bc) = &self.bc
            && let Some(rgba) = crate::assets::texture_decode::decode_bc_base_to_rgba(bc)
        {
            return std::borrow::Cow::Owned(rgba);
        }
        std::borrow::Cow::Borrowed(&self.rgba)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelTextureTexelLayout {
    #[default]
    Standard,
    /// Per source index texel, generic ColorTable A and B values occupy adjacent X texels.
    ColorTableRampAb,
    /// Per source index texel, ColorTable A and B values occupy adjacent X texels.
    ColorTableTileRampAb,
    /// RGBA8 base mip in consecutive Z slices. Width and height describe one slice.
    Volume,
}

impl ModelTextureTexelLayout {
    fn is_standard(&self) -> bool {
        *self == Self::Standard
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelTextureKind {
    BaseColor,
    SecondaryBaseColor,
    Normal,
    SecondaryNormal,
    Mask,
    /// Explicit `g_SamplerMaterial` texture. Its channel semantics are shader-specific.
    MaterialMap,
    /// Explicit `g_SamplerMulti` texture. Its channel semantics are shader-specific.
    MultiMap,
    Specular,
    SecondarySpecular,
    Emissive,
    /// Explicit `g_SamplerEnvMap` texture used by BG/crystal environment mapping.
    Environment,
    /// ColorTable 派生出的物理参数贴图，通道为 metalness / roughness / gloss / specular strength。
    MaterialProperties,
    /// ColorTable 派生出的 tile 参数贴图，通道为 tile index / tile alpha / 1 / 1。
    TileProperties,
    /// ColorTable 派生出的 sheen 参数贴图，通道为 sheen rate / tint / aperture / 1。
    SheenProperties,
    /// ColorTable 派生出的 sphere map 参数贴图，通道为 sphere index / sphere mask / 1 / 1。
    SphereProperties,
    /// ColorTable 派生出的 tile matrix 参数贴图，通道为 UU / UV / VU / VV。
    TileMatrixProperties,
    /// ColorTable 行索引贴图 (`_id.tex`)，本身不是颜色，用于逐像素查调色板
    Index,
    TileNormalArray,
    TileOrbArray,
    DetailDiffuseArray,
    DetailNormalArray,
    SphereMapArray,
    WaterWave,
    WaterWaveSecondary,
    WaterWhitecap,
    Other,
}

fn default_texture_array_size() -> u16 {
    1
}

pub trait ModelRenderData {
    fn bounds(&self) -> &ModelBounds;
    fn materials(&self) -> &[ModelMaterial];
    fn textures(&self) -> &[ModelTexture];
    fn meshes(&self) -> &[ModelMesh];

    fn mesh_component_index(&self, _mesh_index: usize) -> u16 {
        0
    }
}

impl ModelRenderData for ModelData {
    fn bounds(&self) -> &ModelBounds {
        &self.bounds
    }

    fn materials(&self) -> &[ModelMaterial] {
        &self.materials
    }

    fn textures(&self) -> &[ModelTexture] {
        &self.textures
    }

    fn meshes(&self) -> &[ModelMesh] {
        &self.meshes
    }
}

impl ModelRenderData for ModelAsset {
    fn bounds(&self) -> &ModelBounds {
        &self.bounds
    }

    fn materials(&self) -> &[ModelMaterial] {
        &self.materials
    }

    fn textures(&self) -> &[ModelTexture] {
        &self.textures
    }

    fn meshes(&self) -> &[ModelMesh] {
        &self.meshes
    }

    fn mesh_component_index(&self, mesh_index: usize) -> u16 {
        self.mesh_components.get(mesh_index).copied().unwrap_or(0)
    }
}

impl ModelRenderData for LoadedModel {
    fn bounds(&self) -> &ModelBounds {
        &self.bounds
    }

    fn materials(&self) -> &[ModelMaterial] {
        &self.materials
    }

    fn textures(&self) -> &[ModelTexture] {
        &self.textures
    }

    fn meshes(&self) -> &[ModelMesh] {
        &self.meshes
    }

    fn mesh_component_index(&self, mesh_index: usize) -> u16 {
        self.meshes
            .get(mesh_index)
            .map(|mesh| weapon_model_mesh_component_index(self, mesh))
            .unwrap_or(0)
    }
}

/// 网格的预览 component 序号。武器/装备按主（0）副（1）模型路径区分；
/// 无主次之分的多 MDL 合并模型（家具/庭具，model_sub 恒为 None）按 MDL 在
/// 网格列表中首次出现的顺序编号，单 MDL 模型恒为 0。
pub fn weapon_model_mesh_component_index(model: &LoadedModel, mesh: &ModelMesh) -> u16 {
    if let Some(secondary) = model.model_sub {
        let secondary_match = weapon_model_path_matches(&mesh.path, secondary);
        let primary_match = weapon_model_path_matches(&mesh.path, model.model_main);
        return u16::from(secondary_match && !primary_match);
    }
    mdl_mesh_component_ordinal(model, mesh)
}

/// 按 mesh path 的 MDL 根（`#part-...` 后缀之前的部分）在网格列表中首次
/// 出现的顺序给出 component 序号。
fn mdl_mesh_component_ordinal(model: &LoadedModel, mesh: &ModelMesh) -> u16 {
    let target = mdl_mesh_path_root(&mesh.path);
    let mut roots: Vec<&str> = Vec::new();
    for candidate in &model.meshes {
        let root = mdl_mesh_path_root(&candidate.path);
        if root == target {
            return roots.len() as u16;
        }
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    0
}

fn mdl_mesh_path_root(path: &str) -> &str {
    path.split_once('#').map(|(root, _)| root).unwrap_or(path)
}

fn weapon_model_path_matches(path: &str, model: PackedModelId) -> bool {
    let path = path.replace('\\', "/").to_ascii_lowercase();
    path.contains(&format!(
        "/w{:04}/obj/body/b{:04}/",
        model.model_id, model.body_id
    )) || path.starts_with(&format!(
        "chara/weapon/w{:04}/obj/body/b{:04}/",
        model.model_id, model.body_id
    ))
}

impl<T: ModelRenderData + ?Sized> ModelRenderData for std::rc::Rc<T> {
    fn bounds(&self) -> &ModelBounds {
        self.as_ref().bounds()
    }

    fn materials(&self) -> &[ModelMaterial] {
        self.as_ref().materials()
    }

    fn textures(&self) -> &[ModelTexture] {
        self.as_ref().textures()
    }

    fn meshes(&self) -> &[ModelMesh] {
        self.as_ref().meshes()
    }

    fn mesh_component_index(&self, mesh_index: usize) -> u16 {
        self.as_ref().mesh_component_index(mesh_index)
    }
}

impl<T: ModelRenderData + ?Sized> ModelRenderData for std::sync::Arc<T> {
    fn bounds(&self) -> &ModelBounds {
        self.as_ref().bounds()
    }

    fn materials(&self) -> &[ModelMaterial] {
        self.as_ref().materials()
    }

    fn textures(&self) -> &[ModelTexture] {
        self.as_ref().textures()
    }

    fn meshes(&self) -> &[ModelMesh] {
        self.as_ref().meshes()
    }

    fn mesh_component_index(&self, mesh_index: usize) -> u16 {
        self.as_ref().mesh_component_index(mesh_index)
    }
}

/// ColorTable 单行中参与烘焙的颜色（线性空间）
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ColorTableRowColors {
    pub diffuse: [f32; 3],
    pub specular: [f32; 3],
    pub emissive: [f32; 3],
    /// Dawntrail ColorTable Scalar11，受 ColorDyeTable 的 Scalar3 flag 控制。
    pub scalar3: f32,
    pub gloss_strength: f32,
    pub specular_strength: f32,
    pub roughness: f32,
    pub metalness: f32,
    pub anisotropy: f32,
    /// ColorTable Tile Alpha，属于 tile 属性，不等同于材质整体透明度。
    pub tile_alpha: f32,
    /// Meddle 的 TileIndex 语义值。Dawntrail 行来自 half(tile_set) * 64。
    pub tile_index: f32,
    pub sheen_rate: f32,
    pub sheen_tint: f32,
    /// Dawntrail ColorTable SheenAptitude (Meddle field 14). This is distinct
    /// from the material-level `g_SheenAperture` constant stored elsewhere.
    pub sheen_aperture: f32,
    pub sphere_index: f32,
    pub sphere_mask: f32,
    /// Dawntrail ColorTable pixel 5 alpha (`unknown8`): `characterscroll.shpk`
    /// scroll slot selector (`0` = disabled, `1` = slot 0, `2` = slot 1).
    #[serde(default)]
    pub scroll_slot: f32,
    /// Meddle TileMatrix 顺序: UU / UV / VU / VV。
    pub tile_matrix: [f32; 4],
}

impl Default for ColorTableRowColors {
    fn default() -> Self {
        Self {
            diffuse: [0.0; 3],
            specular: [0.0; 3],
            emissive: [0.0; 3],
            scalar3: 0.0,
            gloss_strength: 1.0,
            specular_strength: 1.0,
            roughness: 0.5,
            metalness: 0.0,
            anisotropy: 0.0,
            tile_alpha: 1.0,
            tile_index: 0.0,
            sheen_rate: 0.0,
            sheen_tint: 0.0,
            sheen_aperture: 0.0,
            sphere_index: 0.0,
            sphere_mask: 0.0,
            scroll_slot: 0.0,
            tile_matrix: [1.0, 0.0, 0.0, 1.0],
        }
    }
}

/// 由 ColorTable + 索引贴图烘焙出的贴图（RGBA8，与索引贴图同尺寸）。
///
/// `diffuse_rgba` / `specular_rgba` / `emissive_rgba` 的 RGB 为 sRGB 编码；
/// `diffuse_rgba` 的 Alpha 固定为不透明；ColorTable TileAlpha 是 tile 属性，不是材质透明度。
/// diffuse/specular float payload 的 RGB 为未 clamp 的线性值；specular Alpha 额外保留
/// 未 clamp 的 ColorTable Anisotropy。RGBA8 版本只作为兼容 payload，不能表达 installed HDR。
/// `material_rgba` 保留兼容线性 unorm；float payload 的通道顺序对齐 MeddleTools:
/// metalness / roughness / gloss strength / specular strength，并避免 installed
/// GlossStrength/SpecularStrength 超过 1 时被静默截断。
/// 额外的 ColorTable 语义贴图提供线性 unorm fallback；SheenProperties 的
/// 第三通道是 ColorTable SheenAptitude，不是材质常量 `g_SheenAperture`；
/// SphereProperties 与 TileMatrixProperties 同时保留未 clamp 的 float 通道。
/// TileIndex 与 SphereIndex 在调用前已从 Dawntrail half bits 解码，
/// bake 时分别按 0..64 与 0..255 归一化。
#[derive(Clone, Debug, PartialEq)]
pub struct BakedColorTableMaps {
    pub diffuse_rgba: Vec<u8>,
    /// Linear ColorTable diffuse RGB plus opaque alpha.
    pub diffuse_rgba_f32: Vec<[f32; 4]>,
    pub diffuse_ab_rgba: Vec<u8>,
    /// Adjacent A/B linear ColorTable diffuse RGB plus opaque alpha.
    pub diffuse_ab_rgba_f32: Vec<[f32; 4]>,
    pub specular_rgba: Vec<u8>,
    /// Linear ColorTable specular RGB plus unclamped Anisotropy alpha.
    pub specular_rgba_f32: Vec<[f32; 4]>,
    pub specular_ab_rgba: Vec<u8>,
    /// Adjacent A/B linear specular RGB plus unclamped Anisotropy alpha.
    pub specular_ab_rgba_f32: Vec<[f32; 4]>,
    pub material_rgba: Vec<u8>,
    pub material_rgba_f32: Vec<[f32; 4]>,
    pub material_ab_rgba: Vec<u8>,
    pub material_ab_rgba_f32: Vec<[f32; 4]>,
    pub tile_properties_rgba: Vec<u8>,
    /// TileIndex/TileAlpha A and B ramps packed as two horizontal texels per
    /// source index pixel. The third channel stores the original index-texture
    /// G value; the runtime shader derives the A-to-B interpolation factor as
    /// `1 - G`.
    pub tile_properties_ab_rgba: Vec<u8>,
    pub sheen_properties_rgba: Vec<u8>,
    pub sheen_properties_rgba_f32: Vec<[f32; 4]>,
    pub sheen_properties_ab_rgba: Vec<u8>,
    pub sheen_properties_ab_rgba_f32: Vec<[f32; 4]>,
    pub sphere_properties_rgba: Vec<u8>,
    pub sphere_properties_rgba_f32: Vec<[f32; 4]>,
    pub sphere_properties_ab_rgba: Vec<u8>,
    pub sphere_properties_ab_rgba_f32: Vec<[f32; 4]>,
    pub tile_matrix_rgba: Vec<u8>,
    pub tile_matrix_rgba_f32: Vec<[f32; 4]>,
    /// TileMatrix A and B ramps packed as two horizontal texels per source
    /// index pixel, preserving the non-linear array sampling order.
    pub tile_matrix_ab_rgba: Vec<u8>,
    pub tile_matrix_ab_rgba_f32: Vec<[f32; 4]>,
    /// 所有行 emissive 全黑时为 None
    pub emissive_rgba: Option<Vec<u8>>,
    /// Linear emissive RGB preserving values above display white.
    pub emissive_rgba_f32: Option<Vec<[f32; 4]>>,
    pub emissive_ab_rgba: Option<Vec<u8>>,
    /// Adjacent A/B linear emissive RGB preserving HDR values.
    pub emissive_ab_rgba_f32: Option<Vec<[f32; 4]>>,
}

/// 按 `_id.tex` 逐像素查 ColorTable 烘焙 diffuse / emissive 贴图。
///
/// MeddleTools 的 ColorTable ramp 语义按偶/奇行拆成 A/B ramp；这里用 R 通道选择行对，
/// 行对 i 对应表中第 2i 与 2i+1 行；DXBC 使用 `1 - G` 作为从偶数 A 行
/// 到奇数 B 行的线性插值因子。
/// Dawntrail 通常是 32 行、16 个行对，R 通道以 17 为步长；Legacy 是 16 行、8 个行对。
/// `rows` 为 ColorTable 全部行；`id_rgba` 为索引贴图 RGBA8 数据。
/// 超大型索引贴图（常见于 2048² 服装）会同时产生二十余张 RGBA/float
/// 烘焙图，Web 端可能直接 OOM；超过预算时返回 None，让调用方保留未烘焙
/// 材质而不是终止整个 WASM 进程。
pub const MAX_COLOR_TABLE_BAKE_PIXELS: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BakedColorTableAbMaps {
    pub diffuse_ab_rgba: Vec<u8>,
    pub diffuse_ab_rgba_f32: Vec<[f32; 4]>,
    pub specular_ab_rgba: Vec<u8>,
    pub specular_ab_rgba_f32: Vec<[f32; 4]>,
    pub material_ab_rgba: Vec<u8>,
    pub material_ab_rgba_f32: Vec<[f32; 4]>,
    pub tile_properties_ab_rgba: Vec<u8>,
    pub sheen_properties_ab_rgba: Vec<u8>,
    pub sheen_properties_ab_rgba_f32: Vec<[f32; 4]>,
    pub sphere_properties_ab_rgba: Vec<u8>,
    pub sphere_properties_ab_rgba_f32: Vec<[f32; 4]>,
    pub tile_matrix_ab_rgba: Vec<u8>,
    pub tile_matrix_ab_rgba_f32: Vec<[f32; 4]>,
    pub emissive_ab_rgba: Option<Vec<u8>>,
    pub emissive_ab_rgba_f32: Option<Vec<[f32; 4]>>,
}

struct PrecomputedColorTablePair {
    row_a: ColorTableRowColors,
    row_b: ColorTableRowColors,
    diffuse_a_u8: [u8; 4],
    diffuse_b_u8: [u8; 4],
    diffuse_ab_u8: [u8; 8],
    diffuse_a_f32: [f32; 4],
    diffuse_b_f32: [f32; 4],
    specular_a_u8: [u8; 4],
    specular_b_u8: [u8; 4],
    specular_ab_u8: [u8; 8],
    specular_a_f32: [f32; 4],
    specular_b_f32: [f32; 4],
    material_a_u8: [u8; 4],
    material_b_u8: [u8; 4],
    material_ab_u8: [u8; 8],
    material_a_f32: [f32; 4],
    material_b_f32: [f32; 4],
    tile_a_rg: [u8; 2],
    tile_b_rg: [u8; 2],
    tile_a_u8: [u8; 4],
    tile_b_u8: [u8; 4],
    sheen_a_u8: [u8; 4],
    sheen_b_u8: [u8; 4],
    sheen_ab_u8: [u8; 8],
    sheen_a_f32: [f32; 4],
    sheen_b_f32: [f32; 4],
    sphere_a_u8: [u8; 4],
    sphere_b_u8: [u8; 4],
    sphere_ab_u8: [u8; 8],
    sphere_a_f32: [f32; 4],
    sphere_b_f32: [f32; 4],
    sphere_a_ab_f32: [f32; 4],
    sphere_b_ab_f32: [f32; 4],
    tile_matrix_a_u8: [u8; 4],
    tile_matrix_b_u8: [u8; 4],
    tile_matrix_ab_u8: [u8; 8],
    emissive_a_u8: [u8; 4],
    emissive_b_u8: [u8; 4],
    emissive_ab_u8: [u8; 8],
    emissive_a_f32: [f32; 4],
    emissive_b_f32: [f32; 4],
    can_emit: bool,
}

fn concat_u8_4(a: [u8; 4], b: [u8; 4]) -> [u8; 8] {
    [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]
}

fn build_pair_lut(pair_count: usize) -> [usize; 256] {
    let mut lut = [0usize; 256];
    let last_pair = (pair_count - 1) as f32;
    for (byte, slot) in lut.iter_mut().enumerate() {
        *slot = (((byte as f32 / 255.0) * last_pair).round() as usize).min(pair_count - 1);
    }
    lut
}

fn precompute_color_table_pairs(rows: &[ColorTableRowColors]) -> (Vec<PrecomputedColorTablePair>, bool) {
    let pair_count = rows.len() / 2;
    let mut pairs = Vec::with_capacity(pair_count);
    let mut any_can_emit = false;
    for pair in 0..pair_count {
        let row_a = rows[pair * 2];
        let row_b = rows[pair * 2 + 1];
        let diffuse_a_u8 = encode_srgb_pixel(row_a.diffuse, 1.0);
        let diffuse_b_u8 = encode_srgb_pixel(row_b.diffuse, 1.0);
        let specular_a_u8 = encode_srgb_pixel(row_a.specular, row_a.anisotropy);
        let specular_b_u8 = encode_srgb_pixel(row_b.specular, row_b.anisotropy);
        let material_a_f32 = [
            row_a.metalness,
            row_a.roughness,
            row_a.gloss_strength,
            row_a.specular_strength,
        ];
        let material_b_f32 = [
            row_b.metalness,
            row_b.roughness,
            row_b.gloss_strength,
            row_b.specular_strength,
        ];
        let material_a_u8 = encode_unorm_pixel(material_a_f32);
        let material_b_u8 = encode_unorm_pixel(material_b_f32);
        let tile_a_u8 = encode_unorm_pixel([row_a.tile_index / 64.0, row_a.tile_alpha, 1.0, 1.0]);
        let tile_b_u8 = encode_unorm_pixel([row_b.tile_index / 64.0, row_b.tile_alpha, 1.0, 1.0]);
        let sheen_a_f32 = [row_a.sheen_rate, row_a.sheen_tint, row_a.sheen_aperture, 1.0];
        let sheen_b_f32 = [row_b.sheen_rate, row_b.sheen_tint, row_b.sheen_aperture, 1.0];
        let sheen_a_u8 = encode_unorm_pixel(sheen_a_f32);
        let sheen_b_u8 = encode_unorm_pixel(sheen_b_f32);
        let sphere_a_f32 = [row_a.sphere_index / 255.0, row_a.sphere_mask, 1.0, 1.0];
        let sphere_b_f32 = [row_b.sphere_index / 255.0, row_b.sphere_mask, 1.0, 1.0];
        let sphere_a_u8 = encode_unorm_pixel(sphere_a_f32);
        let sphere_b_u8 = encode_unorm_pixel(sphere_b_f32);
        let sphere_a_ab_f32 = [
            row_a.sphere_index / 255.0,
            row_a.sphere_mask,
            row_a.scroll_slot,
            1.0,
        ];
        let sphere_b_ab_f32 = [
            row_b.sphere_index / 255.0,
            row_b.sphere_mask,
            row_b.scroll_slot,
            1.0,
        ];
        let tile_matrix_a_u8 = encode_unorm_pixel(row_a.tile_matrix);
        let tile_matrix_b_u8 = encode_unorm_pixel(row_b.tile_matrix);
        let emissive_a_u8 = encode_srgb_pixel(row_a.emissive, 1.0);
        let emissive_b_u8 = encode_srgb_pixel(row_b.emissive, 1.0);
        let can_emit = row_a.emissive.iter().any(|&value| value > 0.001)
            || row_b.emissive.iter().any(|&value| value > 0.001);
        any_can_emit |= can_emit;

        pairs.push(PrecomputedColorTablePair {
            row_a,
            row_b,
            diffuse_a_u8,
            diffuse_b_u8,
            diffuse_ab_u8: concat_u8_4(diffuse_a_u8, diffuse_b_u8),
            diffuse_a_f32: [row_a.diffuse[0], row_a.diffuse[1], row_a.diffuse[2], 1.0],
            diffuse_b_f32: [row_b.diffuse[0], row_b.diffuse[1], row_b.diffuse[2], 1.0],
            specular_a_u8,
            specular_b_u8,
            specular_ab_u8: concat_u8_4(specular_a_u8, specular_b_u8),
            specular_a_f32: [
                row_a.specular[0],
                row_a.specular[1],
                row_a.specular[2],
                row_a.anisotropy,
            ],
            specular_b_f32: [
                row_b.specular[0],
                row_b.specular[1],
                row_b.specular[2],
                row_b.anisotropy,
            ],
            material_a_u8,
            material_b_u8,
            material_ab_u8: concat_u8_4(material_a_u8, material_b_u8),
            material_a_f32,
            material_b_f32,
            tile_a_rg: [tile_a_u8[0], tile_a_u8[1]],
            tile_b_rg: [tile_b_u8[0], tile_b_u8[1]],
            tile_a_u8,
            tile_b_u8,
            sheen_a_u8,
            sheen_b_u8,
            sheen_ab_u8: concat_u8_4(sheen_a_u8, sheen_b_u8),
            sheen_a_f32,
            sheen_b_f32,
            sphere_a_u8,
            sphere_b_u8,
            sphere_ab_u8: concat_u8_4(sphere_a_u8, sphere_b_u8),
            sphere_a_f32,
            sphere_b_f32,
            sphere_a_ab_f32,
            sphere_b_ab_f32,
            tile_matrix_a_u8,
            tile_matrix_b_u8,
            tile_matrix_ab_u8: concat_u8_4(tile_matrix_a_u8, tile_matrix_b_u8),
            emissive_a_u8,
            emissive_b_u8,
            emissive_ab_u8: concat_u8_4(emissive_a_u8, emissive_b_u8),
            emissive_a_f32: [row_a.emissive[0], row_a.emissive[1], row_a.emissive[2], 1.0],
            emissive_b_f32: [row_b.emissive[0], row_b.emissive[1], row_b.emissive[2], 1.0],
            can_emit,
        });
    }
    (pairs, any_can_emit)
}

/// Fast path for [`bake_weapon_color_table_textures`]: bakes only the `*_ab_*`
/// pair textures actually uploaded to the GPU, using precomputed per-pair row
/// values (zero per-pixel `powf`, zero unused blended buffers).
pub(crate) fn bake_color_table_ab_maps(
    rows: &[ColorTableRowColors],
    id_rgba: &[u8],
    bake_emissive: bool,
) -> Option<BakedColorTableAbMaps> {
    if rows.len() < 2 || rows.len() % 2 != 0 || id_rgba.len() % 4 != 0 {
        return None;
    }

    let pair_count = rows.len() / 2;
    let pixel_count = id_rgba.len() / 4;
    if pixel_count > MAX_COLOR_TABLE_BAKE_PIXELS {
        return None;
    }

    let pair_lut = build_pair_lut(pair_count);
    let (pairs, any_can_emit) = precompute_color_table_pairs(rows);
    let track_emissive = bake_emissive && any_can_emit;

    let mut diffuse_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut diffuse_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut specular_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut specular_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut material_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut material_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut tile_properties_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut sheen_properties_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut sheen_properties_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut sphere_properties_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut sphere_properties_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut tile_matrix_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut tile_matrix_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut emissive_ab_rgba = if track_emissive {
        Vec::with_capacity(pixel_count * 8)
    } else {
        Vec::new()
    };
    let mut emissive_ab_rgba_f32 = if track_emissive {
        Vec::with_capacity(pixel_count * 2)
    } else {
        Vec::new()
    };
    let mut has_emissive = false;

    for pixel in id_rgba.chunks_exact(4) {
        let pair = &pairs[pair_lut[pixel[0] as usize]];
        let source_blend_u8 = pixel[1];

        diffuse_ab_rgba.extend_from_slice(&pair.diffuse_ab_u8);
        diffuse_ab_rgba_f32.push(pair.diffuse_a_f32);
        diffuse_ab_rgba_f32.push(pair.diffuse_b_f32);

        specular_ab_rgba.extend_from_slice(&pair.specular_ab_u8);
        specular_ab_rgba_f32.push(pair.specular_a_f32);
        specular_ab_rgba_f32.push(pair.specular_b_f32);

        material_ab_rgba.extend_from_slice(&pair.material_ab_u8);
        material_ab_rgba_f32.push(pair.material_a_f32);
        material_ab_rgba_f32.push(pair.material_b_f32);

        tile_properties_ab_rgba.extend_from_slice(&[
            pair.tile_a_rg[0],
            pair.tile_a_rg[1],
            source_blend_u8,
            255,
            pair.tile_b_rg[0],
            pair.tile_b_rg[1],
            source_blend_u8,
            255,
        ]);

        sheen_properties_ab_rgba.extend_from_slice(&pair.sheen_ab_u8);
        sheen_properties_ab_rgba_f32.push(pair.sheen_a_f32);
        sheen_properties_ab_rgba_f32.push(pair.sheen_b_f32);

        sphere_properties_ab_rgba.extend_from_slice(&pair.sphere_ab_u8);
        sphere_properties_ab_rgba_f32.push(pair.sphere_a_ab_f32);
        sphere_properties_ab_rgba_f32.push(pair.sphere_b_ab_f32);

        tile_matrix_ab_rgba.extend_from_slice(&pair.tile_matrix_ab_u8);
        tile_matrix_ab_rgba_f32.push(pair.row_a.tile_matrix);
        tile_matrix_ab_rgba_f32.push(pair.row_b.tile_matrix);

        if track_emissive {
            if !has_emissive && pair.can_emit {
                let blend = 1.0 - (source_blend_u8 as f32 / 255.0);
                let emissive = lerp_color(pair.row_a.emissive, pair.row_b.emissive, blend);
                if emissive.iter().any(|value| *value > 0.001) {
                    has_emissive = true;
                }
            }
            emissive_ab_rgba.extend_from_slice(&pair.emissive_ab_u8);
            emissive_ab_rgba_f32.push(pair.emissive_a_f32);
            emissive_ab_rgba_f32.push(pair.emissive_b_f32);
        }
    }

    Some(BakedColorTableAbMaps {
        diffuse_ab_rgba,
        diffuse_ab_rgba_f32,
        specular_ab_rgba,
        specular_ab_rgba_f32,
        material_ab_rgba,
        material_ab_rgba_f32,
        tile_properties_ab_rgba,
        sheen_properties_ab_rgba,
        sheen_properties_ab_rgba_f32,
        sphere_properties_ab_rgba,
        sphere_properties_ab_rgba_f32,
        tile_matrix_ab_rgba,
        tile_matrix_ab_rgba_f32,
        emissive_ab_rgba: has_emissive.then_some(emissive_ab_rgba),
        emissive_ab_rgba_f32: has_emissive.then_some(emissive_ab_rgba_f32),
    })
}

pub fn bake_color_table_maps(
    rows: &[ColorTableRowColors],
    id_rgba: &[u8],
) -> Option<BakedColorTableMaps> {
    if rows.len() < 2 || rows.len() % 2 != 0 || id_rgba.len() % 4 != 0 {
        return None;
    }

    let pair_count = rows.len() / 2;
    let pixel_count = id_rgba.len() / 4;
    if pixel_count > MAX_COLOR_TABLE_BAKE_PIXELS {
        return None;
    }

    let pair_lut = build_pair_lut(pair_count);
    let (pairs, any_can_emit) = precompute_color_table_pairs(rows);

    let mut diffuse_rgba = Vec::with_capacity(pixel_count * 4);
    let mut diffuse_rgba_f32 = Vec::with_capacity(pixel_count);
    let mut diffuse_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut diffuse_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut specular_rgba = Vec::with_capacity(pixel_count * 4);
    let mut specular_rgba_f32 = Vec::with_capacity(pixel_count);
    let mut specular_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut specular_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut material_rgba = Vec::with_capacity(pixel_count * 4);
    let mut material_rgba_f32 = Vec::with_capacity(pixel_count);
    let mut material_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut material_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut tile_properties_rgba = Vec::with_capacity(pixel_count * 4);
    let mut tile_properties_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut sheen_properties_rgba = Vec::with_capacity(pixel_count * 4);
    let mut sheen_properties_rgba_f32 = Vec::with_capacity(pixel_count);
    let mut sheen_properties_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut sheen_properties_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut sphere_properties_rgba = Vec::with_capacity(pixel_count * 4);
    let mut sphere_properties_rgba_f32 = Vec::with_capacity(pixel_count);
    let mut sphere_properties_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut sphere_properties_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut tile_matrix_rgba = Vec::with_capacity(pixel_count * 4);
    let mut tile_matrix_rgba_f32 = Vec::with_capacity(pixel_count);
    let mut tile_matrix_ab_rgba = Vec::with_capacity(pixel_count * 8);
    let mut tile_matrix_ab_rgba_f32 = Vec::with_capacity(pixel_count * 2);
    let mut emissive_rgba = if any_can_emit {
        Vec::with_capacity(pixel_count * 4)
    } else {
        Vec::new()
    };
    let mut emissive_rgba_f32 = if any_can_emit {
        Vec::with_capacity(pixel_count)
    } else {
        Vec::new()
    };
    let mut emissive_ab_rgba = if any_can_emit {
        Vec::with_capacity(pixel_count * 8)
    } else {
        Vec::new()
    };
    let mut emissive_ab_rgba_f32 = if any_can_emit {
        Vec::with_capacity(pixel_count * 2)
    } else {
        Vec::new()
    };
    let mut has_emissive = false;

    for pixel in id_rgba.chunks_exact(4) {
        let pair = &pairs[pair_lut[pixel[0] as usize]];
        let source_blend_u8 = pixel[1];

        diffuse_ab_rgba.extend_from_slice(&pair.diffuse_ab_u8);
        diffuse_ab_rgba_f32.push(pair.diffuse_a_f32);
        diffuse_ab_rgba_f32.push(pair.diffuse_b_f32);

        specular_ab_rgba.extend_from_slice(&pair.specular_ab_u8);
        specular_ab_rgba_f32.push(pair.specular_a_f32);
        specular_ab_rgba_f32.push(pair.specular_b_f32);

        material_ab_rgba.extend_from_slice(&pair.material_ab_u8);
        material_ab_rgba_f32.push(pair.material_a_f32);
        material_ab_rgba_f32.push(pair.material_b_f32);

        tile_properties_ab_rgba.extend_from_slice(&[
            pair.tile_a_rg[0],
            pair.tile_a_rg[1],
            source_blend_u8,
            255,
            pair.tile_b_rg[0],
            pair.tile_b_rg[1],
            source_blend_u8,
            255,
        ]);

        sheen_properties_ab_rgba.extend_from_slice(&pair.sheen_ab_u8);
        sheen_properties_ab_rgba_f32.push(pair.sheen_a_f32);
        sheen_properties_ab_rgba_f32.push(pair.sheen_b_f32);

        sphere_properties_ab_rgba.extend_from_slice(&pair.sphere_ab_u8);
        sphere_properties_ab_rgba_f32.push(pair.sphere_a_ab_f32);
        sphere_properties_ab_rgba_f32.push(pair.sphere_b_ab_f32);

        tile_matrix_ab_rgba.extend_from_slice(&pair.tile_matrix_ab_u8);
        tile_matrix_ab_rgba_f32.push(pair.row_a.tile_matrix);
        tile_matrix_ab_rgba_f32.push(pair.row_b.tile_matrix);

        if source_blend_u8 == 255 {
            diffuse_rgba.extend_from_slice(&pair.diffuse_a_u8);
            diffuse_rgba_f32.push(pair.diffuse_a_f32);
            specular_rgba.extend_from_slice(&pair.specular_a_u8);
            specular_rgba_f32.push(pair.specular_a_f32);
            material_rgba.extend_from_slice(&pair.material_a_u8);
            material_rgba_f32.push(pair.material_a_f32);
            tile_properties_rgba.extend_from_slice(&pair.tile_a_u8);
            sheen_properties_rgba.extend_from_slice(&pair.sheen_a_u8);
            sheen_properties_rgba_f32.push(pair.sheen_a_f32);
            sphere_properties_rgba.extend_from_slice(&pair.sphere_a_u8);
            sphere_properties_rgba_f32.push(pair.sphere_a_f32);
            tile_matrix_rgba.extend_from_slice(&pair.tile_matrix_a_u8);
            tile_matrix_rgba_f32.push(pair.row_a.tile_matrix);
            if any_can_emit {
                if !has_emissive && pair.row_a.emissive.iter().any(|&value| value > 0.001) {
                    has_emissive = true;
                }
                emissive_rgba.extend_from_slice(&pair.emissive_a_u8);
                emissive_rgba_f32.push(pair.emissive_a_f32);
                emissive_ab_rgba.extend_from_slice(&pair.emissive_ab_u8);
                emissive_ab_rgba_f32.push(pair.emissive_a_f32);
                emissive_ab_rgba_f32.push(pair.emissive_b_f32);
            }
        } else if source_blend_u8 == 0 {
            diffuse_rgba.extend_from_slice(&pair.diffuse_b_u8);
            diffuse_rgba_f32.push(pair.diffuse_b_f32);
            specular_rgba.extend_from_slice(&pair.specular_b_u8);
            specular_rgba_f32.push(pair.specular_b_f32);
            material_rgba.extend_from_slice(&pair.material_b_u8);
            material_rgba_f32.push(pair.material_b_f32);
            tile_properties_rgba.extend_from_slice(&pair.tile_b_u8);
            sheen_properties_rgba.extend_from_slice(&pair.sheen_b_u8);
            sheen_properties_rgba_f32.push(pair.sheen_b_f32);
            sphere_properties_rgba.extend_from_slice(&pair.sphere_b_u8);
            sphere_properties_rgba_f32.push(pair.sphere_b_f32);
            tile_matrix_rgba.extend_from_slice(&pair.tile_matrix_b_u8);
            tile_matrix_rgba_f32.push(pair.row_b.tile_matrix);
            if any_can_emit {
                if !has_emissive && pair.row_b.emissive.iter().any(|&value| value > 0.001) {
                    has_emissive = true;
                }
                emissive_rgba.extend_from_slice(&pair.emissive_b_u8);
                emissive_rgba_f32.push(pair.emissive_b_f32);
                emissive_ab_rgba.extend_from_slice(&pair.emissive_ab_u8);
                emissive_ab_rgba_f32.push(pair.emissive_a_f32);
                emissive_ab_rgba_f32.push(pair.emissive_b_f32);
            }
        } else {
            let source_blend = source_blend_u8 as f32 / 255.0;
            // Installed character/legacy DXBC samples the even row at A and the
            // odd row at B, then uses `1 - index.G` as the A-to-B interpolation
            // factor.
            let blend = 1.0 - source_blend;
            let row_a = pair.row_a;
            let row_b = pair.row_b;

            let diffuse = lerp_color(row_a.diffuse, row_b.diffuse, blend);
            let specular = lerp_color(row_a.specular, row_b.specular, blend);
            let metalness = lerp_value(row_a.metalness, row_b.metalness, blend);
            let roughness = lerp_value(row_a.roughness, row_b.roughness, blend);
            let gloss_strength = lerp_value(row_a.gloss_strength, row_b.gloss_strength, blend);
            let specular_strength =
                lerp_value(row_a.specular_strength, row_b.specular_strength, blend);
            let anisotropy = lerp_value(row_a.anisotropy, row_b.anisotropy, blend);
            let tile_index = lerp_value(row_a.tile_index, row_b.tile_index, blend);
            let tile_alpha = lerp_value(row_a.tile_alpha, row_b.tile_alpha, blend);
            let sheen_rate = lerp_value(row_a.sheen_rate, row_b.sheen_rate, blend);
            let sheen_tint = lerp_value(row_a.sheen_tint, row_b.sheen_tint, blend);
            let sheen_aperture = lerp_value(row_a.sheen_aperture, row_b.sheen_aperture, blend);
            let sphere_index = lerp_value(row_a.sphere_index, row_b.sphere_index, blend);
            let sphere_mask = lerp_value(row_a.sphere_mask, row_b.sphere_mask, blend);
            let tile_matrix = lerp_color4(row_a.tile_matrix, row_b.tile_matrix, blend);

            push_srgb_pixel(&mut diffuse_rgba, diffuse, 1.0);
            diffuse_rgba_f32.push([diffuse[0], diffuse[1], diffuse[2], 1.0]);
            push_srgb_pixel(&mut specular_rgba, specular, anisotropy);
            specular_rgba_f32.push([specular[0], specular[1], specular[2], anisotropy]);
            let material = [metalness, roughness, gloss_strength, specular_strength];
            push_unorm_pixel(&mut material_rgba, material);
            material_rgba_f32.push(material);
            push_unorm_pixel(
                &mut tile_properties_rgba,
                [tile_index / 64.0, tile_alpha, 1.0, 1.0],
            );
            let sheen_properties = [sheen_rate, sheen_tint, sheen_aperture, 1.0];
            sheen_properties_rgba_f32.push(sheen_properties);
            push_unorm_pixel(&mut sheen_properties_rgba, sheen_properties);
            let sphere_properties = [sphere_index / 255.0, sphere_mask, 1.0, 1.0];
            sphere_properties_rgba_f32.push(sphere_properties);
            push_unorm_pixel(&mut sphere_properties_rgba, sphere_properties);
            tile_matrix_rgba_f32.push(tile_matrix);
            push_unorm_pixel(&mut tile_matrix_rgba, tile_matrix);

            if any_can_emit {
                let emissive = lerp_color(row_a.emissive, row_b.emissive, blend);
                if !has_emissive && emissive.iter().any(|value| *value > 0.001) {
                    has_emissive = true;
                }
                push_srgb_pixel(&mut emissive_rgba, emissive, 1.0);
                emissive_rgba_f32.push([emissive[0], emissive[1], emissive[2], 1.0]);
                emissive_ab_rgba.extend_from_slice(&pair.emissive_ab_u8);
                emissive_ab_rgba_f32.push(pair.emissive_a_f32);
                emissive_ab_rgba_f32.push(pair.emissive_b_f32);
            }
        }
    }

    Some(BakedColorTableMaps {
        diffuse_rgba,
        diffuse_rgba_f32,
        diffuse_ab_rgba,
        diffuse_ab_rgba_f32,
        specular_rgba,
        specular_rgba_f32,
        specular_ab_rgba,
        specular_ab_rgba_f32,
        material_rgba,
        material_rgba_f32,
        material_ab_rgba,
        material_ab_rgba_f32,
        tile_properties_rgba,
        tile_properties_ab_rgba,
        sheen_properties_rgba,
        sheen_properties_rgba_f32,
        sheen_properties_ab_rgba,
        sheen_properties_ab_rgba_f32,
        sphere_properties_rgba,
        sphere_properties_rgba_f32,
        sphere_properties_ab_rgba,
        sphere_properties_ab_rgba_f32,
        tile_matrix_rgba,
        tile_matrix_rgba_f32,
        tile_matrix_ab_rgba,
        tile_matrix_ab_rgba_f32,
        emissive_rgba: has_emissive.then_some(emissive_rgba),
        emissive_rgba_f32: has_emissive.then_some(emissive_rgba_f32),
        emissive_ab_rgba: has_emissive.then_some(emissive_ab_rgba),
        emissive_ab_rgba_f32: has_emissive.then_some(emissive_ab_rgba_f32),
    })
}

fn lerp_color(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

fn lerp_value(a: f32, b: f32, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    a + (b - a) * t
}

fn lerp_color4(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ]
}

#[inline]
fn encode_srgb_pixel(linear: [f32; 3], alpha: f32) -> [u8; 4] {
    [
        linear_to_srgb_u8(linear[0]),
        linear_to_srgb_u8(linear[1]),
        linear_to_srgb_u8(linear[2]),
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[inline]
fn encode_unorm_pixel(linear: [f32; 4]) -> [u8; 4] {
    [
        (linear[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (linear[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (linear[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (linear[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

#[inline]
fn push_srgb_pixel(rgba: &mut Vec<u8>, linear: [f32; 3], alpha: f32) {
    rgba.extend_from_slice(&encode_srgb_pixel(linear, alpha));
}

#[inline]
fn push_unorm_pixel(rgba: &mut Vec<u8>, linear: [f32; 4]) {
    rgba.extend_from_slice(&encode_unorm_pixel(linear));
}

fn linear_to_srgb(value: f32) -> f32 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

/// Exact lookup table for linear-to-sRGB u8 conversion on `(0.003_130_8, 1.0)`.
///
/// Indexing by the top 16 bits of IEEE-754 `f32` partitions `(0.003_130_8, 1.0)`
/// into 1076 bins where `255 * linear_to_srgb(x)` spans at most 0.66 across any
/// single bin. Thus every `f32` in bin `i` maps to either `bin_lo[i]` or
/// `bin_lo[i] + 1`, resolved by a single integer comparison against the exact
/// rounding threshold bit pattern in `thresholds[lo]`. Zero `powf` calls per
/// pixel and 0-LSB error across the full `f32` domain.
struct LinearToSrgbU8Lut {
    bin_lo: [u8; Self::BIN_COUNT],
    thresholds: [u32; 256],
}

impl LinearToSrgbU8Lut {
    const MIN_POW_BITS: u32 = 0x3b4d_2534; // 0.003_130_8f32.to_bits()
    const ONE_BITS: u32 = 0x3f80_0000; // 1.0f32.to_bits()
    const BASE_BIN: u32 = Self::MIN_POW_BITS >> 16;
    const BIN_COUNT: usize = ((Self::ONE_BITS >> 16) - Self::BASE_BIN + 1) as usize;

    fn reference_u8(value: f32) -> u8 {
        (linear_to_srgb(value).clamp(0.0, 1.0) * 255.0).round() as u8
    }

    fn build() -> Self {
        let mut thresholds = [u32::MAX; 256];
        let mut lo_bits = 0u32;
        for (k, slot) in thresholds.iter_mut().enumerate().take(255) {
            let target = (k + 1) as u8;
            let s = (k as f32 + 0.5) / 255.0;
            let approx = if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            };
            let mut bits = approx.to_bits().clamp(lo_bits, Self::ONE_BITS);
            while bits > lo_bits && Self::reference_u8(f32::from_bits(bits - 1)) >= target {
                bits -= 1;
            }
            while bits < Self::ONE_BITS && Self::reference_u8(f32::from_bits(bits)) < target {
                bits += 1;
            }
            *slot = bits;
            lo_bits = bits;
        }

        let mut bin_lo = [0u8; Self::BIN_COUNT];
        let mut cur = 0u8;
        for (i, slot) in bin_lo.iter_mut().enumerate() {
            let bin_start = ((Self::BASE_BIN + i as u32) << 16).max(Self::MIN_POW_BITS);
            while cur < 255 && bin_start >= thresholds[cur as usize] {
                cur += 1;
            }
            *slot = cur;
        }

        Self { bin_lo, thresholds }
    }

    #[inline]
    fn get() -> &'static Self {
        static LUT: std::sync::OnceLock<LinearToSrgbU8Lut> = std::sync::OnceLock::new();
        LUT.get_or_init(Self::build)
    }
}

/// Bit-exact fast linear `[0, 1]` to sRGB `u8` encoder matching
/// `(linear_to_srgb(value).clamp(0.0, 1.0) * 255.0).round() as u8` with 0 LSB
/// error and zero per-pixel `powf` calls.
#[inline]
pub(crate) fn linear_to_srgb_u8(value: f32) -> u8 {
    if !(value > 0.0) {
        return 0;
    }
    if value >= 1.0 {
        return 255;
    }
    if value <= 0.003_130_8 {
        return ((value * 12.92) * 255.0).round() as u8;
    }
    let lut = LinearToSrgbU8Lut::get();
    let bits = value.to_bits();
    let idx = ((bits >> 16) - LinearToSrgbU8Lut::BASE_BIN) as usize;
    let lo = lut.bin_lo[idx];
    lo + u8::from(bits >= lut.thresholds[lo as usize])
}

pub fn is_weapon_equip_slot_category(category: u32) -> bool {
    // 1/2 are main/off hand. 13 and 14 cover two-handed and dual-wield
    // main-hand categories in current game data.
    matches!(category, 1 | 2 | 13 | 14)
}

/// 武器 body 的 IMC 路径（VfxId 所在）。文件名与 body 同名（`b####.imc`，
/// xivModdingFramework `Imc.GetImcPath`：武器用 secondaryId）。
pub fn weapon_body_imc_path(model_id: u16, body_id: u16) -> String {
    format!("chara/weapon/w{model_id:04}/obj/body/b{body_id:04}/b{body_id:04}.imc")
}

/// IMC supplying material, mask and VFX for a weapon body, including paired offhands.
pub fn weapon_imc_path(model_id: u16, body_id: u16) -> String {
    // xivModdingFramework ImcSharingWeaponTypes / GetWeaponType and
    // VFXEditor ItemRowWeapon: these offhands share the mainhand IMC, while
    // their AVFX and MDL bind points remain in the offhand resource directory.
    let imc_model_id = match model_id {
        351..=400 | 1651..=1700 | 1851..=1900 | 2651..=2700 | 3051..=3100 | 3151..=3200 => {
            model_id - 50
        }
        _ => model_id,
    };
    weapon_body_imc_path(imc_model_id, body_id)
}

/// 武器 body avfx 路径候选（`vw####`，含短数字填充探测），按优先级排序。
pub fn weapon_vfx_avfx_candidate_paths(
    model_id: u16,
    body_id: u16,
    vfx_id: u8,
) -> Vec<(String, String)> {
    let base = format!("chara/weapon/w{model_id:04}/obj/body/b{body_id:04}/vfx/eff/vw");
    let mut digit_forms = Vec::new();
    for digits in [
        format!("{vfx_id:04}"),
        format!("{vfx_id:03}"),
        format!("{vfx_id:02}"),
        vfx_id.to_string(),
    ] {
        if !digit_forms.contains(&digits) {
            digit_forms.push(digits);
        }
    }
    digit_forms
        .into_iter()
        .map(|digits| (format!("vw{digits}"), format!("{base}{digits}.avfx")))
        .collect()
}

/// 候选模型路径里的 body id（按候选顺序去重）。
pub fn weapon_body_ids(model: PackedModelId) -> Vec<u16> {
    let mut body_ids = Vec::new();
    for path in weapon_model_candidate_paths(model) {
        if let Some(body_id) = path
            .split("/obj/body/b")
            .nth(1)
            .and_then(|rest| rest.get(..4))
            .and_then(|digits| digits.parse().ok())
        {
            if !body_ids.contains(&body_id) {
                body_ids.push(body_id);
            }
        }
    }
    body_ids
}

pub fn weapon_model_candidate_paths(model: PackedModelId) -> Vec<String> {
    if model.model_id == 0 {
        return Vec::new();
    }

    let mut body_ids = Vec::new();
    for body_id in [model.body_id, model.variant_id, 1, 101, 201] {
        if body_id != 0 && !body_ids.contains(&body_id) {
            body_ids.push(body_id);
        }
    }

    let mut candidates = body_ids
        .into_iter()
        .map(|body_id| {
            format!(
                "chara/weapon/w{model_id:04}/obj/body/b{body_id:04}/model/w{model_id:04}b{body_id:04}.mdl",
                model_id = model.model_id,
            )
        })
        .collect::<Vec<_>>();
    if is_equipment_style_glove_model(model) {
        push_unique_path(
            &mut candidates,
            format!(
                "chara/equipment/e{set_id:04}/model/c0101e{set_id:04}_glv.mdl",
                set_id = model.model_id,
            ),
        );
    }
    candidates
}

pub fn is_equipment_style_glove_model(model: PackedModelId) -> bool {
    model.model_id >= 8_000 && model.body_id != 0 && model.variant_id == 0
}

/// When an IMC entry exists, try its version across the material roots before
/// the unversioned and v0001 defaults. A raw material ID of zero is meaningful.
pub(crate) fn imc_material_candidates(
    roots: &[String],
    file: &str,
    version: u16,
) -> Vec<String> {
    let mut candidates = Vec::new();
    for root in roots {
        push_unique_path(&mut candidates, format!("{root}/v{version:04}/{file}"));
    }
    for root in roots {
        push_unique_path(&mut candidates, format!("{root}/{file}"));
        push_unique_path(&mut candidates, format!("{root}/v0001/{file}"));
    }
    candidates
}

pub fn weapon_material_candidate_paths(
    model: PackedModelId,
    model_path: &str,
    material_name: &str,
    material_version: Option<u16>,
) -> Vec<String> {
    let mut candidates = Vec::new();
    let normalized_name = normalize_resource_path(material_name);
    if normalized_name.is_empty() {
        return candidates;
    }

    if normalized_name.starts_with("chara/")
        || normalized_name.starts_with("bgcommon/")
        || normalized_name.starts_with("bg/")
        || normalized_name.starts_with("common/")
    {
        push_unique_path(&mut candidates, normalized_name);
        return candidates;
    }

    let normalized_model_path = normalize_resource_path(model_path);
    let Some((object_root, _)) = normalized_model_path.split_once("/model/") else {
        return candidates;
    };
    let material_root = format!("{object_root}/material");

    let material_file = normalized_name
        .rsplit('/')
        .next()
        .unwrap_or(normalized_name.as_str());
    if let Some((race_id, body_id)) = human_body_ids_from_material_file(material_file) {
        let skin_root = format!("chara/human/c{race_id:04}/obj/body/b{body_id:04}/material");
        push_unique_path(&mut candidates, format!("{skin_root}/v0001/{material_file}"));
        push_unique_path(&mut candidates, format!("{skin_root}/{material_file}"));
        return candidates;
    }

    if normalized_name.starts_with("v") {
        push_unique_path(
            &mut candidates,
            format!("{material_root}/{normalized_name}"),
        );
    }

    let mut material_roots = vec![material_root];
    if let Some((material_model_id, material_body_id)) =
        weapon_ids_from_material_file(material_file)
    {
        push_unique_path(
            &mut material_roots,
            format!(
                "chara/weapon/w{material_model_id:04}/obj/body/b{material_body_id:04}/material"
            ),
        );
    }

    if let Some(version) = material_version {
        // The filename identifies the material owner for shared models.
        material_roots.reverse();
        candidates.extend(crate::assets::model::imc_material_candidates(&material_roots, material_file, version));
        return candidates;
    }

    let mut versions = Vec::new();
    for version in [model.variant_id, model.body_id, 1, 101, 201] {
        if version != 0 && !versions.contains(&version) {
            versions.push(version);
        }
    }

    for material_root in material_roots {
        for version in &versions {
            push_unique_path(
                &mut candidates,
                format!("{material_root}/v{version:04}/{material_file}"),
            );
        }
        push_unique_path(&mut candidates, format!("{material_root}/{material_file}"));
    }
    candidates
}

fn weapon_ids_from_material_file(material_file: &str) -> Option<(u16, u16)> {
    let tail = material_file.strip_prefix("mt_w")?;
    let (model_id, tail) = tail.split_at_checked(4)?;
    let tail = tail.strip_prefix('b')?;
    let (body_id, _) = tail.split_at_checked(4)?;
    Some((model_id.parse().ok()?, body_id.parse().ok()?))
}

pub(crate) fn human_body_ids_from_material_file(material_file: &str) -> Option<(u16, u16)> {
    let tail = material_file.strip_prefix("mt_c")?;
    let (race_id, tail) = tail.split_at_checked(4)?;
    let tail = tail.strip_prefix('b')?;
    let (body_id, _) = tail.split_at_checked(4)?;
    Some((race_id.parse().ok()?, body_id.parse().ok()?))
}

/// 装备模型路径的兜底 race code（中原人男，种族骨变形树的树根）。
///
/// 完整 race code 表（依据 xivModdingFramework `XivRace` 枚举）：0101/0201
/// 中原人男/女，0301/0401 高地人男/女，0501/0601 精灵男/女，0701/0801 猫魅
/// 男/女，0901/1001 鲁加男/女，1101/1201 拉拉菲尔男/女，1301/1401 敖龙男/女，
/// 1501/1601 硌狮男/女，1701/1801 维埃拉男/女。
pub const EQUIPMENT_MODEL_FALLBACK_RACE_ID: u16 = 101;

/// 装备模型的种族候选链：自身 + 种族骨变形树（`chara/xls/boneDeformer/human.pbd`）
/// 祖先，按由近及远排序，树根 c0101 收尾。
///
/// 游戏语义：某族对某（套装, 槽位）没有自有模型时（EQDP `HasModel=0`，真实
/// 数据验证与 sqpack 文件存在性一一对应），游戏沿骨变形树向上取最近一个有
/// 模型的祖先族文件，再按 PBD 变形链烘焙到角色体型（Meddle
/// `PbdFile.GetDeformers(from, to)` 只能沿祖先链走；运行态每个槽位的变形源族
/// 由游戏挂在模型上的 `DeformerStruct{DeformerId}` 给出）。加载方按 EQDP 的槽位模型位过滤此链；
/// 只有缺少对应表数据时才直接探测候选 MDL。
///
/// 链取自真实 `human.pbd`（CN 客户端探测）：女系各族（含高地女）→ 中原女
/// c0201 → c0101；拉拉女 → 拉拉男 c1101 → c0101；硌狮男 → 鲁加男 c0901 →
/// c0101；其余男系各族直连 c0101。未知/NPC race code 退化为 [自身, c0101]。
pub fn equipment_model_race_candidates(race_id: u16) -> Vec<u16> {
    let chain: &[u16] = match race_id {
        // 女系（高地女/精灵女/猫魅女/鲁加女/敖龙女/硌狮女/维埃拉女）→ 中原女。
        401 | 601 | 801 | 1001 | 1401 | 1601 | 1801 => &[race_id, 201, 101],
        // 拉拉女 → 拉拉男；硌狮男 → 鲁加男。
        1201 => &[1201, 1101, 101],
        1501 => &[1501, 901, 101],
        // 中原女 → 中原男；其余男系直连树根。
        201 => &[201, 101],
        _ => &[race_id, 101],
    };
    let mut race_ids = Vec::new();
    for &candidate in chain {
        if candidate != 0 && !race_ids.contains(&candidate) {
            race_ids.push(candidate);
        }
    }
    race_ids
}

/// 装备 Item Model{Main/Sub} raw u64 的解码结果。
///
/// 依据 xivModdingFramework `Gear.GetUnCachedGearList`：raw 按 4 个 u16 段读取，
/// 第三段（quad[2]）非 0 时是武器，为 0 时是装备；装备的套装 id（e####/a####）
/// 在第一段，IMC 子集 id（材质版本 v#### 的首选猜测）在第二段。与武器的
/// (model_id, body_id, variant_id) 三段语义不同，因此不复用 [`PackedModelId`]。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackedEquipmentModelId {
    pub raw: u64,
    pub set_id: u16,
    pub variant_id: u16,
}

impl PackedEquipmentModelId {
    pub fn from_raw(raw: u64) -> Self {
        Self {
            raw,
            set_id: (raw & 0xffff) as u16,
            variant_id: ((raw >> 16) & 0xffff) as u16,
        }
    }
}

/// 有 3D 模型的装备槽位：模型/材质文件名中的槽位缩写与路径根类型。
///
/// 依据 xivModdingFramework `Mdl.SlotAbbreviationDictionary` 与
/// `ItemType.GetItemRootFolder`：头/身/手/腿/脚在 `chara/equipment/e####` 下，
/// 饰品在 `chara/accessory/a####` 下。腰带（6）自 6.0 起没有模型；组合槽位
/// （15/16/18/20-23）覆盖多个槽位的模型，暂不支持；戒指不区分左右，统一用
/// 右戒缩写 rir（左戒 ril 只是同模型的另一引用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquipmentSlotInfo {
    pub abbreviation: &'static str,
    pub is_accessory: bool,
}

pub fn equipment_slot_info(category: u32) -> Option<EquipmentSlotInfo> {
    let (abbreviation, is_accessory) = match category {
        3 => ("met", false),
        4 => ("top", false),
        5 => ("glv", false),
        7 => ("dwn", false),
        8 => ("sho", false),
        9 => ("ear", true),
        10 => ("nek", true),
        11 => ("wrs", true),
        12 => ("rir", true),
        _ => return None,
    };
    Some(EquipmentSlotInfo {
        abbreviation,
        is_accessory,
    })
}

pub fn equipment_model_candidate_paths(
    model: PackedEquipmentModelId,
    slot: EquipmentSlotInfo,
    race_id: u16,
) -> Vec<String> {
    if model.set_id == 0 {
        return Vec::new();
    }

    // 候选 race 按种族骨变形树祖先链（[`equipment_model_race_candidates`]）：
    // 加载方按装备或配饰的 EQDP 槽位过滤候选，再读取命中的 MDL。
    let race_ids = equipment_model_race_candidates(race_id);

    let (root, type_prefix) = if slot.is_accessory {
        ("chara/accessory/a", 'a')
    } else {
        ("chara/equipment/e", 'e')
    };
    race_ids
        .into_iter()
        .map(|race_id| {
            format!(
                "{root}{set_id:04}/model/c{race_id:04}{type_prefix}{set_id:04}_{slot}.mdl",
                set_id = model.set_id,
                slot = slot.abbreviation,
            )
        })
        .collect()
}

pub fn equipment_material_candidate_paths(
    model: PackedEquipmentModelId,
    model_path: &str,
    material_name: &str,
) -> Vec<String> {
    equipment_material_candidate_paths_with_version(model, model_path, material_name, None)
}

/// [`equipment_material_candidate_paths`] 的材质版本覆盖版：`version_override`
/// 提供时（着装装配从 IMC 条目解析的 MaterialSet）替代 variant 猜测作为首选
/// 版本目录；为 None 时与原行为一致。
pub fn equipment_material_candidate_paths_with_version(
    model: PackedEquipmentModelId,
    model_path: &str,
    material_name: &str,
    version_override: Option<u16>,
) -> Vec<String> {
    let mut candidates = Vec::new();
    let normalized_name = normalize_resource_path(material_name);
    if normalized_name.is_empty() {
        return candidates;
    }

    if normalized_name.starts_with("chara/")
        || normalized_name.starts_with("bgcommon/")
        || normalized_name.starts_with("bg/")
        || normalized_name.starts_with("common/")
    {
        push_unique_path(&mut candidates, normalized_name);
        return candidates;
    }

    let normalized_model_path = normalize_resource_path(model_path);
    let Some((object_root, _)) = normalized_model_path.split_once("/model/") else {
        return candidates;
    };
    let material_root = format!("{object_root}/material");

    let material_file = normalized_name
        .rsplit('/')
        .next()
        .unwrap_or(normalized_name.as_str());
    if let Some((race_id, body_id)) = human_body_ids_from_material_file(material_file) {
        let skin_root = format!("chara/human/c{race_id:04}/obj/body/b{body_id:04}/material");
        push_unique_path(&mut candidates, format!("{skin_root}/v0001/{material_file}"));
        push_unique_path(&mut candidates, format!("{skin_root}/{material_file}"));
        return candidates;
    }

    if normalized_name.starts_with("v") {
        push_unique_path(
            &mut candidates,
            format!("{material_root}/{normalized_name}"),
        );
    }

    let mut material_roots = vec![material_root];
    if let Some((is_accessory, set_id)) = equipment_ids_from_material_file(material_file) {
        let root = if is_accessory {
            "chara/accessory/a"
        } else {
            "chara/equipment/e"
        };
        push_unique_path(&mut material_roots, format!("{root}{set_id:04}/material"));
    }

    if let Some(version) = version_override {
        candidates.extend(imc_material_candidates(&material_roots, material_file, version));
        return candidates;
    }

    // 材质版本目录由 IMC 条目的 MaterialSet 决定；调用方未解析 IMC 时用物品的
    // IMC 子集 id（variant）作为首选，v0001 兜底，并保留无版本目录的形式。
    let mut versions = Vec::new();
    for version in [model.variant_id, 1] {
        if version != 0 && !versions.contains(&version) {
            versions.push(version);
        }
    }

    for material_root in material_roots {
        for version in &versions {
            push_unique_path(
                &mut candidates,
                format!("{material_root}/v{version:04}/{material_file}"),
            );
        }
        push_unique_path(&mut candidates, format!("{material_root}/{material_file}"));
    }
    candidates
}

/// 解析 `mt_c{race}{e|a}{set}_....mtrl` 形式的装备/饰品材质文件名，返回
/// （是否为饰品，set_id）。皮肤材质 `mt_c{race}b{body}_...` 由
/// [`human_body_ids_from_material_file`] 处理。
fn equipment_ids_from_material_file(material_file: &str) -> Option<(bool, u16)> {
    let tail = material_file.strip_prefix("mt_c")?;
    let (_, tail) = tail.split_at_checked(4)?;
    let is_accessory = match tail.chars().next() {
        Some('e') => false,
        Some('a') => true,
        _ => return None,
    };
    let (set_id, _) = tail.get(1..)?.split_at_checked(4)?;
    Some((is_accessory, set_id.parse().ok()?))
}

pub fn weapon_slot_label(category: u32) -> &'static str {
    match category {
        1 => "主手",
        2 => "副手",
        13 => "双手主手",
        14 => "双持主手",
        _ => "武器",
    }
}

pub fn calculate_model_bounds(meshes: &[ModelMesh]) -> ModelBounds {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut has_vertex = false;

    for mesh in meshes {
        for vertex in &mesh.vertices {
            has_vertex = true;
            for axis in 0..3 {
                min[axis] = min[axis].min(vertex.position[axis]);
                max[axis] = max[axis].max(vertex.position[axis]);
            }
        }
    }

    if !has_vertex {
        return ModelBounds::default();
    }

    let center = [
        (min[0] + max[0]) * 0.5,
        (min[1] + max[1]) * 0.5,
        (min[2] + max[2]) * 0.5,
    ];
    let mut radius = 0.0_f32;
    for mesh in meshes {
        for vertex in &mesh.vertices {
            let dx = vertex.position[0] - center[0];
            let dy = vertex.position[1] - center[1];
            let dz = vertex.position[2] - center[2];
            radius = radius.max((dx * dx + dy * dy + dz * dz).sqrt());
        }
    }

    ModelBounds {
        min,
        max,
        center,
        radius: radius.max(0.1),
    }
}

pub fn material_color(material_index: u16) -> [f32; 3] {
    const COLORS: [[f32; 3]; 8] = [
        [0.78, 0.72, 0.64],
        [0.56, 0.66, 0.78],
        [0.72, 0.58, 0.50],
        [0.62, 0.70, 0.54],
        [0.72, 0.60, 0.78],
        [0.50, 0.68, 0.70],
        [0.82, 0.68, 0.48],
        [0.66, 0.66, 0.66],
    ];
    COLORS[material_index as usize % COLORS.len()]
}

pub(crate) fn normalize_resource_path(path: &str) -> String {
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
mod color_table_bake_tests {
    use super::*;

    #[test]
    fn weapon_meshes_are_assigned_to_distinct_main_and_sub_components() {
        let mut primary = test_model_mesh(Some("normal"), 0);
        primary.path = "chara/weapon/w1801/obj/body/b0123/model/w1801b0123.mdl".to_string();
        let mut secondary = test_model_mesh(Some("normal"), 0);
        secondary.path = "chara/weapon/w1851/obj/body/b0123/model/w1851b0123.mdl".to_string();
        let model = LoadedModel {
            item_id: 45056,
            item_name: "聚餐之幻梦".to_string(),
            model_main: PackedModelId::from_raw(0x0000_0001_007B_0709),
            model_sub: Some(PackedModelId::from_raw(0x0000_0001_007B_073B)),
            stain_ids: [0, 0],
            load_diagnostics: Vec::new(),
            loaded_paths: Vec::new(),
            bounds: ModelBounds::default(),
            materials: Vec::new(),
            textures: Vec::new(),
            meshes: vec![primary, secondary],
        };

        assert_eq!(model.mesh_component_index(0), 0);
        assert_eq!(model.mesh_component_index(1), 1);
    }

    #[test]
    fn furniture_meshes_are_assigned_components_by_mdl_order() {
        let mesh = |path: &str| {
            let mut mesh = test_model_mesh(Some("normal"), 0);
            mesh.path = path.to_string();
            mesh
        };
        let model = LoadedModel {
            item_id: 19770,
            item_name: "测试家具".to_string(),
            model_main: PackedModelId::from_raw(42),
            model_sub: None,
            stain_ids: [0, 0],
            load_diagnostics: Vec::new(),
            loaded_paths: Vec::new(),
            bounds: ModelBounds::default(),
            materials: Vec::new(),
            textures: Vec::new(),
            meshes: vec![
                mesh("bgcommon/hou/indoor/general/002a/model/fun_b0_m0042_a.mdl"),
                mesh("bgcommon/hou/indoor/general/002a/model/fun_b0_m0042_a.mdl#part-1-submesh-0"),
                mesh("bgcommon/hou/indoor/general/002a/model/fun_b0_m0042_b.mdl"),
            ],
        };

        assert_eq!(model.mesh_component_index(0), 0);
        assert_eq!(model.mesh_component_index(1), 0);
        assert_eq!(model.mesh_component_index(2), 1);
    }

    #[test]
    fn mesh_draw_role_maps_mdl_categories_to_render_decisions() {
        assert_eq!(
            mesh_draw_role_for_category(Some("normal")),
            ModelMeshDrawRole::Normal
        );
        assert_eq!(
            mesh_draw_role_for_category(Some("glass")),
            ModelMeshDrawRole::Glass
        );
        assert_eq!(
            mesh_draw_role_for_category(Some("lightShaft")),
            ModelMeshDrawRole::LightShaft
        );
        assert_eq!(
            mesh_draw_role_for_category(Some("shadow")),
            ModelMeshDrawRole::ShadowOnly
        );
        assert_eq!(
            mesh_draw_role_for_category(Some("terrainShadow")),
            ModelMeshDrawRole::ShadowOnly
        );
        assert_eq!(
            mesh_draw_role_for_category(Some("verticalFog")),
            ModelMeshDrawRole::VerticalFog
        );
        assert_eq!(
            mesh_draw_role_for_category(Some("materialChange")),
            ModelMeshDrawRole::MaterialChange
        );
        assert_eq!(
            mesh_draw_role_for_category(Some("crestChange")),
            ModelMeshDrawRole::CrestChange
        );
        assert_eq!(mesh_draw_role_for_category(None), ModelMeshDrawRole::Normal);
    }

    #[test]
    fn prepared_material_maps_alpha_modes_and_draw_roles() {
        assert_eq!(
            test_prepared_render_pass(
                MaterialAlphaMode::Opaque,
                MaterialRenderMode::Opaque,
                ModelMeshDrawRole::Normal
            ),
            PreparedRenderPass::Opaque
        );
        assert_eq!(
            test_prepared_render_pass(
                MaterialAlphaMode::Mask,
                MaterialRenderMode::Opaque,
                ModelMeshDrawRole::Normal
            ),
            PreparedRenderPass::Cutout
        );
        assert_eq!(
            test_prepared_render_pass(
                MaterialAlphaMode::Blend,
                MaterialRenderMode::Transparent,
                ModelMeshDrawRole::Normal
            ),
            PreparedRenderPass::Transparent
        );
        assert_eq!(
            test_prepared_render_pass(
                MaterialAlphaMode::Glass,
                MaterialRenderMode::Glass,
                ModelMeshDrawRole::Normal
            ),
            PreparedRenderPass::Glass
        );
        assert_eq!(
            test_prepared_render_pass(
                MaterialAlphaMode::Opaque,
                MaterialRenderMode::Opaque,
                ModelMeshDrawRole::Glass
            ),
            PreparedRenderPass::Glass
        );
        assert_eq!(
            test_prepared_render_pass(
                MaterialAlphaMode::Opaque,
                MaterialRenderMode::Opaque,
                ModelMeshDrawRole::LightShaft
            ),
            PreparedRenderPass::AdditiveLightShaft
        );
        assert_eq!(
            test_prepared_render_pass(
                MaterialAlphaMode::Mask,
                MaterialRenderMode::Opaque,
                ModelMeshDrawRole::LightShaft
            ),
            PreparedRenderPass::AdditiveLightShaft
        );
        assert_eq!(
            test_prepared_render_pass(
                MaterialAlphaMode::Opaque,
                MaterialRenderMode::Opaque,
                ModelMeshDrawRole::CrestChange
            ),
            PreparedRenderPass::Transparent
        );
    }

    #[test]
    fn prepared_character_alpha_policy_uses_shader_family_inputs() {
        let mut material = test_material();
        material.shader_package_name = Some("characterglass.shpk".to_string());
        material.draw_depth_mode = MaterialDrawDepthMode::Dither;
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(prepared.render_pass, PreparedRenderPass::Glass);
        assert_eq!(
            prepared.alpha_policy.source,
            PreparedAlphaSource::NormalBlue
        );
        assert_eq!(
            prepared.alpha_policy.draw_depth_mode,
            MaterialDrawDepthMode::Dither
        );
        assert!(prepared.alpha_policy.lighting_enabled);

        material.shader_package_name = Some("charactertransparency.shpk".to_string());
        material.lighting_mode = MaterialLightingMode::Disabled;
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(prepared.render_pass, PreparedRenderPass::Transparent);
        assert_eq!(
            prepared.alpha_policy.source,
            PreparedAlphaSource::NormalBlue
        );
        assert!(!prepared.alpha_policy.lighting_enabled);

        material.shader_package_name = Some("characterstockings.shpk".to_string());
        material.alpha_mode = MaterialAlphaMode::Blend;
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(prepared.render_pass, PreparedRenderPass::Opaque);
        assert_eq!(prepared.alpha_policy.source, PreparedAlphaSource::Opaque);

        material.alpha_mode = MaterialAlphaMode::Mask;
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(prepared.render_pass, PreparedRenderPass::Opaque);
        assert!(prepared.unsupported_inputs.incomplete_shader_family_logic);

        material.shader_package_name = Some("charactertattoo.shpk".to_string());
        material.alpha_mode = MaterialAlphaMode::Blend;
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(prepared.render_pass, PreparedRenderPass::Transparent);
        assert_eq!(
            prepared.alpha_policy.source,
            PreparedAlphaSource::NormalAlpha
        );
        assert!(prepared.unsupported_inputs.runtime_option_color);
        assert!(prepared.unsupported_inputs.runtime_decal_color);
    }

    #[test]
    fn prepared_water_uses_material_transparency_and_primary_wave_binding() {
        let mut material = test_material();
        material.shader_package_name = Some("water.shpk".to_string());
        material.transparency = 0.4;
        material.water_wave_texture = Some(7);
        material.water_wave1_texture = Some(8);
        material.water_whitecap_texture = Some(9);

        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(prepared.render_pass, PreparedRenderPass::Transparent);
        assert_eq!(prepared.shader_family, MaterialShaderFamily::Water);
        assert_eq!(
            prepared.alpha_policy.source,
            PreparedAlphaSource::MaterialTransparency
        );
        assert_eq!(prepared.texture_bindings.water_wave, Some(7));
        assert_eq!(prepared.texture_bindings.water_wave1, Some(8));
        assert_eq!(prepared.texture_bindings.water_whitecap, Some(9));

        // Shallow fractions still blend when the authored maximum is fully opaque.
        material.transparency = 1.0;
        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal).render_pass,
            PreparedRenderPass::Transparent
        );
    }

    #[test]
    fn prepared_material_preserves_culling_and_missing_material_defaults() {
        let mut material = test_material();
        material.render_backfaces = false;
        material.shader_package_name = Some("character.shpk".to_string());

        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal),
            PreparedMaterial {
                render_pass: PreparedRenderPass::Opaque,
                shader_family: MaterialShaderFamily::Character,
                flow_mode: MaterialFlowMode::Standard,
                value_mode: MaterialValueMode::Single,
                value_mode_raw: None,
                sub_color_mode: MaterialSubColorMode::None,
                decal_color_mode: MaterialDecalColorMode::Off,
                decal_color_mode_raw: None,
                skin_value_mode: MaterialSkinValueMode::None,
                lightshaft_type: MaterialLightShaftType::None,
                lightshaft_type_raw: None,
                alpha_policy: PreparedMaterialAlphaPolicy::default(),
                texture_bindings: PreparedTextureBindings::default(),
                texture_sampling: PreparedTextureSamplingSet::default(),
                uv_sources: PreparedMaterialUvSources::default(),
                feature_flags: PreparedMaterialFeatureFlags {
                    uses_vertex_color: true,
                    ..PreparedMaterialFeatureFlags::default()
                },
                unsupported_inputs: PreparedMaterialUnsupportedInputs::default(),
                resource_availability: PreparedMaterialResourceAvailability::default(),
                runtime_fallbacks: PreparedMaterialRuntimeFallbacks::default(),
                runtime_input_requirements: PreparedMaterialRuntimeInputRequirements::default(),
                render_backfaces: false,
            }
        );
        assert_eq!(
            prepare_material_for_draw_role(None, ModelMeshDrawRole::Normal),
            PreparedMaterial {
                render_pass: PreparedRenderPass::Opaque,
                shader_family: MaterialShaderFamily::Unknown,
                flow_mode: MaterialFlowMode::Standard,
                value_mode: MaterialValueMode::Single,
                value_mode_raw: None,
                sub_color_mode: MaterialSubColorMode::None,
                decal_color_mode: MaterialDecalColorMode::Off,
                decal_color_mode_raw: None,
                skin_value_mode: MaterialSkinValueMode::None,
                lightshaft_type: MaterialLightShaftType::None,
                lightshaft_type_raw: None,
                alpha_policy: PreparedMaterialAlphaPolicy::default(),
                texture_bindings: PreparedTextureBindings::default(),
                texture_sampling: PreparedTextureSamplingSet::default(),
                uv_sources: PreparedMaterialUvSources::default(),
                feature_flags: PreparedMaterialFeatureFlags::default(),
                unsupported_inputs: PreparedMaterialUnsupportedInputs::default(),
                resource_availability: PreparedMaterialResourceAvailability::default(),
                runtime_fallbacks: PreparedMaterialRuntimeFallbacks::default(),
                runtime_input_requirements: PreparedMaterialRuntimeInputRequirements::default(),
                render_backfaces: true,
            }
        );
    }

    #[test]
    fn prepared_render_pass_reports_pipeline_class() {
        assert!(PreparedRenderPass::Opaque.uses_opaque_pipeline());
        assert!(!PreparedRenderPass::Cutout.uses_opaque_pipeline());
        assert!(PreparedRenderPass::Cutout.uses_cutout_pipeline());
        assert!(!PreparedRenderPass::Opaque.sorts_back_to_front());
        assert!(!PreparedRenderPass::Cutout.sorts_back_to_front());
        assert!(PreparedRenderPass::Transparent.uses_transparent_pipeline());
        assert!(!PreparedRenderPass::Glass.uses_transparent_pipeline());
        assert!(PreparedRenderPass::Glass.uses_glass_pipeline());
        assert!(PreparedRenderPass::Transparent.sorts_back_to_front());
        assert!(PreparedRenderPass::Glass.sorts_back_to_front());
        assert!(PreparedRenderPass::AdditiveLightShaft.uses_additive_pipeline());
        assert!(!PreparedRenderPass::AdditiveLightShaft.uses_opaque_pipeline());
        assert!(!PreparedRenderPass::AdditiveLightShaft.uses_cutout_pipeline());
        assert!(!PreparedRenderPass::AdditiveLightShaft.uses_transparent_pipeline());
        assert!(!PreparedRenderPass::AdditiveLightShaft.uses_glass_pipeline());
        assert!(!PreparedRenderPass::AdditiveLightShaft.sorts_back_to_front());
    }

    #[test]
    fn prepared_material_copies_texture_bindings() {
        let mut material = test_material();
        material.base_color_texture = Some(1);
        material.normal_texture = Some(2);
        material.mask_texture = Some(3);
        material.skin_diffuse_texture = Some(22);
        material.skin_normal_texture = Some(23);
        material.skin_mask_texture = Some(24);
        material.material_map_texture = Some(4);
        material.multi_map_texture = Some(5);
        material.specular_texture = Some(6);
        material.emissive_texture = Some(7);
        material.environment_texture = Some(21);
        material.material_properties_texture = Some(8);
        material.tile_properties_texture = Some(9);
        material.sheen_properties_texture = Some(10);
        material.sphere_properties_texture = Some(11);
        material.tile_matrix_texture = Some(12);
        material.index_texture = Some(13);
        material.texture_arrays.tile_normal = Some(14);
        material.texture_arrays.tile_orb = Some(15);
        material.texture_arrays.detail_diffuse = Some(16);
        material.texture_arrays.detail_normal = Some(17);
        material.water_wave_texture = Some(18);
        material.water_wave1_texture = Some(19);
        material.water_whitecap_texture = Some(20);

        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .texture_bindings,
            PreparedTextureBindings {
                base_color: Some(1),
                colorset_diffuse: None,
                secondary_base_color: None,
                normal: Some(2),
                secondary_normal: None,
                mask: Some(3),
                skin_diffuse: Some(22),
                skin_normal: Some(23),
                skin_mask: Some(24),
                material_map: Some(4),
                multi_map: Some(5),
                specular: Some(6),
                secondary_specular: None,
                emissive: Some(7),
                environment: Some(21),
                material_properties: Some(8),
                tile_properties: Some(9),
                sheen_properties: Some(10),
                sphere_properties: Some(11),
                tile_matrix: Some(12),
                index: Some(13),
                water_wave: Some(18),
                water_wave1: Some(19),
                water_whitecap: Some(20),
                tile_normal_array: Some(14),
                tile_orb_array: Some(15),
                detail_diffuse_array: Some(16),
                detail_normal_array: Some(17),
            }
        );
        assert_eq!(
            prepared_texture_bindings(None),
            PreparedTextureBindings::default()
        );
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(
            prepared.uv_sources.textures.base_color,
            PreparedUvSource::Uv0
        );
        assert_eq!(
            prepared.uv_sources.textures.skin_diffuse,
            PreparedUvSource::Uv2
        );
        assert_eq!(
            prepared.uv_sources.textures.skin_normal,
            PreparedUvSource::Uv2
        );
        assert_eq!(
            prepared.uv_sources.textures.skin_mask,
            PreparedUvSource::Uv2
        );
        assert!(prepared.unsupported_inputs.skin_sampler_composition);
    }

    #[test]
    fn prepared_material_reports_material_feature_flags() {
        let mut material = test_material();
        material.apply_vertex_color = true;
        material.has_color_dye_table = true;
        material.material_properties_texture = Some(8);
        material.tile_properties_texture = Some(9);
        material.multi_map_texture = Some(10);
        material.detail_id = 3.0;
        material.detail_color_uv_scale = [8.0, 4.0, 4.0, 4.0];
        material.uv_scroll = [-1.0, 2.0, 0.0, 0.0];
        material.toon_bands = 3;
        material.outline_width = 0.01;
        material.shader_package_name = Some("character.shpk".to_string());

        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .feature_flags,
            PreparedMaterialFeatureFlags {
                uses_vertex_color: true,
                uses_color_table: true,
                uses_tile: true,
                uses_detail: true,
                uses_scroll: false,
                uses_flow: false,
                uses_dye: true,
                uses_outline: true,
                uses_toon: true,
                uses_secondary_maps: false,
                uses_environment_map: false,
            }
        );

        material.toon_bands = 0;
        material.shader_package_name = Some("bg.shpk".to_string());
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .feature_flags
                .uses_outline
        );

        material = test_material();
        material.color_dye_table = Some(ModelColorDyeTable::Opaque);
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(prepared.feature_flags.uses_dye);
        assert!(!prepared.unsupported_inputs.dye_application);

        material.staining_application = Some(ModelStainingApplication {
            stain_ids: [1, 0],
            template_path: String::new(),
            report: StainingApplicationReport::default(),
            error: Some("opaque ColorDyeTable cannot be applied".to_string()),
        });
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .dye_application
        );

        material = test_material();
        material.shader_package_name = Some("characterScroll.shpk".to_string());
        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .feature_flags,
            PreparedMaterialFeatureFlags {
                uses_vertex_color: true,
                ..PreparedMaterialFeatureFlags::default()
            }
        );
        material.uv_scroll = [-1.0, 2.0, 0.0, 0.0];
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .feature_flags
                .uses_scroll
        );
        material = test_material();
        material.shader_package_name = Some("bguvscroll.shpk".to_string());
        material.base_color_texture = Some(1);
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .feature_flags
                .uses_scroll
        );
        material.uv_scroll = [-1.0, 2.0, 0.0, 0.0];
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .feature_flags
                .uses_scroll
        );
        material = test_material();
        material.shader_package_name = Some("lightshaft.shpk".to_string());
        material.lightshaft_tex_anim = [0.5, 0.0, 0.0, 0.0];
        material.secondary_base_color_texture = Some(1);
        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::LightShaft)
                .feature_flags,
            PreparedMaterialFeatureFlags {
                uses_secondary_maps: true,
                ..PreparedMaterialFeatureFlags::default()
            }
        );
        assert_eq!(
            prepare_material_for_draw_role(None, ModelMeshDrawRole::Normal).feature_flags,
            PreparedMaterialFeatureFlags::default()
        );
    }

    #[test]
    fn prepared_material_reports_unsupported_runtime_inputs() {
        let mut material = test_material();
        material.has_color_dye_table = true;
        material.index_texture = Some(4);
        material.tile_index = 3.0;
        material.multi_map_texture = Some(5);
        material.shader_package_name = Some("characterReflection.shpk".to_string());
        material.staining_application = Some(ModelStainingApplication {
            stain_ids: [1, 0],
            template_path: "chara/base_material/stainingtemplate_gud.stm".to_string(),
            report: StainingApplicationReport {
                rows_skipped_missing_template: 1,
                ..StainingApplicationReport::default()
            },
            error: None,
        });

        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::CrestChange)
                .unsupported_inputs,
            PreparedMaterialUnsupportedInputs {
                dye_application: true,
                runtime_color_table: true,
                decal_or_crest: true,
                runtime_material_change: false,
                runtime_option_color: false,
                runtime_decal_color: false,
                runtime_decal_texture: false,
                runtime_skin_color: false,
                runtime_skin_material: false,
                skin_sampler_composition: false,
                runtime_sub_color: false,
                tile_array: true,
                detail_array: true,
                detail_composition: false,
                incomplete_shader_family_logic: true,
                secondary_map_blend: false,
                environment_mapping: false,
                multi_map_interpretation: true,
                multi_color_composition: false,
                character_reflection: true,
                character_scroll_variant: false,
                glass_shader_parameters: false,
                ambient_occlusion_mask: false,
                ssao_mask: false,
                sheen_lighting: false,
                sphere_lighting: false,
                toon_lighting: false,
                lightshaft_clip: false,
                decal_color_mode: false,
                alpha_multi_values: false,
                alpha_shaping: false,
                vertex_color_composition: false,
                specular_color_mask_composition: false,
                outline_composition: false,
                legacy_specular_type: false,
                legacy_gloss_composition: false,
                tile_mip_bias_offset: false,
                vertex_movement_parameters: false,
            }
        );
        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::CrestChange)
                .runtime_input_requirements,
            PreparedMaterialRuntimeInputRequirements {
                on_render_material_output: true,
                gpu_color_table_texture: true,
                resolved_resource_handles: true,
                ..PreparedMaterialRuntimeInputRequirements::default()
            }
        );
        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::MaterialChange)
                .unsupported_inputs,
            PreparedMaterialUnsupportedInputs {
                dye_application: true,
                runtime_color_table: true,
                decal_or_crest: false,
                runtime_material_change: false,
                runtime_option_color: false,
                runtime_decal_color: false,
                runtime_decal_texture: false,
                runtime_skin_color: false,
                runtime_skin_material: false,
                skin_sampler_composition: false,
                runtime_sub_color: false,
                tile_array: true,
                detail_array: true,
                detail_composition: false,
                incomplete_shader_family_logic: true,
                secondary_map_blend: false,
                environment_mapping: false,
                multi_map_interpretation: true,
                multi_color_composition: false,
                character_reflection: true,
                character_scroll_variant: false,
                glass_shader_parameters: false,
                ambient_occlusion_mask: false,
                ssao_mask: false,
                sheen_lighting: false,
                sphere_lighting: false,
                toon_lighting: false,
                lightshaft_clip: false,
                decal_color_mode: false,
                alpha_multi_values: false,
                alpha_shaping: false,
                vertex_color_composition: false,
                specular_color_mask_composition: false,
                outline_composition: false,
                legacy_specular_type: false,
                legacy_gloss_composition: false,
                tile_mip_bias_offset: false,
                vertex_movement_parameters: false,
            }
        );

        material = test_material();
        material.shader_package_name = Some("charactertattoo.shpk".to_string());
        let tattoo = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(tattoo.unsupported_inputs.runtime_option_color);
        assert!(tattoo.unsupported_inputs.runtime_decal_color);
        assert!(!tattoo.unsupported_inputs.runtime_decal_texture);
        assert!(!tattoo.unsupported_inputs.decal_color_mode);
        assert!(!tattoo.unsupported_inputs.runtime_skin_material);
        assert_eq!(
            tattoo.runtime_input_requirements,
            PreparedMaterialRuntimeInputRequirements {
                character_instance_state: true,
                ..PreparedMaterialRuntimeInputRequirements::default()
            }
        );

        material.shader_package_name = Some("characterstockings.shpk".to_string());
        let stockings = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(!stockings.unsupported_inputs.runtime_option_color);
        assert!(!stockings.unsupported_inputs.runtime_decal_color);
        assert!(stockings.unsupported_inputs.runtime_skin_material);
        assert_eq!(
            stockings.runtime_input_requirements,
            PreparedMaterialRuntimeInputRequirements {
                on_render_material_output: true,
                resolved_resource_handles: true,
                ..PreparedMaterialRuntimeInputRequirements::default()
            }
        );

        material.shader_package_name = Some("skin.shpk".to_string());
        let skin = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(skin.shader_family, MaterialShaderFamily::Skin);
        assert!(skin.unsupported_inputs.runtime_skin_color);
        assert!(!skin.unsupported_inputs.runtime_decal_color);
        assert!(!skin.unsupported_inputs.runtime_decal_texture);
        assert!(!skin.unsupported_inputs.decal_color_mode);
        assert!(!skin.unsupported_inputs.runtime_skin_material);
        assert!(skin.unsupported_inputs.incomplete_shader_family_logic);
        assert_eq!(
            skin.runtime_input_requirements,
            PreparedMaterialRuntimeInputRequirements {
                character_instance_state: true,
                ..PreparedMaterialRuntimeInputRequirements::default()
            }
        );

        material.decal_color_mode = MaterialDecalColorMode::Alpha;
        material.decal_color_mode_raw = Some(0x5842_65DD);
        let skin_decal = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(skin_decal.decal_color_mode, MaterialDecalColorMode::Alpha);
        assert_eq!(skin_decal.decal_color_mode_raw, Some(0x5842_65DD));
        assert!(skin_decal.unsupported_inputs.runtime_decal_color);
        assert!(skin_decal.unsupported_inputs.runtime_decal_texture);
        assert!(skin_decal.unsupported_inputs.decal_color_mode);
        assert_eq!(
            skin_decal.runtime_input_requirements,
            PreparedMaterialRuntimeInputRequirements {
                character_instance_state: true,
                on_render_material_output: true,
                resolved_resource_handles: true,
                ..PreparedMaterialRuntimeInputRequirements::default()
            }
        );

        material.shader_package_name = Some("crystal.shpk".to_string());
        material.environment_texture = Some(9);
        let crystal = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(crystal.shader_family, MaterialShaderFamily::Crystal);
        assert!(crystal.feature_flags.uses_environment_map);
        assert!(crystal.unsupported_inputs.environment_mapping);
        assert!(crystal.unsupported_inputs.incomplete_shader_family_logic);

        material = test_material();
        material.shader_package_name = Some("character.shpk".to_string());
        material.sub_color_mode = MaterialSubColorMode::Face;
        let sub_color = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(sub_color.sub_color_mode, MaterialSubColorMode::Face);
        assert!(sub_color.unsupported_inputs.runtime_sub_color);

        material.sub_color_mode = MaterialSubColorMode::None;
        material.shader_package_name = Some("characterocclusion.shpk".to_string());
        let occlusion = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(occlusion.unsupported_inputs.runtime_sub_color);

        material.shader_package_name = Some("characterreflection.shpk".to_string());
        let reflection = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(reflection.unsupported_inputs.character_reflection);
        assert!(reflection.unsupported_inputs.incomplete_shader_family_logic);

        material.shader_package_name = Some("characterglass.shpk".to_string());
        let glass = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(glass.unsupported_inputs.glass_shader_parameters);
        assert!(glass.unsupported_inputs.incomplete_shader_family_logic);

        material.shader_package_name = Some("characterscroll.shpk".to_string());
        let scroll = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(scroll.unsupported_inputs.character_scroll_variant);
        assert!(scroll.unsupported_inputs.incomplete_shader_family_logic);

        material.shader_package_name = Some("lightshaft.shpk".to_string());
        material.lightshaft_type = MaterialLightShaftType::Type1;
        material.lightshaft_type_raw = Some(0xC601_7195);
        material.lightshaft_angle_clip = 0.4;
        material.lightshaft_near_clip = 1.25;
        let lightshaft =
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::LightShaft);
        assert_eq!(lightshaft.lightshaft_type, MaterialLightShaftType::Type1);
        assert_eq!(lightshaft.lightshaft_type_raw, Some(0xC601_7195));
        assert!(!lightshaft.unsupported_inputs.lightshaft_clip);
        assert!(lightshaft.unsupported_inputs.incomplete_shader_family_logic);

        material.ambient_occlusion_mask = Some(0.5);
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .ambient_occlusion_mask
        );

        material.ssao_mask = 0.9;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .ssao_mask
        );

        material.shader_package_name = Some("character.shpk".to_string());
        material.toon_index = 3.0;
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .toon_lighting
        );
        material.toon_index = 0.0;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .toon_lighting
        );
        material.shader_package_name = Some("bg.shpk".to_string());
        material.toon_index = 3.0;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .toon_lighting
        );

        assert_eq!(
            prepare_material_for_draw_role(None, ModelMeshDrawRole::Normal).unsupported_inputs,
            PreparedMaterialUnsupportedInputs::default()
        );
    }

    #[test]
    fn prepared_material_reports_latent_legacy_constant_inputs() {
        let mut material = test_material();
        let unsupported =
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs;
        assert!(!unsupported.legacy_specular_type);
        assert!(!unsupported.legacy_gloss_composition);
        assert!(!unsupported.tile_mip_bias_offset);
        assert!(!unsupported.vertex_movement_parameters);

        material.specular_type = MaterialSpecularType::Mask;
        material.specular_type_raw = Some(0xA02F_4828);
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .legacy_specular_type
        );

        material.shader_package_name = Some("characterlegacy.shpk".to_string());
        material.value_mode = MaterialValueMode::Compatibility;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .legacy_specular_type
        );
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .legacy_gloss_composition
        );
        material.color_table_rows = Some(vec![ColorTableRowColors::default()]);
        let legacy = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(legacy.unsupported_inputs.legacy_gloss_composition);
        assert_eq!(
            legacy.runtime_input_requirements,
            PreparedMaterialRuntimeInputRequirements {
                material_dynamic_emissive_color: true,
                instance_mul_color: true,
                instance_camera_light_parameters: true,
                model_wetness_parameters: true,
                scene_ambient_parameters: true,
                reflection_array_texture: true,
                ..PreparedMaterialRuntimeInputRequirements::default()
            }
        );
        let mut modern = material.clone();
        modern.shader_package_name = Some("character.shpk".to_string());
        let modern = prepare_material_for_draw_role(Some(&modern), ModelMeshDrawRole::Normal);
        assert!(!modern.unsupported_inputs.legacy_gloss_composition);
        assert_eq!(
            modern.runtime_input_requirements,
            PreparedMaterialRuntimeInputRequirements {
                material_dynamic_emissive_color: true,
                instance_mul_color: true,
                instance_camera_light_parameters: true,
                ..PreparedMaterialRuntimeInputRequirements::default()
            }
        );
        material.value_mode = MaterialValueMode::MultiMaterial;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .legacy_specular_type
        );
        material.value_mode = MaterialValueMode::Single;
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .legacy_specular_type
        );

        material.specular_type = MaterialSpecularType::Unknown;
        material.specular_type_raw = Some(0xDEAD_BEEF);
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .legacy_specular_type
        );

        material.specular_type = MaterialSpecularType::Default;
        material.specular_type_raw = None;
        material.tile_mip_bias_offset = 0.25;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .tile_mip_bias_offset
        );

        material.tile_mip_bias_offset = 0.0;
        material.shader_package_name = Some("hair.shpk".into());
        material.vertex_movement_scale = 0.5;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .vertex_movement_parameters
        );

        material.vertex_movement_scale = 1.0;
        material.vertex_movement_max_length = 2.0;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .vertex_movement_parameters
        );
    }

    #[test]
    fn prepared_material_reports_shared_array_availability_and_runtime_fallbacks() {
        let mut material = test_material();
        material.texture_arrays.tile_normal = Some(1);
        material.texture_arrays.tile_orb = Some(2);
        material.texture_arrays.detail_diffuse = Some(3);

        let prepared =
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::CrestChange);
        assert_eq!(
            prepared.resource_availability,
            PreparedMaterialResourceAvailability {
                tile_array_complete: true,
                detail_array_complete: false,
                tile_array: PreparedTextureArrayResource {
                    status: PreparedTextureArrayStatus::Unvalidated,
                    layer_count: None,
                },
                detail_array: PreparedTextureArrayResource::default(),
            }
        );
        assert_eq!(
            prepared.runtime_fallbacks,
            PreparedMaterialRuntimeFallbacks {
                decal_or_crest: PreparedRuntimeFallback::TransparentTexture,
                material_change: PreparedRuntimeFallback::NotRequired,
            }
        );

        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::MaterialChange)
                .runtime_fallbacks,
            PreparedMaterialRuntimeFallbacks {
                decal_or_crest: PreparedRuntimeFallback::NotRequired,
                material_change: PreparedRuntimeFallback::BaseMaterial,
            }
        );

        material.texture_arrays.detail_normal = Some(4);
        material.multi_map_texture = Some(5);
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(!prepared.unsupported_inputs.tile_array);
        assert!(!prepared.unsupported_inputs.detail_array);
        assert!(prepared.unsupported_inputs.multi_map_interpretation);
    }

    #[test]
    fn prepared_model_validates_texture_array_resources() {
        let mut material = test_material();
        material.shader_package_name = Some("character.shpk".to_string());
        material.tile_properties_texture = Some(4);
        material.multi_map_texture = Some(5);
        material.texture_arrays.tile_normal = Some(0);
        material.texture_arrays.tile_orb = Some(1);
        material.texture_arrays.detail_diffuse = Some(2);
        material.texture_arrays.detail_normal = Some(3);
        let textures = vec![
            test_array_texture(ModelTextureKind::TileNormalArray, 4),
            test_array_texture(ModelTextureKind::TileOrbArray, 4),
            test_array_texture(ModelTextureKind::DetailDiffuseArray, 8),
            test_array_texture(ModelTextureKind::DetailNormalArray, 8),
        ];
        let prepare = |material: ModelMaterial, textures: Vec<ModelTexture>| {
            prepare_model_for_render(&ModelData {
                bounds: ModelBounds::default(),
                materials: vec![material],
                textures,
                meshes: vec![test_model_mesh(Some("normal"), 0)],
            })
            .meshes[0]
                .prepared_material
        };

        let prepared = prepare(material.clone(), textures.clone());
        assert_eq!(
            prepared.resource_availability.tile_array,
            PreparedTextureArrayResource {
                status: PreparedTextureArrayStatus::Ready,
                layer_count: Some(4),
            }
        );
        assert_eq!(
            prepared.resource_availability.detail_array,
            PreparedTextureArrayResource {
                status: PreparedTextureArrayStatus::Ready,
                layer_count: Some(8),
            }
        );
        assert!(!prepared.unsupported_inputs.tile_array);
        assert!(!prepared.unsupported_inputs.detail_array);

        let mut missing_material = material.clone();
        missing_material.texture_arrays.tile_normal = Some(99);
        let prepared = prepare(missing_material, textures.clone());
        assert_eq!(
            prepared.resource_availability.tile_array.status,
            PreparedTextureArrayStatus::MissingTexture
        );
        assert!(prepared.unsupported_inputs.tile_array);

        let mut wrong_kind = textures.clone();
        wrong_kind[0].kind = ModelTextureKind::BaseColor;
        assert_eq!(
            prepare(material.clone(), wrong_kind)
                .resource_availability
                .tile_array
                .status,
            PreparedTextureArrayStatus::WrongTextureKind
        );

        let mut invalid_layout = textures.clone();
        invalid_layout[0].rgba.pop();
        assert_eq!(
            prepare(material.clone(), invalid_layout)
                .resource_availability
                .tile_array
                .status,
            PreparedTextureArrayStatus::InvalidLayout
        );

        let mut incompatible_pair = textures.clone();
        incompatible_pair[1] = test_array_texture(ModelTextureKind::TileOrbArray, 3);
        assert_eq!(
            prepare(material.clone(), incompatible_pair)
                .resource_availability
                .tile_array
                .status,
            PreparedTextureArrayStatus::IncompatiblePair
        );

        let mut non_canonical = textures.clone();
        non_canonical.extend([textures[0].clone(), textures[1].clone()]);
        material.texture_arrays.tile_normal = Some(4);
        material.texture_arrays.tile_orb = Some(5);
        assert_eq!(
            prepare(material, non_canonical)
                .resource_availability
                .tile_array
                .status,
            PreparedTextureArrayStatus::NonCanonicalBinding
        );
    }

    #[test]
    fn prepared_specular_color_space_separates_baked_ramp_from_packed_map() {
        let specular_texture = |path: &str| ModelTexture {
            path: path.to_string(),
            kind: ModelTextureKind::Specular,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width: 1,
            height: 1,
            array_size: 1,
            array_layer_height: 0,
            rgba: vec![128; 4],
            rgba_f32: None,
            bc: None,
        };
        let prepare = |texture: ModelTexture| {
            let mut material = test_material();
            material.shader_package_name = Some("character.shpk".to_string());
            material.specular_texture = Some(0);
            prepare_model_for_render(&ModelData {
                bounds: ModelBounds::default(),
                materials: vec![material],
                textures: vec![texture],
                meshes: vec![test_model_mesh(Some("normal"), 0)],
            })
            .meshes[0]
                .prepared_material
        };

        let baked = prepare(specular_texture("baked://test.mtrl#colorset-specular"));
        assert_eq!(
            baked.texture_sampling.specular.color_space,
            PreparedTextureColorSpace::Srgb,
            "baked ColorTable specular ramps carry sRGB RGB and need GPU sRGB decoding"
        );

        let packed = prepare(specular_texture(
            "chara/weapon/w0101/obj/body/b0001/texture/w01b0001b_s.tex",
        ));
        assert_eq!(
            packed.texture_sampling.specular.color_space,
            PreparedTextureColorSpace::NonColor,
            "packed g_SamplerSpecularMap0 data is Non-Color"
        );

        let mut wrong_kind = specular_texture("baked://test.mtrl#colorset-specular");
        wrong_kind.kind = ModelTextureKind::MaterialProperties;
        assert_eq!(
            prepare(wrong_kind).texture_sampling.specular.color_space,
            PreparedTextureColorSpace::NonColor
        );
    }

    #[test]
    fn prepared_model_reports_missing_sphere_array_for_active_mask() {
        let extra_texture = |kind| ModelTexture {
            path: "baked://test.mtrl#colorset-extra".to_string(),
            kind,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width: 1,
            height: 1,
            array_size: 1,
            array_layer_height: 0,
            rgba: vec![0, 0, 0, 255],
            rgba_f32: None,
            bc: None,
        };
        let mut material = test_material();
        material.shader_package_name = Some("character.shpk".to_string());
        material.sheen_properties_texture = Some(0);
        material.sphere_properties_texture = Some(1);
        let prepare = |material: ModelMaterial, textures: Vec<ModelTexture>| {
            prepare_model_for_render(&ModelData {
                bounds: ModelBounds::default(),
                materials: vec![material],
                textures,
                meshes: vec![test_model_mesh(Some("normal"), 0)],
            })
            .meshes[0]
                .prepared_material
                .unsupported_inputs
        };
        let neutral = vec![
            extra_texture(ModelTextureKind::SheenProperties),
            extra_texture(ModelTextureKind::SphereProperties),
        ];
        let unsupported = prepare(material.clone(), neutral.clone());
        assert!(!unsupported.sheen_lighting);
        assert!(!unsupported.sphere_lighting);

        let mut active_sheen = neutral.clone();
        active_sheen[0].rgba[0] = 1;
        let unsupported = prepare(material.clone(), active_sheen);
        assert!(!unsupported.sheen_lighting);
        assert!(!unsupported.sphere_lighting);

        let mut active_sphere = neutral.clone();
        active_sphere[1].rgba[1] = 1;
        let unsupported = prepare(material.clone(), active_sphere);
        assert!(!unsupported.sheen_lighting);
        assert!(unsupported.sphere_lighting);

        let mut signed = neutral.clone();
        signed[1].rgba_f32 = Some(vec![[0.0, -0.5, 0.0, 1.0]]);
        assert!(prepare(material.clone(), signed.clone()).sphere_lighting);
        let mut array = extra_texture(ModelTextureKind::SphereMapArray);
        array.array_size = 2;
        array.array_layer_height = 1;
        array.height = 2;
        array.rgba = vec![255; 8];
        signed.push(array);
        material.texture_arrays.sphere_map = Some(2);
        assert!(!prepare(material.clone(), signed).sphere_lighting);

        material.sheen_rate = 0.25;
        material.sphere_map_index = 2.0;
        let unsupported = prepare(material, neutral);
        assert!(!unsupported.sheen_lighting);
        assert!(!unsupported.sphere_lighting);
    }

    #[test]
    fn prepared_texture_sampling_covers_every_texture_kind() {
        let sphere = prepared_texture_sampling_for_kind(ModelTextureKind::SphereMapArray);
        assert_eq!(sphere.filter, PreparedTextureFilter::Linear);
        assert_eq!(sphere.address_mode, PreparedTextureAddressMode::ClampToEdge);
        let expected = [
            (ModelTextureKind::SphereMapArray, PreparedTextureColorSpace::NonColor),
            (ModelTextureKind::BaseColor, PreparedTextureColorSpace::Srgb),
            (
                ModelTextureKind::SecondaryBaseColor,
                PreparedTextureColorSpace::Srgb,
            ),
            (
                ModelTextureKind::Normal,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::SecondaryNormal,
                PreparedTextureColorSpace::NonColor,
            ),
            (ModelTextureKind::Mask, PreparedTextureColorSpace::NonColor),
            (
                ModelTextureKind::MaterialMap,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::MultiMap,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::Specular,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::SecondarySpecular,
                PreparedTextureColorSpace::NonColor,
            ),
            (ModelTextureKind::Emissive, PreparedTextureColorSpace::Srgb),
            (
                ModelTextureKind::Environment,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::MaterialProperties,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::TileProperties,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::SheenProperties,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::SphereProperties,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::TileMatrixProperties,
                PreparedTextureColorSpace::NonColor,
            ),
            (ModelTextureKind::Index, PreparedTextureColorSpace::NonColor),
            (
                ModelTextureKind::TileNormalArray,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::TileOrbArray,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::DetailDiffuseArray,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::DetailNormalArray,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::WaterWave,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::WaterWaveSecondary,
                PreparedTextureColorSpace::NonColor,
            ),
            (
                ModelTextureKind::WaterWhitecap,
                PreparedTextureColorSpace::NonColor,
            ),
            (ModelTextureKind::Other, PreparedTextureColorSpace::NonColor),
        ];
        for (kind, color_space) in expected {
            let sampling = prepared_texture_sampling_for_kind(kind);
            assert_eq!(
                sampling.color_space, color_space,
                "{kind:?} must keep its documented sampling color space"
            );
        }
    }

    #[test]
    fn prepared_material_treats_index_texture_as_color_table_input() {
        let mut material = test_material();
        material.index_texture = Some(3);

        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .feature_flags
                .uses_color_table,
            true
        );
    }

    #[test]
    fn prepared_material_reports_texture_and_scroll_uv_sources() {
        let mut material = test_material();
        material.shader_package_name = Some("bguvscroll.shpk".to_string());
        material.base_color_texture = Some(1);
        material.normal_texture = Some(2);
        material.multi_map_texture = Some(3);
        material.material_properties_texture = Some(4);
        material.specular_texture = Some(5);

        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal).uv_sources,
            PreparedMaterialUvSources {
                textures: PreparedTextureUvSources {
                    base_color: PreparedUvSource::Uv0,
                    secondary_base_color: PreparedUvSource::Uv1,
                    normal: PreparedUvSource::Uv0,
                    secondary_normal: PreparedUvSource::Uv1,
                    mask: PreparedUvSource::Uv0,
                    skin_diffuse: PreparedUvSource::Uv2,
                    skin_normal: PreparedUvSource::Uv2,
                    skin_mask: PreparedUvSource::Uv2,
                    material_map: PreparedUvSource::Uv0,
                    multi_map: PreparedUvSource::Uv0,
                    specular: PreparedUvSource::Uv0,
                    secondary_specular: PreparedUvSource::Uv1,
                    emissive: PreparedUvSource::Uv0,
                    environment: PreparedUvSource::Uv0,
                    material_properties: PreparedUvSource::Uv0,
                    tile_properties: PreparedUvSource::Uv0,
                    sheen_properties: PreparedUvSource::Uv0,
                    sphere_properties: PreparedUvSource::Uv0,
                    tile_matrix: PreparedUvSource::Uv0,
                    index: PreparedUvSource::Uv0,
                    other: PreparedUvSource::Uv0,
                },
                scroll: PreparedTextureScrollSet {
                    base_color: true,
                    normal: true,
                    specular: true,
                    ..PreparedTextureScrollSet::default()
                },
                uv0_scroll: PreparedUvSource::Uv0,
                uv1_scroll: PreparedUvSource::Uv1,
            }
        );
        assert_eq!(
            prepare_material_for_draw_role(None, ModelMeshDrawRole::Normal).uv_sources,
            PreparedMaterialUvSources::default()
        );
    }

    #[test]
    fn prepared_bguvscroll_routes_secondary_maps_to_uv1_scroll() {
        let mut material = test_material();
        material.shader_package_name = Some("bguvscroll.shpk".to_string());
        material.value_mode = MaterialValueMode::Multi;
        material.secondary_base_color_texture = Some(6);
        material.secondary_normal_texture = Some(7);
        material.secondary_specular_texture = Some(8);
        material.uv_scroll = [0.0, 0.0, -0.5, 0.25];

        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(prepared.feature_flags.uses_secondary_maps);
        assert!(prepared.feature_flags.uses_scroll);
        assert_eq!(
            prepared.uv_sources.textures.secondary_base_color,
            PreparedUvSource::Uv1
        );
        assert_eq!(
            prepared.uv_sources.textures.secondary_normal,
            PreparedUvSource::Uv1
        );
        assert_eq!(
            prepared.uv_sources.textures.secondary_specular,
            PreparedUvSource::Uv1
        );
        assert!(prepared.uv_sources.scroll.secondary_base_color);
        assert!(prepared.uv_sources.scroll.secondary_normal);
        assert!(prepared.uv_sources.scroll.secondary_specular);
        assert!(!prepared.unsupported_inputs.secondary_map_blend);

        material.value_mode = MaterialValueMode::AlphaMulti;
        material.value_mode_raw = Some(0x9418_20BE);
        let unsupported_alpha_multi =
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(unsupported_alpha_multi.value_mode, MaterialValueMode::AlphaMulti);
        assert_eq!(unsupported_alpha_multi.value_mode_raw, Some(0x9418_20BE));
        assert!(!unsupported_alpha_multi.feature_flags.uses_secondary_maps);
        assert!(!unsupported_alpha_multi.feature_flags.uses_scroll);
        assert!(unsupported_alpha_multi.unsupported_inputs.secondary_map_blend);
        assert!(unsupported_alpha_multi.unsupported_inputs.alpha_multi_values);

        for (mode, raw) in [
            (MaterialValueMode::AlphaMulti2, 0xE49A_D72B),
            (MaterialValueMode::AlphaMulti3, 0x939D_E7BD),
        ] {
            material.value_mode = mode;
            material.value_mode_raw = Some(raw);
            let supported =
                prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
            assert_eq!(supported.value_mode, mode);
            assert_eq!(supported.value_mode_raw, Some(raw));
            assert!(supported.feature_flags.uses_secondary_maps);
            assert!(supported.feature_flags.uses_scroll);
            assert!(!supported.unsupported_inputs.secondary_map_blend);
            assert!(!supported.unsupported_inputs.alpha_multi_values);
        }

        material.value_mode = MaterialValueMode::Single;
        material.value_mode_raw = Some(0x669A_451B);
        let single = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(!single.unsupported_inputs.alpha_multi_values);

        material.secondary_base_color_texture = None;
        material.secondary_normal_texture = None;
        material.secondary_specular_texture = None;
        material.value_mode = MaterialValueMode::AlphaMulti3;
        material.value_mode_raw = Some(0x939D_E7BD);
        let alpha_multi_without_map1 =
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(
            alpha_multi_without_map1
                .unsupported_inputs
                .alpha_multi_values
        );
        assert!(
            !alpha_multi_without_map1
                .unsupported_inputs
                .secondary_map_blend
        );
    }

    #[test]
    fn prepared_material_reports_unverified_multi_color_composition() {
        let mut material = test_material();
        material.shader_package_name = Some("character.shpk".to_string());
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .multi_color_composition
        );

        material.shader_multi_diffuse_color = [0.25, 0.5, 1.0, 1.0];
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .multi_color_composition
        );

        material.shader_package_name = Some("bguvscroll.shpk".to_string());
        material.value_mode = MaterialValueMode::Multi;
        material.secondary_base_color_texture = Some(6);
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .multi_color_composition,
            "verified BG Map0/Map1 diffuse mix may consume g_MultiDiffuseColor"
        );

        material.shader_multi_emissive_color = [1.0, 0.2, 0.1, 1.0];
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .multi_color_composition,
            "g_MultiEmissiveColor has no implemented secondary emissive composition"
        );
    }

    #[test]
    fn prepared_material_marks_verified_bg_detail_composition_supported() {
        let mut material = test_material();
        material.shader_package_name = Some("bg.shpk".to_string());
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .detail_composition
        );

        material.detail_id = 2.0;
        material.texture_arrays.detail_diffuse = Some(7);
        material.texture_arrays.detail_normal = Some(8);
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .detail_composition,
            "BG detail composition is verified against retail bg.shpk PS972/974/976 DXBC"
        );
    }

    #[test]
    fn prepared_material_reports_unverified_alpha_shaping() {
        let mut material = test_material();
        material.shader_package_name = Some("character.shpk".to_string());
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .alpha_shaping
        );

        material.alpha_aperture = 1.0;
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .alpha_shaping
        );

        material.alpha_aperture = 2.0;
        material.alpha_offset = 0.05;
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .alpha_shaping
        );

        material.alpha_offset = f32::NAN;
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .alpha_shaping,
            "non-finite values fall back during uniform encoding and must not create false diagnostics"
        );
    }

    #[test]
    fn prepared_material_reports_unverified_vertex_color_composition() {
        let mut material = test_material();
        material.shader_package_name = Some("bg.shpk".to_string());
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .vertex_color_composition
        );

        material.apply_vertex_color = true;
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(prepared.feature_flags.uses_vertex_color);
        assert!(prepared.unsupported_inputs.vertex_color_composition);

        material.shader_package_name = Some("character.shpk".to_string());
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .vertex_color_composition,
            "an unexpected key on another family must remain visible instead of enabling a generic tint"
        );
    }

    #[test]
    fn prepared_material_reports_unverified_specular_color_mask_composition() {
        let mut material = test_material();
        material.shader_package_name = Some("character.shpk".to_string());
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .specular_color_mask_composition
        );

        material.specular_color_mask = [0.25, 0.5, 0.75, 0.125];
        assert!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .specular_color_mask_composition
        );

        material.specular_color_mask = [f32::NAN, 1.0, 1.0, 1.0];
        assert!(
            !prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .unsupported_inputs
                .specular_color_mask_composition,
            "non-finite values fall back during uniform encoding and must not create false diagnostics"
        );
    }

    #[test]
    fn prepared_material_reports_unverified_outline_composition() {
        let mut material = test_material();
        material.shader_package_name = Some("character.shpk".to_string());
        let default = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(!default.feature_flags.uses_outline);
        assert!(!default.unsupported_inputs.outline_composition);

        material.outline_width = 0.02;
        material.outline_color = [0.1, 0.2, 0.3, 1.0];
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(!prepared.feature_flags.uses_outline);
        assert!(prepared.unsupported_inputs.outline_composition);

        material.outline_width = f32::NAN;
        material.outline_color = [f32::NAN, 0.0, 0.0, 1.0];
        let non_finite = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert!(!non_finite.feature_flags.uses_outline);
        assert!(
            !non_finite.unsupported_inputs.outline_composition,
            "non-finite values fall back during uniform encoding and must not create false diagnostics"
        );
    }

    #[test]
    fn prepared_model_reports_mesh_level_draw_decisions() {
        let mut glass_material = test_material();
        glass_material.shader_package_name = Some("characterglass.shpk".to_string());
        let mut normal_mesh = test_model_mesh(None, 0);
        normal_mesh.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0,
            attribute_index_mask_hex: "0x00000000".to_string(),
            attribute_names: Vec::new(),
            ..test_model_submesh_info()
        });
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material(), glass_material],
            textures: Vec::new(),
            meshes: vec![
                normal_mesh,
                test_model_mesh(Some("glass"), 1),
                test_model_mesh(Some("lightShaft"), 99),
            ],
        };

        let prepared = prepare_model_for_render(&model);
        assert_eq!(prepared.meshes.len(), 3);
        assert_eq!(
            prepared.runtime_geometry_requirements,
            PreparedModelRuntimeGeometryRequirements::default()
        );
        assert_eq!(prepared.meshes[0].mesh_index, 0);
        assert_eq!(prepared.meshes[0].material_slot, 0);
        assert_eq!(prepared.meshes[0].draw_role, ModelMeshDrawRole::Normal);
        assert!(prepared.meshes[0].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[0].visibility,
            PreparedMeshVisibility::default()
        );
        assert_eq!(
            prepared.meshes[0].submesh,
            Some(ModelSubmeshInfo {
                attribute_index_mask: 0,
                attribute_index_mask_hex: "0x00000000".to_string(),
                attribute_names: Vec::new(),
                ..test_model_submesh_info()
            })
        );
        assert_eq!(
            prepared.meshes[0].prepared_material.render_pass,
            PreparedRenderPass::Opaque
        );

        assert_eq!(prepared.meshes[1].mesh_index, 1);
        assert_eq!(prepared.meshes[1].draw_role, ModelMeshDrawRole::Glass);
        assert!(prepared.meshes[1].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[1].prepared_material.shader_family,
            MaterialShaderFamily::CharacterGlass
        );
        assert_eq!(
            prepared.meshes[1].prepared_material.render_pass,
            PreparedRenderPass::Glass
        );

        assert_eq!(prepared.meshes[2].mesh_index, 2);
        assert_eq!(prepared.meshes[2].material_slot, 99);
        assert_eq!(prepared.meshes[2].draw_role, ModelMeshDrawRole::LightShaft);
        assert!(!prepared.meshes[2].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[2].prepared_material.render_pass,
            PreparedRenderPass::AdditiveLightShaft
        );
        assert_eq!(
            prepared.meshes[2].prepared_material.shader_family,
            MaterialShaderFamily::Unknown
        );
    }

    #[test]
    fn prepared_model_applies_explicit_enabled_attribute_mask() {
        let mut visible_mesh = test_model_mesh(None, 0);
        visible_mesh.submesh = Some(test_model_submesh_info());
        let mut hidden_mesh = test_model_mesh(None, 0);
        hidden_mesh.submesh = Some(test_model_submesh_info());
        let mut no_attribute_mesh = test_model_mesh(None, 0);
        no_attribute_mesh.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0,
            attribute_index_mask_hex: "0x00000000".to_string(),
            attribute_names: Vec::new(),
            ..test_model_submesh_info()
        });
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![visible_mesh, hidden_mesh, no_attribute_mesh],
        };

        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default().with_enabled_attribute_mask(0x0000_0005),
        );
        assert!(
            !prepared
                .runtime_geometry_requirements
                .enabled_attribute_mask
        );
        assert!(prepared.meshes[0].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[0].visibility,
            PreparedMeshVisibility {
                submesh_attributes_visible: true,
                enabled_attribute_mask: Some(0x0000_0005),
                missing_attribute_mask: 0,
            }
        );
        assert!(prepared.meshes[2].renders_in_main_pass);

        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default().with_enabled_attribute_mask(0x0000_0001),
        );
        assert!(!prepared.meshes[1].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[1].visibility,
            PreparedMeshVisibility {
                submesh_attributes_visible: false,
                enabled_attribute_mask: Some(0x0000_0001),
                missing_attribute_mask: 0x0000_0004,
            }
        );
        assert!(prepared.meshes[2].renders_in_main_pass);
    }

    #[test]
    fn prepared_model_applies_enabled_attribute_names_per_mdl_local_order() {
        // 按名启用（角色拼装）：同一数值掩码在不同 MDL 本地 attribute 表序下
        // 含义不同——名随掩码置位升序 zip 对应。两个 mesh 同为 mask 0x3，但
        // 名表 ["atr_kao","atr_fv_c"] 与 ["atr_sta","atr_bak"] 各自独立判定。
        let mut face_mesh = test_model_mesh(None, 0);
        face_mesh.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0x0000_0003,
            attribute_index_mask_hex: "0x00000003".to_string(),
            attribute_names: vec!["atr_kao".to_string(), "atr_fv_c".to_string()],
            ..test_model_submesh_info()
        });
        let mut hair_mesh = test_model_mesh(None, 0);
        hair_mesh.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0x0000_0003,
            attribute_index_mask_hex: "0x00000003".to_string(),
            attribute_names: vec!["atr_sta".to_string(), "atr_bak".to_string()],
            ..test_model_submesh_info()
        });
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![face_mesh, hair_mesh],
        };

        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default().with_enabled_attribute_names(vec![
                "atr_kao".to_string(),
                "atr_sta".to_string(),
                "atr_bak".to_string(),
            ]),
        );
        assert!(
            !prepared
                .runtime_geometry_requirements
                .enabled_attribute_mask
        );
        // 脸：atr_fv_c 未启用 → 缺 bit1；发：两个名都启用 → 可见。
        assert!(!prepared.meshes[0].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[0].visibility,
            PreparedMeshVisibility {
                submesh_attributes_visible: false,
                enabled_attribute_mask: None,
                missing_attribute_mask: 0x0000_0002,
            }
        );
        assert!(prepared.meshes[1].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[1].visibility,
            PreparedMeshVisibility {
                submesh_attributes_visible: true,
                enabled_attribute_mask: None,
                missing_attribute_mask: 0,
            }
        );
    }

    #[test]
    fn prepared_model_hides_attribute_submeshes_by_default() {
        // 游戏内属性部件默认全部未启用：未显式给出 enabled_attribute_mask 时
        // 带 attribute 的 submesh 隐藏（如自走人偶的 atr_bv_a 变体部件），
        // 无 attribute 的 submesh 不受影响。
        let mut tagged_mesh = test_model_mesh(None, 0);
        tagged_mesh.submesh = Some(test_model_submesh_info());
        let mut untagged_mesh = test_model_mesh(None, 0);
        untagged_mesh.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0,
            attribute_index_mask_hex: "0x00000000".to_string(),
            attribute_names: Vec::new(),
            ..test_model_submesh_info()
        });
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![tagged_mesh, untagged_mesh],
        };

        let prepared = prepare_model_for_render(&model);
        assert!(
            prepared
                .runtime_geometry_requirements
                .enabled_attribute_mask
        );
        assert!(!prepared.meshes[0].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[0].visibility,
            PreparedMeshVisibility {
                submesh_attributes_visible: false,
                enabled_attribute_mask: Some(0),
                missing_attribute_mask: 0x0000_0005,
            }
        );
        assert!(prepared.meshes[1].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[1].visibility.submesh_attributes_visible,
            true
        );

        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default().with_enabled_attribute_mask(0x0000_0005),
        );
        assert!(prepared.meshes[0].renders_in_main_pass);
    }

    #[test]
    fn prepared_model_maps_imc_variant_bits_by_attribute_name_not_local_index() {
        // Mirrors weapon #148 (w0401b0004 v4, IMC 0x3F9: bit0=1 atr_bv_a, bit1=0 atr_bv_b, bit2=0 atr_bv_c)
        // where MDL local bits are [0: atr_lod, 1: atr_bv_b, 2: atr_bv_a, 3: atr_bv_c].
        let make_mesh = |mask: u32, names: &[&str]| {
            let mut m = test_model_mesh(None, 0);
            m.submesh = Some(ModelSubmeshInfo {
                imc_attribute_mask: Some(0x3F9),
                attribute_index_mask: mask,
                attribute_index_mask_hex: format!("0x{mask:08X}"),
                attribute_names: names.iter().map(|n| (*n).to_string()).collect(),
                ..test_model_submesh_info()
            });
            m
        };
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![
                make_mesh(0b0001, &["atr_lod"]),
                make_mesh(0b0010, &["atr_bv_b"]),
                make_mesh(0b0100, &["atr_bv_a"]),
                make_mesh(0b1000, &["atr_bv_c"]),
                make_mesh(0b0101, &["atr_lod", "atr_bv_a"]),
            ],
        };

        let prepared = prepare_model_for_render(&model);
        let visible: Vec<bool> = prepared
            .meshes
            .iter()
            .map(|m| m.visibility.submesh_attributes_visible)
            .collect();
        assert_eq!(visible, vec![true, false, true, false, true]);
        assert_eq!(prepared.meshes[1].visibility.missing_attribute_mask, 0b0010);
        assert_eq!(prepared.meshes[3].visibility.missing_attribute_mask, 0b1000);

        // Inspector all-open override (`u32::MAX`) keeps every submesh visible.
        let inspector = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default().with_enabled_attribute_mask(u32::MAX),
        );
        assert!(inspector.meshes.iter().all(|m| m.renders_in_main_pass));
    }

    #[test]
    fn model_attribute_options_aggregate_bits_across_meshes() {
        let mut mesh_a = test_model_mesh(None, 0);
        mesh_a.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0x0000_0001,
            attribute_index_mask_hex: "0x00000001".to_string(),
            attribute_names: vec!["atr_a".to_string()],
            ..test_model_submesh_info()
        });
        let mut mesh_b = test_model_mesh(None, 0);
        // mask 0b101：names 按置位升序对应 bit0/bit2；bit0 的重名与 mesh_a 去重。
        mesh_b.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0x0000_0005,
            attribute_index_mask_hex: "0x00000005".to_string(),
            attribute_names: vec!["atr_a".to_string(), "atr_c".to_string()],
            ..test_model_submesh_info()
        });
        let mut mesh_c = test_model_mesh(None, 0);
        // 同一 bit 的另一个名字来源；mask 无对应名字的置位（bit1）允许无名。
        mesh_c.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0x0000_0007,
            attribute_index_mask_hex: "0x00000007".to_string(),
            attribute_names: vec!["atr_a2".to_string(), "atr_b".to_string()],
            ..test_model_submesh_info()
        });
        let no_attribute_mesh = test_model_mesh(None, 0);
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![mesh_a, mesh_b, mesh_c, no_attribute_mesh],
        };

        assert_eq!(
            model_attribute_options(&model),
            [
                ModelAttributeOption {
                    bit: 0x0000_0001,
                    names: vec!["atr_a".to_string(), "atr_a2".to_string()],
                },
                ModelAttributeOption {
                    bit: 0x0000_0002,
                    names: vec!["atr_b".to_string()],
                },
                ModelAttributeOption {
                    bit: 0x0000_0004,
                    names: vec!["atr_c".to_string()],
                },
            ]
        );
    }

    #[test]
    fn model_attribute_options_empty_without_attribute_submeshes() {
        let mut mesh = test_model_mesh(None, 0);
        mesh.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0,
            attribute_index_mask_hex: "0x00000000".to_string(),
            attribute_names: Vec::new(),
            ..test_model_submesh_info()
        });
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![test_model_mesh(None, 0), mesh],
        };

        assert!(model_attribute_options(&model).is_empty());
    }

    #[test]
    fn attribute_parts_only_hides_untagged_meshes() {
        // tagged：mask 0b101（bit0/bit2，attr_a/attr_c）；untagged：mask 0。
        let mut tagged_mesh = test_model_mesh(None, 0);
        tagged_mesh.submesh = Some(test_model_submesh_info());
        let mut untagged_mesh = test_model_mesh(None, 0);
        untagged_mesh.submesh = Some(ModelSubmeshInfo {
            attribute_index_mask: 0,
            attribute_index_mask_hex: "0x00000000".to_string(),
            attribute_names: Vec::new(),
            ..test_model_submesh_info()
        });
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![tagged_mesh, untagged_mesh],
        };

        // 关闭隔离时行为不变：tagged 按 mask 判定，untagged 恒可见。
        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default()
                .with_enabled_attribute_mask(0x0000_0005)
                .with_attribute_parts_only(false),
        );
        assert!(prepared.meshes[0].renders_in_main_pass);
        assert!(prepared.meshes[1].renders_in_main_pass);

        // 开启隔离：无属性 mesh 隐藏，带属性 mesh 按 mask 显隐。
        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default()
                .with_enabled_attribute_mask(0x0000_0005)
                .with_attribute_parts_only(true),
        );
        assert!(prepared.meshes[0].renders_in_main_pass);
        assert!(!prepared.meshes[1].renders_in_main_pass);
        assert!(!prepared.meshes[1].visibility.submesh_attributes_visible);

        // bit2 未启用 → tagged mesh 隐藏（missing mask 非 0）。
        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default()
                .with_enabled_attribute_mask(0x0000_0001)
                .with_attribute_parts_only(true),
        );
        assert!(!prepared.meshes[0].renders_in_main_pass);
        assert!(!prepared.meshes[1].renders_in_main_pass);
    }

    #[test]
    fn attribute_parts_only_is_inert_without_attribute_submeshes() {
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![test_model_mesh(None, 0)],
        };

        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default().with_attribute_parts_only(true),
        );
        assert!(prepared.meshes[0].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[0].visibility,
            PreparedMeshVisibility::default()
        );
    }

    #[test]
    fn prepared_model_reports_enabled_shape_influences_without_filtering_meshes() {
        let mut mesh = test_model_mesh(None, 0);
        mesh.shape_influences = vec![test_shape_info(0), test_shape_info(2)];
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![mesh],
        };

        let prepared = prepare_model_for_render(&model);

        assert_eq!(
            prepared.runtime_geometry_requirements,
            PreparedModelRuntimeGeometryRequirements {
                shape_name_id_mapping: true,
                enabled_shape_mask: true,
                ..PreparedModelRuntimeGeometryRequirements::default()
            }
        );

        assert!(prepared.meshes[0].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[0].shape_influences,
            vec![test_shape_info(0), test_shape_info(2)]
        );
        assert_eq!(
            prepared.meshes[0].shape_influence_state,
            PreparedMeshShapeInfluences {
                available_shape_mask: 0x0000_0005,
                enabled_shape_mask: None,
                active_shape_mask: 0,
                inactive_shape_mask: 0,
            }
        );

        let prepared = prepare_model_for_render_with_options(
            &model,
            PreparedModelOptions::default().with_enabled_shape_mask(0x0000_0001),
        );
        assert!(prepared.runtime_geometry_requirements.shape_name_id_mapping);
        assert!(!prepared.runtime_geometry_requirements.enabled_shape_mask);

        assert!(prepared.meshes[0].renders_in_main_pass);
        assert_eq!(
            prepared.meshes[0].shape_influence_state,
            PreparedMeshShapeInfluences {
                available_shape_mask: 0x0000_0005,
                enabled_shape_mask: Some(0x0000_0001),
                active_shape_mask: 0x0000_0001,
                inactive_shape_mask: 0x0000_0004,
            }
        );
    }

    #[test]
    fn shape_targets_add_active_position_and_normal_deltas() {
        let mut mesh = test_model_mesh(None, 0);
        mesh.vertices = vec![test_model_vertex()];
        mesh.shape_targets = vec![
            ModelShapeTarget {
                shape: test_shape_info(0),
                vertex_deltas: vec![ModelShapeVertexDelta {
                    vertex_index: 0,
                    position: [1.0, 0.0, 0.0],
                    normal: [0.0, 1.0, -1.0],
                }],
            },
            ModelShapeTarget {
                shape: test_shape_info(1),
                vertex_deltas: vec![ModelShapeVertexDelta {
                    vertex_index: 0,
                    position: [0.0, 2.0, 0.0],
                    normal: [1.0, 0.0, 0.0],
                }],
            },
        ];

        assert_eq!(
            model_mesh_vertices_with_shape_mask(&mesh, None)[0].position,
            [0.0, 0.0, 0.0]
        );
        let first = model_mesh_vertices_with_shape_mask(&mesh, Some(0x1));
        assert_eq!(first[0].position, [1.0, 0.0, 0.0]);
        assert_eq!(first[0].normal, [0.0, 2.0, -1.0]);

        let both = model_mesh_vertices_with_shape_mask(&mesh, Some(0x3));
        assert_eq!(both[0].position, [1.0, 2.0, 0.0]);
        assert_eq!(both[0].normal, [1.0, 2.0, -1.0]);
    }

    #[test]
    fn prepared_model_reports_skinning_pose_and_equipment_deformer_requirements() {
        let mut mesh = test_model_mesh(None, 0);
        mesh.path = "chara/equipment/e0001/model/c0101e0001_glv.mdl".to_string();
        mesh.bone_table = Some(ModelBoneTable {
            index: 0,
            bone_count: 1,
            bone_indices: vec![0],
            bone_names: vec![Some("n_hara".to_string())],
        });
        let mut vertex = test_model_vertex();
        vertex.blend_weights = Some(ModelBlendWeights {
            count: 1,
            values: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        });
        vertex.blend_indices = Some(ModelBlendIndices {
            count: 1,
            values: [0; 8],
        });
        mesh.vertices = vec![vertex];
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![mesh],
        };

        assert_eq!(
            prepare_model_for_render(&model).runtime_geometry_requirements,
            PreparedModelRuntimeGeometryRequirements {
                skeleton_pose: true,
                skinning_matrices: true,
                race_deformer: true,
                ..PreparedModelRuntimeGeometryRequirements::default()
            }
        );

        // 语义是“负载存在”而非“能力缺项”：无蒙皮负载的模型两位都是 false，
        // 渲染侧开启蒙皮（传入骨架）由调用方视为满足，不改变本判定。
        let plain_mesh = {
            let mut mesh = test_model_mesh(None, 0);
            mesh.vertices = vec![test_model_vertex()];
            mesh
        };
        let plain_model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![test_material()],
            textures: Vec::new(),
            meshes: vec![plain_mesh],
        };
        let requirements = prepare_model_for_render(&plain_model).runtime_geometry_requirements;
        assert!(!requirements.skeleton_pose);
        assert!(!requirements.skinning_matrices);
        assert!(!requirements.race_deformer);
    }

    #[test]
    fn prepared_model_reports_mesh_level_flow_feature_flags() {
        let mut plain_mesh = test_model_mesh(None, 0);
        plain_mesh.vertices = vec![test_model_vertex()];
        let mut flow_mesh = test_model_mesh(None, 0);
        let mut flow_vertex = test_model_vertex();
        flow_vertex.flow0 = Some([0.25, 0.5, 0.75, 1.0]);
        flow_mesh.vertices = vec![flow_vertex];
        let mut material = test_material();
        material.flow_mode = MaterialFlowMode::Flow;
        let model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![material],
            textures: Vec::new(),
            meshes: vec![plain_mesh, flow_mesh.clone()],
        };

        let prepared = prepare_model_for_render(&model);

        assert!(!prepared.meshes[0].prepared_material.feature_flags.uses_flow);
        assert!(prepared.meshes[1].prepared_material.feature_flags.uses_flow);

        let mut standard_material = test_material();
        standard_material.flow_mode = MaterialFlowMode::Standard;
        let standard_model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![standard_material],
            textures: Vec::new(),
            meshes: vec![flow_mesh],
        };
        assert!(
            !prepare_model_for_render(&standard_model).meshes[0]
                .prepared_material
                .feature_flags
                .uses_flow
        );

        let mut secondary_only_mesh = test_model_mesh(None, 0);
        let mut secondary_only_vertex = test_model_vertex();
        secondary_only_vertex.flow1 = Some([0.25, 0.5, 0.75, 1.0]);
        secondary_only_mesh.vertices = vec![secondary_only_vertex];
        let mut flow_material = test_material();
        flow_material.flow_mode = MaterialFlowMode::Flow;
        let secondary_only_model = crate::assets::ModelData {
            bounds: crate::assets::ModelBounds::default(),
            materials: vec![flow_material],
            textures: Vec::new(),
            meshes: vec![secondary_only_mesh],
        };
        assert!(
            !prepare_model_for_render(&secondary_only_model).meshes[0]
                .prepared_material
                .feature_flags
                .uses_flow
        );
    }

    #[test]
    fn prepared_texture_sampling_matches_meddletools_role_configs() {
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::BaseColor),
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::Srgb,
                filter: PreparedTextureFilter::Linear,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::Specular),
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::NonColor,
                filter: PreparedTextureFilter::Linear,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::SecondaryBaseColor),
            prepared_texture_sampling_for_kind(ModelTextureKind::BaseColor)
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::SecondaryNormal),
            prepared_texture_sampling_for_kind(ModelTextureKind::Normal)
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::SecondarySpecular),
            prepared_texture_sampling_for_kind(ModelTextureKind::Specular)
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::Environment),
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::NonColor,
                filter: PreparedTextureFilter::Linear,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::Normal),
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::NonColor,
                filter: PreparedTextureFilter::Linear,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::Mask),
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::NonColor,
                filter: PreparedTextureFilter::Linear,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::MaterialProperties),
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::NonColor,
                filter: PreparedTextureFilter::Linear,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::Index),
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::NonColor,
                filter: PreparedTextureFilter::Nearest,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        );
        assert_eq!(
            prepared_texture_sampling_for_kind(ModelTextureKind::TileProperties),
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::NonColor,
                filter: PreparedTextureFilter::Nearest,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        );
        let array_sampling = PreparedTextureSampling {
            color_space: PreparedTextureColorSpace::NonColor,
            filter: PreparedTextureFilter::Nearest,
            address_mode: PreparedTextureAddressMode::Repeat,
        };
        let sampling_set = PreparedTextureSamplingSet::default();
        let water_sampling = PreparedTextureSampling {
            color_space: PreparedTextureColorSpace::NonColor,
            filter: PreparedTextureFilter::Linear,
            address_mode: PreparedTextureAddressMode::Repeat,
        };
        assert_eq!(sampling_set.water_wave, water_sampling);
        assert_eq!(sampling_set.water_wave1, water_sampling);
        assert_eq!(sampling_set.water_whitecap, water_sampling);
        assert_eq!(sampling_set.tile_normal_array, array_sampling);
        assert_eq!(sampling_set.tile_orb_array, array_sampling);
        assert_eq!(sampling_set.detail_diffuse_array, array_sampling);
        assert_eq!(sampling_set.detail_normal_array, array_sampling);
    }

    #[test]
    fn prepared_skin_face_clamps_only_base_color_sampling() {
        let mut material = test_material();
        material.shader_package_name = Some("skin.shpk".to_string());
        material.skin_value_mode = MaterialSkinValueMode::Face;

        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);

        assert_eq!(prepared.skin_value_mode, MaterialSkinValueMode::Face);
        assert_eq!(
            prepared.texture_sampling.base_color.address_mode,
            PreparedTextureAddressMode::ClampToEdge
        );
        assert_eq!(
            prepared.texture_sampling.normal.address_mode,
            PreparedTextureAddressMode::Repeat
        );
        assert_eq!(
            prepared.texture_sampling.index.address_mode,
            PreparedTextureAddressMode::Repeat
        );

        material.skin_value_mode = MaterialSkinValueMode::Body;
        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .texture_sampling
                .base_color
                .address_mode,
            PreparedTextureAddressMode::Repeat
        );

        material.shader_package_name = Some("character.shpk".to_string());
        material.skin_value_mode = MaterialSkinValueMode::Face;
        assert_eq!(
            prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal)
                .texture_sampling
                .base_color
                .address_mode,
            PreparedTextureAddressMode::Repeat
        );
    }

    #[test]
    fn material_shader_family_maps_known_character_shader_packages() {
        assert_eq!(
            material_shader_family(Some("character.shpk")),
            MaterialShaderFamily::Character
        );
        assert_eq!(
            material_shader_family(Some("characterlegacy.shpk")),
            MaterialShaderFamily::Character
        );
        assert_eq!(
            material_shader_family(Some("skin.shpk")),
            MaterialShaderFamily::Skin
        );
        assert_eq!(
            material_shader_family(Some("chara/weapon/test/CHARACTERSTOCKINGS.SHPK")),
            MaterialShaderFamily::CharacterStockings
        );
        assert_eq!(
            material_shader_family(Some("characterglass.shpk")),
            MaterialShaderFamily::CharacterGlass
        );
        assert_eq!(
            material_shader_family(Some("characterreflection.shpk")),
            MaterialShaderFamily::CharacterReflection
        );
        assert_eq!(
            material_shader_family(Some("charactertransparency.shpk")),
            MaterialShaderFamily::CharacterTransparency
        );
        assert_eq!(
            material_shader_family(Some("characterscroll.shpk")),
            MaterialShaderFamily::CharacterScroll
        );
        assert_eq!(
            material_shader_family(Some("bg.shpk")),
            MaterialShaderFamily::Bg
        );
        assert_eq!(
            material_shader_family(Some("bgprop.shpk")),
            MaterialShaderFamily::Bg
        );
        assert_eq!(
            material_shader_family(Some("bgcrestchange.shpk")),
            MaterialShaderFamily::Bg
        );
        assert_eq!(
            material_shader_family(Some("meddle crystal.shpk")),
            MaterialShaderFamily::Crystal
        );
        assert_eq!(
            material_shader_family(Some("bguvscroll.shpk")),
            MaterialShaderFamily::BgUvScroll
        );
        assert_eq!(
            material_shader_family(Some("lightshaft.shpk")),
            MaterialShaderFamily::LightShaft
        );
        assert_eq!(
            material_shader_family(Some("river.shpk")),
            MaterialShaderFamily::Water
        );
        assert_eq!(
            material_shader_family(Some("charactertattoo.shpk")),
            MaterialShaderFamily::CharacterTattoo
        );
        assert_eq!(
            material_shader_family(Some("hair.shpk")),
            MaterialShaderFamily::Hair
        );
        assert_eq!(
            material_shader_family(Some("chara/human/test/iris.shpk")),
            MaterialShaderFamily::Iris
        );
        assert_eq!(
            material_shader_family(Some("characterocclusion.shpk")),
            MaterialShaderFamily::CharacterOcclusion
        );
        assert_eq!(material_shader_family(None), MaterialShaderFamily::Unknown);
        assert_eq!(
            material_shader_family(Some("unknown.shpk")),
            MaterialShaderFamily::Unknown
        );
    }

    #[test]
    fn component_preview_layout_defaults_to_spread_with_builder_override() {
        let options = PreparedModelOptions::default();
        assert!(options.component_preview_layout);
        assert!(
            !options
                .clone()
                .with_component_preview_layout(false)
                .component_preview_layout
        );
        assert!(
            options
                .with_component_preview_layout(false)
                .with_component_preview_layout(true)
                .component_preview_layout
        );
    }

    #[test]
    fn material_character_colors_store_full_appearance_and_decal_index() {
        let mut material = test_material();
        assert!(material.character_colors.is_none());
        let colors = crate::assets::character_make::CharacterAppearanceColors {
            skin: [0.5, 0.4, 0.3, 1.0],
            main: [0.1, 0.2, 0.3, 1.0],
            ..Default::default()
        };
        material.character_colors = Some(ModelMaterialCharacterColors {
            colors,
            decal_texture: Some(7),
        });
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(prepared.shader_family, MaterialShaderFamily::Unknown);
        let stored = material.character_colors.expect("character colors stored");
        assert_eq!(stored.decal_texture, Some(7));
        assert_eq!(stored.colors.skin, [0.5, 0.4, 0.3, 1.0]);
    }

    fn test_prepared_render_pass(
        alpha_mode: MaterialAlphaMode,
        render_mode: MaterialRenderMode,
        draw_role: ModelMeshDrawRole,
    ) -> PreparedRenderPass {
        let mut material = test_material();
        material.alpha_mode = alpha_mode;
        material.render_mode = render_mode;
        prepare_material_for_draw_role(Some(&material), draw_role).render_pass
    }

    fn test_material() -> ModelMaterial {
        ModelMaterial {
            slot: 0,
            material_index: 0,
            name: "test".to_string(),
            path: None,
            reference_fallback: None,
            shader_package_name: None,
            render_mode: MaterialRenderMode::Opaque,
            alpha_mode: MaterialAlphaMode::Opaque,
            alpha_threshold: 0.0,
            draw_depth_mode: MaterialDrawDepthMode::None,
            lighting_mode: MaterialLightingMode::Default,
            specular_type: MaterialSpecularType::Default,
            specular_type_raw: None,
            flow_mode: MaterialFlowMode::Standard,
            value_mode: MaterialValueMode::Single,
            value_mode_raw: None,
            sub_color_mode: MaterialSubColorMode::None,
            decal_color_mode: MaterialDecalColorMode::Off,
            decal_color_mode_raw: None,
            skin_value_mode: MaterialSkinValueMode::None,
            character_scroll_variant: MaterialCharacterScrollVariant::None,
            character_scroll_variant_raw: None,
            character_scroll_slot0: [1.0, 1.0, 0.0, 0.0],
            character_scroll_slot1: [1.0, 1.0, 0.0, 0.0],
            lightshaft_type: MaterialLightShaftType::None,
            lightshaft_type_raw: None,
            transparency: 0.0,
            water_deep_color: [0.3529, 0.372_549, 0.3921, 1.0],
            water_refraction_color: [0.4117, 0.4313, 0.4509, 1.0],
            water_whitecap_color: [0.4509, 0.4705, 0.4901, 0.3],
            river_whitecap: None,
            water_optics: None,
            lip_roughness_scale: 0.7,
            alpha_aperture: 2.0,
            alpha_offset: 0.0,
            vertex_alpha_to_one: 0.0,
            shadow_alpha_threshold: 0.5,
            glass_ior: 1.0,
            glass_thickness_max: 0.01,
            toon_bands: 0,
            toon_ramp_texture: None,
            crest_texture: None,
            vertical_fog: None,
            vertex_color_emissive: false,
            bg_surface: None,
            crystal_env_blend: 0.0,
            normal_scale: 1.0,
            multi_normal_scale: 1.0,
            detail_normal_scale: 1.0,
            multi_detail_normal_scale: 1.0,
            tile_index: 0.0,
            tile_alpha: 1.0,
            tile_scale: [16.0, 16.0],
            toon_index: 0.0,
            toon_light_scale: 2.0,
            toon_light_spec_aperture: 50.0,
            toon_reflection_scale: 2.5,
            toon_spec_index: 4.0e-45,
            sheen_rate: 0.0,
            sheen_tint_rate: 0.0,
            sheen_aperture: 1.0,
            sphere_map_index: 0.0,
            detail_id: 0.0,
            multi_detail_id: 0.0,
            detail_color: [0.5, 0.5, 0.5, 1.0],
            multi_detail_color: [0.5, 0.5, 0.5, 1.0],
            detail_color_strength: [0.3; 4],
            shader_diffuse_color: [1.0, 1.0, 1.0, 1.0],
            shader_multi_diffuse_color: [1.0, 1.0, 1.0, 1.0],
            shader_emissive_color: [0.0, 0.0, 0.0, 1.0],
            shader_multi_emissive_color: [0.0, 0.0, 0.0, 1.0],
            outline_color: [0.0, 0.0, 0.0, 1.0],
            outline_width: 0.0,
            specular_color_mask: [1.0, 1.0, 1.0, 1.0],
            ssao_mask: 1.0,
            ambient_occlusion_mask: None,
            texture_mip_bias: 0.0,
            tile_mip_bias_offset: 0.0,
            shadow_pos_offset: 0.0,
            vertex_movement_scale: 1.0,
            vertex_movement_max_length: 1.0,
            detail_color_uv_scale: [4.0, 4.0, 4.0, 4.0],
            detail_normal_uv_scale: [4.0, 4.0, 4.0, 4.0],
            uv_scroll: [0.0, 0.0, 0.0, 0.0],
            color_uv_scale: [1.0; 4],
            normal_uv_scale: [1.0; 4],
            specular_uv_scale: [1.0; 4],
            white_eye_color: [1.0, 1.0, 1.0, 0.0],
            iris_ring_color: [1.0, 1.0, 1.0, 1.0],
            iris_ring_emissive_intensity: 0.25,
            iris_ring_uv_radius: [0.158, 0.174],
            iris_ring_uv_fade_width: [0.04, 0.02],
            lightshaft_color: [1.0, 1.0, 1.0, 1.0],
            lightshaft_tex_anim: [0.0, 0.0, 0.0, 0.0],
            lightshaft_tex_u: [1.0, 0.0, 0.0, 0.0],
            lightshaft_tex_v: [0.0, 1.0, 0.0, 0.0],
            lightshaft_ray: [0.0, 0.0, 0.0, 0.0],
            lightshaft_angle_clip: 0.0,
            lightshaft_near_clip: 0.25,
            opacity: 1.0,
            render_backfaces: true,
            apply_vertex_color: false,
            has_color_dye_table: false,
            color_dye_table: None,
            color_table_rows: None,
            staining_application: None,
            character_colors: None,
            texture_arrays: ModelMaterialTextureArrays::default(),
            fallback_color: [1.0, 1.0, 1.0],
            diffuse_color: [1.0, 1.0, 1.0],
            specular_color: [1.0, 1.0, 1.0],
            emissive_color: [0.0, 0.0, 0.0],
            roughness: 0.5,
            metalness: 0.0,
            texture_indices: Vec::new(),
            base_color_texture: None,
            colorset_diffuse_texture: None,
            secondary_base_color_texture: None,
            normal_texture: None,
            secondary_normal_texture: None,
            mask_texture: None,
            skin_diffuse_texture: None,
            skin_normal_texture: None,
            skin_mask_texture: None,
            material_map_texture: None,
            multi_map_texture: None,
            specular_texture: None,
            secondary_specular_texture: None,
            emissive_texture: None,
            environment_texture: None,
            catchlight_texture: None,
            material_properties_texture: None,
            tile_properties_texture: None,
            sheen_properties_texture: None,
            sphere_properties_texture: None,
            tile_matrix_texture: None,
            index_texture: None,
            water_wave_texture: None,
            water_wave1_texture: None,
            water_whitecap_texture: None,
            water_caustics_texture: None,
            wrinkle_mask_texture: None,
        }
    }

    fn test_model_mesh(category: Option<&str>, material_slot: usize) -> ModelMesh {
        ModelMesh {
            lod: Default::default(),
            path: "test.mdl".to_string(),
            part_index: 0,
            mesh_category: category.map(str::to_string),
            submesh: None,
            shape_influences: Vec::new(),
            shape_targets: Vec::new(),
            material_index: material_slot as u16,
            material_slot,
            material_name: "test".to_string(),
            color: [1.0, 1.0, 1.0],
            bone_table: None,
            vertices: Vec::new(),
            indices: Vec::new(),
        }
    }

    fn test_array_texture(kind: ModelTextureKind, array_size: u16) -> ModelTexture {
        ModelTexture {
            path: "array.tex".to_string(),
            kind,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width: 1,
            height: array_size,
            array_size,
            array_layer_height: 1,
            rgba: vec![128; usize::from(array_size) * 4],
            rgba_f32: None,
            bc: None,
        }
    }

    fn test_model_vertex() -> ModelVertex {
        ModelVertex {
            position: [0.0, 0.0, 0.0],
            blend_weights: None,
            blend_indices: None,
            normal: [0.0, 1.0, 0.0],
            uv0: [0.0, 0.0],
            uv1: [0.0, 0.0],
            uv2: [0.0, 0.0],
            uv3: [0.0, 0.0],
            texcoord2: None,
            texcoord5: None,
            bitangent: [1.0, 0.0, 0.0, 1.0],
            normal1: None,
            bitangent1: None,
            color: [1.0, 1.0, 1.0, 1.0],
            color1: None,
            flow0: None,
            flow1: None,
        }
    }

    fn test_model_submesh_info() -> ModelSubmeshInfo {
        ModelSubmeshInfo {
            index: 2,
            table_index: 4,
            imc_attribute_mask: None,
            attribute_index_mask: 0x0000_0005,
            attribute_index_mask_hex: "0x00000005".to_string(),
            attribute_names: vec!["attr_a".to_string(), "attr_c".to_string()],
            bone_start_index: 6,
            bone_count: 2,
        }
    }

    fn test_shape_info(index: usize) -> ModelShapeInfo {
        let shape_index_mask = 1_u32 << index;
        ModelShapeInfo {
            index,
            name: Some(format!("shape_{index}")),
            shape_index_mask,
            shape_index_mask_hex: format!("0x{shape_index_mask:08X}"),
            shape_mesh_index: index + 10,
            shape_value_count: index as u32 + 1,
        }
    }

    fn rows_with_two_pairs() -> Vec<ColorTableRowColors> {
        // 行对 0: 纯红 <-> 纯绿；行对 1: 纯蓝 <-> 纯蓝（带 emissive）
        vec![
            ColorTableRowColors {
                diffuse: [1.0, 0.0, 0.0],
                emissive: [0.0, 0.0, 0.0],
                tile_alpha: 1.0,
                ..Default::default()
            },
            ColorTableRowColors {
                diffuse: [0.0, 1.0, 0.0],
                emissive: [0.0, 0.0, 0.0],
                tile_alpha: 0.5,
                ..Default::default()
            },
            ColorTableRowColors {
                diffuse: [0.0, 0.0, 1.0],
                emissive: [1.0, 0.0, 0.0],
                tile_alpha: 1.0,
                ..Default::default()
            },
            ColorTableRowColors {
                diffuse: [0.0, 0.0, 1.0],
                emissive: [1.0, 0.0, 0.0],
                tile_alpha: 1.0,
                ..Default::default()
            },
        ]
    }

    #[test]
    fn color_table_bake_rejects_oversized_index_texture() {
        let pixels = MAX_COLOR_TABLE_BAKE_PIXELS + 1;
        assert!(bake_color_table_maps(&rows_with_two_pairs(), &vec![0; pixels * 4]).is_none());
    }

    #[test]
    fn bake_selects_row_pair_from_red_channel() {
        // 两个像素: R=0 → 行对 0, R=255 → 行对 1；G=0 → 插值因子 1，完全取 B 行
        let id_rgba = [0, 0, 0, 255, 255, 0, 0, 255];
        let baked = bake_color_table_maps(&rows_with_two_pairs(), &id_rgba).expect("bake");

        // 像素 0: 行对 0 的 B 行，纯绿
        assert_eq!(&baked.diffuse_rgba[0..4], &[0, 255, 0, 255]);
        // 像素 1: 纯蓝
        assert_eq!(&baked.diffuse_rgba[4..8], &[0, 0, 255, 255]);
        // 行对 1 有 emissive → 生成 emissive 贴图
        let emissive = baked.emissive_rgba.expect("emissive map");
        assert_eq!(&emissive[4..8], &[255, 0, 0, 255]);
    }

    #[test]
    fn bake_uses_inverted_green_as_ab_interpolation_factor() {
        // R=0 → 行对 0；G=255 → 插值因子 0，完全取偶数 A 行 (纯红)
        let id_rgba = [0, 255, 0, 255];
        let baked = bake_color_table_maps(&rows_with_two_pairs(), &id_rgba).expect("bake");
        assert_eq!(&baked.diffuse_rgba[0..4], &[255, 0, 0, 255]);
        // 全部像素 emissive 为 0 → 无 emissive 贴图
        assert!(baked.emissive_rgba.is_none());
    }

    #[test]
    fn bake_keeps_diffuse_alpha_opaque_when_tile_alpha_varies() {
        // TileAlpha 属于 tile 属性，不是 diffuse/material alpha。
        let id_rgba = [0, 128, 0, 255];
        let baked = bake_color_table_maps(&rows_with_two_pairs(), &id_rgba).expect("bake");
        assert_eq!(baked.diffuse_rgba[3], 255);
    }

    #[test]
    fn bake_uses_anisotropy_for_specular_alpha() {
        let rows = vec![
            ColorTableRowColors {
                specular: [1.0, 1.0, 1.0],
                anisotropy: 0.1,
                specular_strength: 0.2,
                ..Default::default()
            },
            ColorTableRowColors {
                specular: [1.0, 1.0, 1.0],
                anisotropy: 0.25,
                specular_strength: 0.75,
                ..Default::default()
            },
        ];
        let id_rgba = [0, 255, 0, 255];
        let baked = bake_color_table_maps(&rows, &id_rgba).expect("bake");

        assert_eq!(baked.specular_rgba[3], 26);
        assert_eq!(baked.material_rgba[3], 51);
    }

    #[test]
    fn bake_preserves_hdr_material_properties_float_payload() {
        let rows = vec![
            ColorTableRowColors {
                metalness: 1.0,
                roughness: 0.5,
                gloss_strength: 193.375,
                specular_strength: 100.0,
                ..Default::default()
            },
            ColorTableRowColors {
                metalness: 0.25,
                roughness: 0.75,
                gloss_strength: 2.0,
                specular_strength: 4.0,
                ..Default::default()
            },
        ];
        let baked = bake_color_table_maps(&rows, &[0, 255, 0, 255]).expect("bake");

        assert_eq!(baked.material_rgba, vec![255, 128, 255, 255]);
        assert_eq!(baked.material_rgba_f32, vec![[1.0, 0.5, 193.375, 100.0]]);
        assert_eq!(
            baked.material_ab_rgba_f32,
            vec![[1.0, 0.5, 193.375, 100.0], [0.25, 0.75, 2.0, 4.0]]
        );
    }

    #[test]
    fn bake_preserves_meddletools_extra_color_table_ramps() {
        let rows = vec![
            ColorTableRowColors {
                tile_index: 8.0,
                tile_alpha: 0.25,
                sheen_rate: 0.1,
                sheen_tint: 0.2,
                sheen_aperture: 0.3,
                sphere_index: 32.0,
                sphere_mask: 0.4,
                tile_matrix: [0.1, 0.2, 0.3, 0.4],
                ..Default::default()
            },
            ColorTableRowColors {
                tile_index: 16.0,
                tile_alpha: 0.75,
                sheen_rate: 0.25,
                sheen_tint: 0.5,
                sheen_aperture: 0.75,
                sphere_index: 128.0,
                sphere_mask: 0.25,
                tile_matrix: [1.0, 0.75, 0.5, 0.25],
                ..Default::default()
            },
        ];
        let id_rgba = [0, 255, 0, 255];
        let baked = bake_color_table_maps(&rows, &id_rgba).expect("bake");

        assert_eq!(&baked.tile_properties_rgba[0..4], &[32, 64, 255, 255]);
        assert_eq!(
            baked.tile_properties_ab_rgba,
            vec![32, 64, 255, 255, 64, 191, 255, 255]
        );
        assert_eq!(&baked.sheen_properties_rgba[0..4], &[26, 51, 77, 255]);
        assert_eq!(baked.sheen_properties_rgba_f32, vec![[0.1, 0.2, 0.3, 1.0]]);
        assert_eq!(&baked.sphere_properties_rgba[0..4], &[32, 102, 255, 255]);
        assert_eq!(
            baked.sphere_properties_rgba_f32,
            vec![[32.0 / 255.0, 0.4, 1.0, 1.0]]
        );
        assert_eq!(&baked.tile_matrix_rgba[0..4], &[26, 51, 77, 102]);
        assert_eq!(
            baked.tile_matrix_ab_rgba_f32,
            vec![[0.1, 0.2, 0.3, 0.4], [1.0, 0.75, 0.5, 0.25]]
        );
    }

    #[test]
    fn bake_preserves_hdr_sheen_aptitude_in_float_payload() {
        let rows = vec![
            ColorTableRowColors {
                sheen_aperture: 4.0,
                ..Default::default()
            },
            ColorTableRowColors::default(),
        ];
        let baked = bake_color_table_maps(&rows, &[0, 255, 0, 255]).expect("bake");

        assert_eq!(&baked.sheen_properties_rgba[0..4], &[0, 0, 255, 255]);
        assert_eq!(baked.sheen_properties_rgba_f32, vec![[0.0, 0.0, 4.0, 1.0]]);
    }

    #[test]
    fn bake_preserves_hdr_diffuse_in_float_payload() {
        let rows = vec![
            ColorTableRowColors {
                diffuse: [6.7929688, 2.0, 0.5],
                ..Default::default()
            },
            ColorTableRowColors::default(),
        ];
        let baked = bake_color_table_maps(&rows, &[0, 255, 0, 255]).expect("bake");

        assert_eq!(&baked.diffuse_rgba[0..4], &[255, 255, 188, 255]);
        assert_eq!(baked.diffuse_rgba_f32, vec![[6.7929688, 2.0, 0.5, 1.0]]);
        assert_eq!(
            baked.diffuse_ab_rgba_f32,
            vec![[6.7929688, 2.0, 0.5, 1.0], [0.0, 0.0, 0.0, 1.0]]
        );
    }

    #[test]
    fn bake_preserves_hdr_anisotropy_in_specular_float_payload() {
        let rows = vec![
            ColorTableRowColors {
                specular: [0.25, 0.5, 0.75],
                anisotropy: 7.0,
                ..Default::default()
            },
            ColorTableRowColors::default(),
        ];
        let baked = bake_color_table_maps(&rows, &[0, 255, 0, 255]).expect("bake");

        assert_eq!(baked.specular_rgba[3], 255);
        assert_eq!(baked.specular_rgba_f32, vec![[0.25, 0.5, 0.75, 7.0]]);
        assert_eq!(
            baked.specular_ab_rgba_f32,
            vec![[0.25, 0.5, 0.75, 7.0], [0.0, 0.0, 0.0, 0.0]]
        );
    }

    #[test]
    fn bake_preserves_hdr_emissive_in_float_payload() {
        let rows = vec![
            ColorTableRowColors {
                emissive: [61.46875, 2.0, 0.5],
                ..Default::default()
            },
            ColorTableRowColors::default(),
        ];
        let baked = bake_color_table_maps(&rows, &[0, 255, 0, 255]).expect("bake");

        assert_eq!(
            baked.emissive_rgba_f32,
            Some(vec![[61.46875, 2.0, 0.5, 1.0]])
        );
        assert_eq!(
            baked.emissive_ab_rgba_f32,
            Some(vec![[61.46875, 2.0, 0.5, 1.0], [0.0, 0.0, 0.0, 1.0]])
        );
    }

    #[test]
    fn bake_preserves_tile_matrix_float_values() {
        let rows = vec![
            ColorTableRowColors {
                tile_matrix: [2.0, -0.5, 0.25, 1.5],
                ..Default::default()
            },
            ColorTableRowColors {
                tile_matrix: [0.0, 0.0, 0.0, 0.0],
                ..Default::default()
            },
        ];
        let id_rgba = [0, 255, 0, 255];

        let baked = bake_color_table_maps(&rows, &id_rgba).expect("bake");

        assert_eq!(&baked.tile_matrix_rgba[0..4], &[255, 0, 64, 255]);
        assert_eq!(baked.tile_matrix_rgba_f32, vec![[2.0, -0.5, 0.25, 1.5]]);
        assert_eq!(
            baked.tile_matrix_ab_rgba_f32,
            vec![[2.0, -0.5, 0.25, 1.5], [0.0; 4]]
        );
    }

    #[test]
    fn bake_packs_tile_ramp_ab_texels_per_source_pixel() {
        let rows = vec![
            ColorTableRowColors {
                tile_index: 8.0,
                tile_alpha: 0.25,
                tile_matrix: [1.0, 2.0, 3.0, 4.0],
                ..Default::default()
            },
            ColorTableRowColors {
                tile_index: 16.0,
                tile_alpha: 0.75,
                tile_matrix: [5.0, 6.0, 7.0, 8.0],
                ..Default::default()
            },
        ];
        let baked =
            bake_color_table_maps(&rows, &[0, 0, 0, 255, 0, 255, 0, 255]).expect("two-pixel bake");

        assert_eq!(
            baked.tile_properties_ab_rgba,
            vec![
                32, 64, 0, 255, 64, 191, 0, 255, 32, 64, 255, 255, 64, 191, 255, 255,
            ]
        );
        assert_eq!(
            baked.tile_matrix_ab_rgba_f32,
            vec![
                [1.0, 2.0, 3.0, 4.0],
                [5.0, 6.0, 7.0, 8.0],
                [1.0, 2.0, 3.0, 4.0],
                [5.0, 6.0, 7.0, 8.0],
            ]
        );
    }

    #[test]
    fn bake_maps_dawntrail_pair_steps() {
        // 32 行 = 16 个行对，R 通道以 17 为步长；第 8 对应取行 16
        let mut rows = vec![ColorTableRowColors::default(); 32];
        rows[16] = ColorTableRowColors {
            diffuse: [1.0, 1.0, 1.0],
            emissive: [0.0, 0.0, 0.0],
            tile_alpha: 1.0,
            ..Default::default()
        };
        rows[17] = rows[16];
        let id_rgba = [8 * 17, 0, 0, 255];
        let baked = bake_color_table_maps(&rows, &id_rgba).expect("bake");
        assert_eq!(&baked.diffuse_rgba[0..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn bake_accepts_noisy_dawntrail_pair_steps() {
        let mut rows = vec![ColorTableRowColors::default(); 32];
        rows[4] = ColorTableRowColors {
            diffuse: [1.0, 1.0, 1.0],
            ..Default::default()
        };
        rows[5] = rows[4];

        let id_rgba = [30, 0, 0, 255, 34, 0, 0, 255];
        let baked = bake_color_table_maps(&rows, &id_rgba).expect("bake");

        assert_eq!(&baked.diffuse_rgba[0..4], &[255, 255, 255, 255]);
        assert_eq!(&baked.diffuse_rgba[4..8], &[255, 255, 255, 255]);
    }

    #[test]
    fn bake_maps_legacy_pair_steps() {
        // 16 行 Legacy ColorTable = 8 个行对，R=255 选择最后一对的偶数行 14。
        let mut rows = vec![ColorTableRowColors::default(); 16];
        rows[14] = ColorTableRowColors {
            diffuse: [1.0, 1.0, 1.0],
            ..Default::default()
        };
        rows[15] = ColorTableRowColors {
            diffuse: [1.0, 0.0, 0.0],
            ..Default::default()
        };

        let id_rgba = [255, 0, 0, 255, 255, 255, 0, 255];
        let baked = bake_color_table_maps(&rows, &id_rgba).expect("bake");

        assert_eq!(&baked.diffuse_rgba[0..4], &[255, 0, 0, 255]);
        assert_eq!(&baked.diffuse_rgba[4..8], &[255, 255, 255, 255]);
    }

    #[test]
    fn bake_rejects_invalid_input() {
        assert!(bake_color_table_maps(&[], &[0, 0, 0, 255]).is_none());
        let rows = rows_with_two_pairs();
        assert!(bake_color_table_maps(&rows, &[0, 0, 0]).is_none());
    }

    #[test]
    fn linear_to_srgb_u8_matches_powf_reference_with_zero_lsb_error() {
        let reference = |v: f32| (linear_to_srgb(v).clamp(0.0, 1.0) * 255.0).round() as u8;

        for edge in [
            f32::NEG_INFINITY,
            -1.0,
            -0.0001,
            -0.0,
            0.0,
            f32::MIN_POSITIVE,
            0.003_130_7,
            0.003_130_8,
            0.003_130_9,
            1.0,
            1.5,
            f32::INFINITY,
            f32::NAN,
        ] {
            assert_eq!(
                linear_to_srgb_u8(edge),
                reference(edge),
                "mismatch at edge value {edge:?}"
            );
        }

        // Dense 16-bit linear sweep over [0, 1].
        for i in 0..=65536u32 {
            let v = i as f32 / 65536.0;
            assert_eq!(
                linear_to_srgb_u8(v),
                reference(v),
                "mismatch at dense sample {v} (bits=0x{:08x})",
                v.to_bits()
            );
        }

        // Check every LUT bin boundary and +/- 32 ULPs around every rounding threshold.
        let lut = LinearToSrgbU8Lut::get();
        for &threshold_bits in &lut.thresholds[..255] {
            let start = threshold_bits.saturating_sub(32);
            let end = threshold_bits.saturating_add(32).min(LinearToSrgbU8Lut::ONE_BITS);
            for bits in start..=end {
                let v = f32::from_bits(bits);
                assert_eq!(
                    linear_to_srgb_u8(v),
                    reference(v),
                    "mismatch near threshold bits=0x{bits:08x} ({v})"
                );
            }
        }
        for bin in 0..LinearToSrgbU8Lut::BIN_COUNT {
            let b0 = ((LinearToSrgbU8Lut::BASE_BIN + bin as u32) << 16)
                .max(LinearToSrgbU8Lut::MIN_POW_BITS);
            let b1 = (b0 + 0xffff).min(LinearToSrgbU8Lut::ONE_BITS);
            for bits in [b0, b0 + 1, b0 + 0x7fff, b1.saturating_sub(1), b1] {
                let v = f32::from_bits(bits);
                assert_eq!(
                    linear_to_srgb_u8(v),
                    reference(v),
                    "mismatch at bin {bin} bits=0x{bits:08x} ({v})"
                );
            }
        }
    }

    #[test]
    fn bake_color_table_ab_maps_matches_full_bake_bit_for_bit() {
        let mut rows = Vec::with_capacity(32);
        for i in 0..32usize {
            let t = i as f32 / 31.0;
            rows.push(ColorTableRowColors {
                diffuse: [(t * 0.93).min(1.0), (1.0 - t * 0.77).max(0.0), (t * t).min(1.0)],
                specular: [0.15 + 0.75 * t, 0.25 + 0.5 * (1.0 - t), 0.1 + 0.8 * (t * 0.5)],
                emissive: if i == 5 { [0.45, 0.12, 0.88] } else { [0.0; 3] },
                metalness: t,
                roughness: 1.0 - t * 0.8,
                gloss_strength: (t * 0.6).min(1.0),
                specular_strength: 0.2 + 0.8 * t,
                anisotropy: 0.1 + 0.85 * (1.0 - t),
                tile_index: (i as f32 * 2.0).min(63.0),
                tile_alpha: t * 0.9,
                sheen_rate: t * 0.7,
                sheen_tint: 1.0 - t * 0.5,
                sheen_aperture: 0.3 + 0.5 * t,
                sphere_index: (i as f32 * 7.0).min(255.0),
                sphere_mask: t,
                scroll_slot: (i % 4) as f32 / 3.0,
                tile_matrix: [0.5 + 0.5 * t, 0.25 * t, 0.75 * (1.0 - t), 1.0 - 0.5 * t],
                ..Default::default()
            });
        }

        // Cover all 256 blend values (including 0, 1..254, 255) across varied pair bytes.
        let mut id_rgba = Vec::with_capacity(256 * 16 * 4);
        for pair_step in 0..16u8 {
            let r = pair_step.saturating_mul(17);
            for g in 0..=255u8 {
                id_rgba.extend_from_slice(&[r, g, 0, 255]);
            }
        }

        let full = bake_color_table_maps(&rows, &id_rgba).expect("full bake");
        let ab = bake_color_table_ab_maps(&rows, &id_rgba, true).expect("ab bake");

        assert_eq!(ab.diffuse_ab_rgba, full.diffuse_ab_rgba);
        assert_eq!(ab.diffuse_ab_rgba_f32, full.diffuse_ab_rgba_f32);
        assert_eq!(ab.specular_ab_rgba, full.specular_ab_rgba);
        assert_eq!(ab.specular_ab_rgba_f32, full.specular_ab_rgba_f32);
        assert_eq!(ab.material_ab_rgba, full.material_ab_rgba);
        assert_eq!(ab.material_ab_rgba_f32, full.material_ab_rgba_f32);
        assert_eq!(ab.tile_properties_ab_rgba, full.tile_properties_ab_rgba);
        assert_eq!(ab.sheen_properties_ab_rgba, full.sheen_properties_ab_rgba);
        assert_eq!(ab.sheen_properties_ab_rgba_f32, full.sheen_properties_ab_rgba_f32);
        assert_eq!(ab.sphere_properties_ab_rgba, full.sphere_properties_ab_rgba);
        assert_eq!(ab.sphere_properties_ab_rgba_f32, full.sphere_properties_ab_rgba_f32);
        assert_eq!(ab.tile_matrix_ab_rgba, full.tile_matrix_ab_rgba);
        assert_eq!(ab.tile_matrix_ab_rgba_f32, full.tile_matrix_ab_rgba_f32);
        assert_eq!(ab.emissive_ab_rgba, full.emissive_ab_rgba);
        assert_eq!(ab.emissive_ab_rgba_f32, full.emissive_ab_rgba_f32);

        let ab_no_emissive = bake_color_table_ab_maps(&rows, &id_rgba, false).expect("ab no emissive");
        assert!(ab_no_emissive.emissive_ab_rgba.is_none());
        assert!(ab_no_emissive.emissive_ab_rgba_f32.is_none());
    }

    #[test]
    fn packed_weapon_model_uses_body_then_variant_order() {
        let model = PackedModelId::from_raw(4_301_653_969);
        assert_eq!(model.model_id, 2001);
        assert_eq!(model.body_id, 102);
        assert_eq!(model.variant_id, 1);
        assert_eq!(
            weapon_model_candidate_paths(model)
                .first()
                .map(String::as_str),
            Some("chara/weapon/w2001/obj/body/b0102/model/w2001b0102.mdl")
        );
    }

    #[test]
    fn equipment_style_fist_adds_default_human_glove_candidate() {
        let model = PackedModelId::from_raw(0x0000_0000_0001_2276);

        assert!(is_equipment_style_glove_model(model));
        assert_eq!(model.model_id, 8_822);
        assert_eq!(model.body_id, 1);
        assert_eq!(model.variant_id, 0);
        assert_eq!(
            weapon_model_candidate_paths(model)
                .last()
                .map(String::as_str),
            Some("chara/equipment/e8822/model/c0101e8822_glv.mdl")
        );
    }

    #[test]
    fn weapon_material_candidates_include_material_name_weapon_root() {
        // 有些双手武器的副手 MDL 放在 w0387，但材质名仍引用主手 w0337 的文件。
        // 不能只在副手自身 material 目录里查，否则会 fallback 成米色。
        let model = PackedModelId {
            raw: 0,
            model_id: 387,
            variant_id: 1,
            body_id: 1,
        };
        let candidates = weapon_material_candidate_paths(
            model,
            "chara/weapon/w0387/obj/body/b0001/model/w0387b0001.mdl",
            "/mt_w0337b0001_a.mtrl",
            None,
        );

        assert!(candidates.contains(
            &"chara/weapon/w0387/obj/body/b0001/material/v0001/mt_w0337b0001_a.mtrl".to_string()
        ));
        assert!(candidates.contains(
            &"chara/weapon/w0337/obj/body/b0001/material/v0001/mt_w0337b0001_a.mtrl".to_string()
        ));
    }

    #[test]
    fn equipment_glove_material_candidates_include_human_body_root() {
        let model = PackedModelId::from_raw(0x0000_0000_0001_2276);
        let candidates = weapon_material_candidate_paths(
            model,
            "chara/equipment/e8822/model/c0101e8822_glv.mdl",
            "/mt_c0101b0001_a.mtrl",
            None,
        );

        assert!(candidates.iter().any(|path| {
            path == "chara/human/c0101/obj/body/b0001/material/v0001/mt_c0101b0001_a.mtrl"
        }));
    }

    #[test]
    fn packed_equipment_model_uses_set_then_variant_order() {
        // 商城拳套的 raw：quad[0]=套装 8822，quad[1]=IMC 子集（材质版本）1，
        // quad[2]==0 是装备与武器位段语义的分界。
        let model = PackedEquipmentModelId::from_raw(0x0000_0000_0001_2276);
        assert_eq!(model.set_id, 8_822);
        assert_eq!(model.variant_id, 1);
    }

    #[test]
    fn equipment_model_candidates_prefer_requested_race_with_fallback() {
        let model = PackedEquipmentModelId::from_raw(0x0000_0000_0001_2276);
        let slot = equipment_slot_info(5).expect("glv slot");

        // 高地女（c0401）沿骨变形树回退：c0401 → c0201（中原女）→ c0101。
        let candidates = equipment_model_candidate_paths(model, slot, 401);
        assert_eq!(
            candidates,
            vec![
                "chara/equipment/e8822/model/c0401e8822_glv.mdl".to_string(),
                "chara/equipment/e8822/model/c0201e8822_glv.mdl".to_string(),
                "chara/equipment/e8822/model/c0101e8822_glv.mdl".to_string(),
            ]
        );

        let candidates =
            equipment_model_candidate_paths(model, slot, EQUIPMENT_MODEL_FALLBACK_RACE_ID);
        assert_eq!(
            candidates,
            vec!["chara/equipment/e8822/model/c0101e8822_glv.mdl".to_string()]
        );

        assert!(
            equipment_model_candidate_paths(PackedEquipmentModelId::default(), slot, 101)
                .is_empty()
        );
    }

    #[test]
    fn equipment_model_race_candidates_follow_deform_tree() {
        // 树根与直挂男系：自身 → c0101。
        assert_eq!(equipment_model_race_candidates(101), vec![101]);
        assert_eq!(equipment_model_race_candidates(1301), vec![1301, 101]);
        assert_eq!(equipment_model_race_candidates(1701), vec![1701, 101]);
        // 中原女 → 中原男。
        assert_eq!(equipment_model_race_candidates(201), vec![201, 101]);
        // 女系各族经中原女（c0201）再到树根：敖龙女/高地女/维埃拉女。
        assert_eq!(equipment_model_race_candidates(1401), vec![1401, 201, 101]);
        assert_eq!(equipment_model_race_candidates(401), vec![401, 201, 101]);
        assert_eq!(equipment_model_race_candidates(1801), vec![1801, 201, 101]);
        // 拉拉女经拉拉男；硌狮男经鲁加男。
        assert_eq!(equipment_model_race_candidates(1201), vec![1201, 1101, 101]);
        assert_eq!(equipment_model_race_candidates(1501), vec![1501, 901, 101]);
        // 未知/NPC race code：自身 + 树根兜底。
        assert_eq!(equipment_model_race_candidates(9104), vec![9104, 101]);
        assert_eq!(equipment_model_race_candidates(0), vec![101]);
    }

    #[test]
    fn equipment_slot_info_covers_model_slots_only() {
        assert_eq!(
            equipment_slot_info(3),
            Some(EquipmentSlotInfo {
                abbreviation: "met",
                is_accessory: false,
            })
        );
        assert_eq!(
            equipment_slot_info(12),
            Some(EquipmentSlotInfo {
                abbreviation: "rir",
                is_accessory: true,
            })
        );
        // 腰带没有模型，武器槽与组合槽位不走装备路径。
        assert_eq!(equipment_slot_info(6), None);
        assert_eq!(equipment_slot_info(1), None);
        assert_eq!(equipment_slot_info(16), None);
    }

    #[test]
    fn accessory_model_candidates_use_accessory_root() {
        let model = PackedEquipmentModelId::from_raw(123);
        let slot = equipment_slot_info(9).expect("ear slot");
        assert_eq!(
            equipment_model_candidate_paths(model, slot, 101),
            vec!["chara/accessory/a0123/model/c0101a0123_ear.mdl".to_string()]
        );
    }

    #[test]
    fn equipment_material_candidates_use_variant_then_default_versions() {
        let model = PackedEquipmentModelId {
            raw: 0,
            set_id: 123,
            variant_id: 2,
        };
        let candidates = equipment_material_candidate_paths(
            model,
            "chara/equipment/e0123/model/c0101e0123_top.mdl",
            "/mt_c0101e0123_top_a.mtrl",
        );

        assert_eq!(
            candidates,
            vec![
                "chara/equipment/e0123/material/v0002/mt_c0101e0123_top_a.mtrl".to_string(),
                "chara/equipment/e0123/material/v0001/mt_c0101e0123_top_a.mtrl".to_string(),
                "chara/equipment/e0123/material/mt_c0101e0123_top_a.mtrl".to_string(),
            ]
        );
    }

    #[test]
    fn equipment_material_candidates_follow_material_file_set_id() {
        // 材质名引用其他套装时（共享材质），按文件名里的套装 id 反推根目录。
        let model = PackedEquipmentModelId {
            raw: 0,
            set_id: 123,
            variant_id: 1,
        };
        let candidates = equipment_material_candidate_paths(
            model,
            "chara/equipment/e0123/model/c0101e0123_top.mdl",
            "/mt_c0101e0456_top_a.mtrl",
        );

        assert!(candidates.contains(
            &"chara/equipment/e0456/material/v0001/mt_c0101e0456_top_a.mtrl".to_string()
        ));
    }

    #[test]
    fn equipment_material_candidates_include_skin_root() {
        let model = PackedEquipmentModelId {
            raw: 0,
            set_id: 123,
            variant_id: 1,
        };
        let candidates = equipment_material_candidate_paths(
            model,
            "chara/equipment/e0123/model/c0101e0123_glv.mdl",
            "/mt_c0101b0001_a.mtrl",
        );

        assert!(candidates.iter().any(|path| {
            path == "chara/human/c0101/obj/body/b0001/material/v0001/mt_c0101b0001_a.mtrl"
        }));
    }

    #[test]
    fn accessory_material_candidates_use_accessory_root() {
        let model = PackedEquipmentModelId {
            raw: 0,
            set_id: 321,
            variant_id: 1,
        };
        let candidates = equipment_material_candidate_paths(
            model,
            "chara/accessory/a0321/model/c0101a0321_rir.mdl",
            "mt_c0101a0321_rir_a.mtrl",
        );

        assert!(candidates.contains(
            &"chara/accessory/a0321/material/v0001/mt_c0101a0321_rir_a.mtrl".to_string()
        ));
    }
}
