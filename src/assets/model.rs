use serde::{Deserialize, Serialize};

use crate::assets::character_make::CharacterAppearanceColors;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalogPackage {
    pub generated_at: String,
    pub game_version: String,
    pub source: String,
    pub counts: ModelCatalogCounts,
    #[serde(default)]
    pub stains: Vec<Stain>,
    pub items: Vec<ModelCatalogItem>,
}

pub const MODEL_CATALOG_SCHEMA_REVISION: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelCatalogCounts {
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
pub struct ModelCatalogItem {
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

impl ModelCatalogItem {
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

/// Resolve the actual head MDL after equipment and race fallback.
pub(crate) fn helmet_set(path: &str) -> Option<u16> {
    let path = path.split('#').next()?;
    let (set, file) = path.strip_prefix("chara/equipment/e")?.split_once("/model/")?;
    if !file.ends_with("_met.mdl") { return None; }
    set.parse().ok()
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
    /// Runtime g_MaterialParameterDynamic selector. Offline MTRL data has no
    /// actor-side selector, so use the primary channel unless supplied.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub dynamic_material_selector: u8,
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
    pub transparency: f32,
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
    #[serde(default = "default_material_normal_scale")]
    pub normal_scale: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader_types: Option<Box<crate::assets::formats::spm::ShaderTypes>>,
    #[serde(default)]
    pub shader_type: Option<u8>,
    #[serde(default = "default_material_shader_diffuse_color")]
    pub shader_diffuse_color: [f32; 4],
    #[serde(default = "default_material_shader_emissive_color")]
    pub shader_emissive_color: [f32; 4],
    #[serde(default = "default_material_ssao_mask")]
    pub ssao_mask: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ambient_occlusion_mask: Option<f32>,
    #[serde(default)]
    pub texture_mip_bias: f32,
    #[serde(default)]
    pub shadow_pos_offset: f32,
    #[serde(default)]
    pub uv_scroll: [f32; 4],
    #[serde(default = "default_material_opacity")]
    pub opacity: f32,
    #[serde(default = "default_render_backfaces")]
    pub render_backfaces: bool,
    #[serde(default)]
    pub apply_vertex_color: bool,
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
    #[serde(default)]
    pub normal_texture: Option<usize>,
    #[serde(default)]
    pub mask_texture: Option<usize>,
    #[serde(default)]
    pub specular_texture: Option<usize>,
    #[serde(default)]
    pub emissive_texture: Option<usize>,
    #[serde(flatten)]
    pub package: MaterialPackageFields,
}

/// Lossless storage for the original flat JSON schema. Some packages include
/// unused constants which must survive an inspector round trip.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MaterialPackageFields {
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
    #[serde(default = "default_material_glass_ior")]
    pub glass_ior: f32,
    #[serde(default = "default_material_glass_thickness_max")]
    pub glass_thickness_max: f32,
    #[serde(default)]
    pub vertex_color_emissive: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_surface: Option<BgSurfaceParameters>,
    /// Multi-layer terrain splat (4 or 8 vertex-weighted layers in detail arrays + macro normal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain_splat: Option<TerrainSplatParams>,
    /// crystal.shpk material buffer byte 356 (0xEEF5665F).
    #[serde(default)]
    pub crystal_env_blend: f32,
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
    pub shader_multi_diffuse_color: [f32; 4],
    #[serde(default = "default_material_shader_emissive_color")]
    pub shader_multi_emissive_color: [f32; 4],
    #[serde(default = "default_material_outline_color")]
    pub outline_color: [f32; 4],
    #[serde(default)]
    pub outline_width: f32,
    #[serde(default = "default_material_specular_color_mask")]
    pub specular_color_mask: [f32; 4],
    #[serde(default)]
    pub tile_mip_bias_offset: f32,
    #[serde(default = "default_material_vertex_movement")]
    pub vertex_movement_scale: f32,
    #[serde(default = "default_material_vertex_movement")]
    pub vertex_movement_max_length: f32,
    #[serde(default = "default_material_detail_uv_scale")]
    pub detail_color_uv_scale: [f32; 4],
    #[serde(default = "default_material_detail_uv_scale")]
    pub detail_normal_uv_scale: [f32; 4],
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
    /// iris.shpk 材质覆写角膜环色（`0x58DE06E2` / `cb0[5].xyz`，全零表示无覆写，走 OptionColor）。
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
    /// iris.shpk cb0[8].zw (0x1A60F60E): 眼白受肤色调制权重 [暗肤权重, 亮肤权重]。
    #[serde(default)]
    pub iris_white_eye_skin_mod: [f32; 2],
    /// iris.shpk cb0[13].w (0x29253809): mask.r 通道将 OptionColor 混入虹膜基色的权重。
    #[serde(default)]
    pub iris_option_color_mix: f32,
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
    /// Min/max G for each indexed pair, computed once so restaining need not scan texels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_table_coverage: Option<ColorTableCoverage>,
    /// STM overrides only. The original rows remain immutable for dye reset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stained_color_table_rows: Option<Vec<ColorTableRowColors>>,
    #[serde(default)]
    pub secondary_base_color_texture: Option<usize>,
    #[serde(default)]
    pub secondary_normal_texture: Option<usize>,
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
    pub secondary_specular_texture: Option<usize>,
    #[serde(default)]
    pub environment_texture: Option<usize>,
    /// Explicit `g_SamplerCatchlight` (`0xFEA0F3D2`) texture used by
    /// `characterscroll.shpk` (2D scroll source) and `characterreflection.shpk`
    /// (view-space normal MatCap reflection map).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catchlight_texture: Option<usize>,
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

/// The render-facing material has one package. Derive it on demand so edits to
/// the public asset fields (including the shader package) cannot leave stale
/// family flags in an asset, an inspector preview or a prepared draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MaterialKind<'a> {
    CharacterPbr(CharacterPbrParams<'a>),
    CharacterOrganic(OrganicParams<'a>),
    EnvironmentBg(BgParams<'a>),
    Optical(OpticalParams<'a>),
    Special(SpecialParams<'a>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CharacterPbrParams<'a> {
    pub shader: CharacterShader,
    pub rows: Option<&'a [ColorTableRowColors]>,
    pub crest: Option<usize>,
    pub multi_map: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CharacterShader {
    Standard,
    Toon(usize),
    Transparency,
    Stockings,
    Scroll {
        slots: [[f32; 4]; 2],
        catchlight: Option<usize>,
    },
    Reflection {
        catchlight: Option<usize>,
    },
    Tattoo(MaterialDecalColorMode),
    Occlusion,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OrganicParams<'a> {
    Skin {
        wrinkle: Option<(usize, usize)>,
        paint: Option<usize>,
        lip_roughness: f32,
    },
    Hair {
        colors: Option<&'a ModelMaterialCharacterColors>,
    },
    Iris {
        ring_color: [f32; 4],
        reflection: Option<usize>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BgParams<'a> {
    pub crest: Option<usize>,
    pub surface: Option<&'a BgSurfaceParameters>,
    pub secondary: [Option<usize>; 3],
    pub scroll: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OpticalParams<'a> {
    Water {
        optics: Option<&'a WaterOptics>,
        second_wave: Option<usize>,
        whitecap: Option<usize>,
    },
    Glass {
        ior: f32,
        thickness: f32,
        rows: Option<&'a [ColorTableRowColors]>,
    },
    Crystal {
        environment: Option<usize>,
        blend: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SpecialParams<'a> {
    LightShaft { ray: [f32; 4], color: [f32; 4] },
    VerticalFog(Option<&'a VerticalFogMaterial>),
}

impl ModelMaterial {
    /// Remap all internal indices into `LoadedModel::textures` through `map`.
    /// Used when merging modular actor body and equipment slot components into
    /// a single deduplicated model texture table.
    pub(crate) fn remap_texture_indices(&mut self, map: &[usize]) {
        let remap = |slot: &mut Option<usize>| {
            if let Some(index) = slot {
                if let Some(&mapped) = map.get(*index) {
                    *index = mapped;
                }
            }
        };
        for index in &mut self.texture_indices {
            if let Some(&mapped) = map.get(*index) {
                *index = mapped;
            }
        }
        self.texture_indices.sort_unstable();
        self.texture_indices.dedup();
        remap(&mut self.base_color_texture);
        remap(&mut self.normal_texture);
        remap(&mut self.mask_texture);
        remap(&mut self.specular_texture);
        remap(&mut self.emissive_texture);
        remap(&mut self.package.toon_ramp_texture);
        remap(&mut self.package.crest_texture);
        if let Some(colors) = &mut self.package.character_colors {
            remap(&mut colors.decal_texture);
        }
        remap(&mut self.package.texture_arrays.tile_normal);
        remap(&mut self.package.texture_arrays.tile_orb);
        remap(&mut self.package.texture_arrays.detail_diffuse);
        remap(&mut self.package.texture_arrays.detail_normal);
        remap(&mut self.package.texture_arrays.sphere_map);
        remap(&mut self.package.secondary_base_color_texture);
        remap(&mut self.package.secondary_normal_texture);
        remap(&mut self.package.skin_diffuse_texture);
        remap(&mut self.package.skin_normal_texture);
        remap(&mut self.package.skin_mask_texture);
        remap(&mut self.package.material_map_texture);
        remap(&mut self.package.multi_map_texture);
        remap(&mut self.package.secondary_specular_texture);
        remap(&mut self.package.environment_texture);
        remap(&mut self.package.catchlight_texture);
        remap(&mut self.package.index_texture);
        remap(&mut self.package.water_wave_texture);
        remap(&mut self.package.water_wave1_texture);
        remap(&mut self.package.water_whitecap_texture);
        remap(&mut self.package.water_caustics_texture);
        remap(&mut self.package.wrinkle_mask_texture);
    }

    pub fn kind(&self) -> MaterialKind<'_> {
        use CharacterShader as C;
        use MaterialShaderFamily as F;
        let family = material_shader_family(self.shader_package_name.as_deref());
        match family {
            F::Skin => MaterialKind::CharacterOrganic(OrganicParams::Skin {
                wrinkle: self.secondary_normal_texture.zip(self.wrinkle_mask_texture),
                paint: self.character_colors.as_ref().and_then(|c| c.decal_texture),
                lip_roughness: self.lip_roughness_scale,
            }),
            F::Hair => MaterialKind::CharacterOrganic(OrganicParams::Hair {
                colors: self.character_colors.as_ref(),
            }),
            F::Iris => MaterialKind::CharacterOrganic(OrganicParams::Iris {
                ring_color: self.iris_ring_color,
                reflection: self.texture_arrays.sphere_map,
            }),
            F::Bg | F::BgUvScroll => MaterialKind::EnvironmentBg(BgParams {
                crest: self
                    .crest_texture
                    .filter(|_| self.shader_package_name.as_deref() == Some("bgcrestchange.shpk")),
                surface: self.bg_surface.as_ref(),
                secondary: [
                    self.secondary_base_color_texture,
                    self.secondary_normal_texture,
                    self.secondary_specular_texture,
                ],
                scroll: family == F::BgUvScroll,
            }),
            F::Water => MaterialKind::Optical(OpticalParams::Water {
                optics: self.water_optics.as_ref(),
                second_wave: self.water_wave1_texture,
                whitecap: self.water_whitecap_texture,
            }),
            F::CharacterGlass => MaterialKind::Optical(OpticalParams::Glass {
                ior: self.glass_ior,
                thickness: self.glass_thickness_max,
                rows: self.active_color_table(),
            }),
            F::Crystal => MaterialKind::Optical(OpticalParams::Crystal {
                environment: self.environment_texture,
                blend: self.crystal_env_blend,
            }),
            F::LightShaft => MaterialKind::Special(SpecialParams::LightShaft {
                ray: self.lightshaft_ray,
                color: self.lightshaft_color,
            }),
            F::VerticalFog => {
                MaterialKind::Special(SpecialParams::VerticalFog(self.vertical_fog.as_ref()))
            }
            family => {
                let shader = match family {
                    F::CharacterStockings => C::Stockings,
                    F::CharacterTransparency => C::Transparency,
                    F::CharacterScroll => C::Scroll {
                        slots: [self.character_scroll_slot0, self.character_scroll_slot1],
                        catchlight: self.catchlight_texture,
                    },
                    F::CharacterReflection => C::Reflection {
                        catchlight: self.catchlight_texture.or(self.base_color_texture),
                    },
                    F::CharacterTattoo => C::Tattoo(self.decal_color_mode),
                    F::CharacterOcclusion => C::Occlusion,
                    F::Unknown => C::Unknown,
                    _ => self
                        .toon_ramp_texture
                        .filter(|_| self.toon_bands == 0)
                        .map_or(C::Standard, C::Toon),
                };
                MaterialKind::CharacterPbr(CharacterPbrParams {
                    shader,
                    rows: self.active_color_table(),
                    crest: self.crest_texture,
                    multi_map: self.multi_map_texture,
                })
            }
        }
    }
}

// Field access compatibility for consumers editing the historic flat asset.
// The tag is derived from shader_package_name, never stored a second time.
impl std::ops::Deref for ModelMaterial {
    type Target = MaterialPackageFields;
    fn deref(&self) -> &Self::Target {
        &self.package
    }
}
impl std::ops::DerefMut for ModelMaterial {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.package
    }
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

/// 4-layer (`COLOR0.rgba`) or 8-layer (`COLOR0.rgba` + `COLOR1.rgba`) terrain splat
/// blending backed by `detail_diffuse_array` and `detail_normal_array`, combined with
/// a plate-scale macro normal and far-field macro transition.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerrainSplatParams {
    /// Active layer count: clamped to 4 or 8.
    pub layer_count: u8,
    /// UV repeat scale for tiled terrain layers.
    pub tile_scale: f32,
    /// RNM macro normal blend strength (0.0..=1.0).
    pub macro_normal_strength: f32,
    /// Camera distance range `[near, far]` (meters) fading fine layers into macro color/normal.
    pub far_blend_range: [f32; 2],
}

impl Default for TerrainSplatParams {
    fn default() -> Self {
        Self {
            layer_count: 4,
            tile_scale: 4.0,
            macro_normal_strength: 1.0,
            far_blend_range: [50.0, 120.0],
        }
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
        // bgprop(家具/物件简单 PBR)、bgcrestchange(纹章)与 terrain.shpk(地形板块)
        // 消费与 bg.shpk 相同的 PBR 通道(specmap.G→roughness、B→metallic)与双层/细节/宏观噪声管线,
        // 并入 Bg 家族走同一渲染路径。
        "bg.shpk" | "bgcolorchange.shpk" | "bgprop.shpk" | "bgcrestchange.shpk" | "terrain.shpk" => {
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

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ColorTableCoverage([[u8; 2]; 16]);

impl ColorTableCoverage {
    pub(crate) fn from_index(rows: usize, rgba: &[u8]) -> Self {
        let mut ranges = [[255, 0]; 16];
        let last = (rows / 2).saturating_sub(1).min(15);
        for pixel in rgba.chunks_exact(4) {
            let pair = (usize::from(pixel[0]) * last + 127) / 255;
            let [lo, hi] = &mut ranges[pair];
            *lo = (*lo).min(pixel[1]);
            *hi = (*hi).max(pixel[1]);
        }
        Self(ranges)
    }

    // The blend is affine, so each channel reaches its maximum at an endpoint.
    #[cfg(test)]
    pub(crate) fn emits(&self, rows: &[ColorTableRowColors]) -> bool {
        rows.chunks_exact(2).zip(self.0).any(|(pair, [lo, hi])| {
            lo <= hi && [lo, hi].into_iter().any(|g| {
                let t = 1. - f32::from(g) / 255.;
                (0..3).any(|i| {
                    let a = pair[0].emissive[i];
                    a + (pair[1].emissive[i] - a) * t > 0.001
                })
            })
        })
    }
}

impl ModelMaterial {
    pub(crate) fn has_emission_map(&self) -> bool {
        self.emissive_texture.is_some() || self.active_color_table().is_some()
    }

    pub(crate) fn active_color_table(&self) -> Option<&[ColorTableRowColors]> {
        self.index_texture?;
        self.stained_color_table_rows
            .as_deref()
            .or(self.color_table_rows.as_deref())
            .filter(|rows| (2..=32).contains(&rows.len()) && rows.len() % 2 == 0)
    }
}

fn material_extra_lighting_inputs(
    material: Option<&ModelMaterial>,
    textures: &[ModelTexture],
) -> (bool, bool) {
    let Some(material) = material else {
        return (false, false);
    };
    let sheen = material_scalar_differs(material.sheen_rate, 0.0)
        || material
            .active_color_table()
            .is_some_and(|rows| rows.iter().any(|r| r.sheen_rate.abs() > 0.000_001));
    (sheen, material_has_sphere_input(material, textures))
}

pub(crate) fn material_has_sphere_input(
    material: &ModelMaterial,
    textures: &[ModelTexture],
) -> bool {
    (material_shader_family(material.shader_package_name.as_deref()) == MaterialShaderFamily::Iris
        && material.sphere_map_index >= 0.0)
        || (material
            .index_texture
            .and_then(|i| textures.get(i))
            .is_some()
            && material
                .active_color_table()
                .is_some_and(|rows| rows.iter().any(|r| r.sphere_mask.abs() > 0.000_001)))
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
        uses_color_table: texture_bindings.index.is_some(),
        uses_tile: material.is_some_and(|m| m.active_color_table().is_some()),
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
    [0.0, 0.0, 0.0, 0.0]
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
    #[serde(default)]
    pub shader_index: u8,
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
            shader_index: 0,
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
        // 少年/少女（BodyType 4，human.pbd 实测链：全部经 c0104 → c0101）。
        204 | 504 | 604 | 804 | 1304 | 1404 => &[race_id, 104, 101],
        104 => &[104, 101],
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

/// Canonical numeric `equip_slot_category` values for wearable equipment models.
///
/// Values `3..=12` match retail FFXIV `EquipSlotCategory` EXD rows (`12` defaults to
/// the right ring `rir` for backward compatibility). Independent left-ring (`24`, `ril`)
/// and 7.0 Dawntrail facewear/glasses (`100`, `met` geometry mounted independently of
/// headgear slot `3`) use dedicated non-overlapping categories above EXD row `23`.
pub const EQUIP_SLOT_CATEGORY_HEAD: u32 = 3;
pub const EQUIP_SLOT_CATEGORY_BODY: u32 = 4;
pub const EQUIP_SLOT_CATEGORY_HANDS: u32 = 5;
pub const EQUIP_SLOT_CATEGORY_LEGS: u32 = 7;
pub const EQUIP_SLOT_CATEGORY_FEET: u32 = 8;
pub const EQUIP_SLOT_CATEGORY_EARS: u32 = 9;
pub const EQUIP_SLOT_CATEGORY_NECK: u32 = 10;
pub const EQUIP_SLOT_CATEGORY_WRISTS: u32 = 11;
pub const EQUIP_SLOT_CATEGORY_RING_RIGHT: u32 = 12;
pub const EQUIP_SLOT_CATEGORY_RING_LEFT: u32 = 24;
pub const EQUIP_SLOT_CATEGORY_FACEWEAR: u32 = 100;

/// Returns `true` for the independent 7.0 facewear/glasses slot (`100`).
pub fn is_facewear_equip_slot_category(category: u32) -> bool {
    category == EQUIP_SLOT_CATEGORY_FACEWEAR
}

/// Resolve a canonical slot name or common alias (case-insensitive) into its
/// numeric `equip_slot_category`.
pub fn equipment_slot_category_from_name(name: &str) -> Option<u32> {
    match name.trim().to_ascii_lowercase().as_str() {
        "met" | "head" => Some(EQUIP_SLOT_CATEGORY_HEAD),
        "top" | "body" => Some(EQUIP_SLOT_CATEGORY_BODY),
        "glv" | "hands" | "hand" => Some(EQUIP_SLOT_CATEGORY_HANDS),
        "dwn" | "legs" | "leg" => Some(EQUIP_SLOT_CATEGORY_LEGS),
        "sho" | "feet" | "foot" => Some(EQUIP_SLOT_CATEGORY_FEET),
        "ear" | "ears" | "earring" => Some(EQUIP_SLOT_CATEGORY_EARS),
        "nek" | "neck" | "necklace" => Some(EQUIP_SLOT_CATEGORY_NECK),
        "wrs" | "wrist" | "wrists" | "bracelet" => Some(EQUIP_SLOT_CATEGORY_WRISTS),
        "rir" | "ring" | "rightring" | "right_ring" | "ringr" | "ring_r" => {
            Some(EQUIP_SLOT_CATEGORY_RING_RIGHT)
        }
        "ril" | "leftring" | "left_ring" | "ringl" | "ring_l" => {
            Some(EQUIP_SLOT_CATEGORY_RING_LEFT)
        }
        "facewear" | "glasses" => Some(EQUIP_SLOT_CATEGORY_FACEWEAR),
        _ => None,
    }
}

/// Canonical short slot key for a supported `equip_slot_category`.
pub fn equipment_slot_name(category: u32) -> Option<&'static str> {
    match category {
        EQUIP_SLOT_CATEGORY_HEAD => Some("met"),
        EQUIP_SLOT_CATEGORY_BODY => Some("top"),
        EQUIP_SLOT_CATEGORY_HANDS => Some("glv"),
        EQUIP_SLOT_CATEGORY_LEGS => Some("dwn"),
        EQUIP_SLOT_CATEGORY_FEET => Some("sho"),
        EQUIP_SLOT_CATEGORY_EARS => Some("ear"),
        EQUIP_SLOT_CATEGORY_NECK => Some("nek"),
        EQUIP_SLOT_CATEGORY_WRISTS => Some("wrs"),
        EQUIP_SLOT_CATEGORY_RING_RIGHT => Some("rir"),
        EQUIP_SLOT_CATEGORY_RING_LEFT => Some("ril"),
        EQUIP_SLOT_CATEGORY_FACEWEAR => Some("facewear"),
        _ => None,
    }
}

/// 有 3D 模型的装备槽位：模型/材质文件名中的槽位缩写与路径根类型。
///
/// 依据 xivModdingFramework `Mdl.SlotAbbreviationDictionary` 与
/// `ItemType.GetItemRootFolder`：头/身/手/腿/脚与 7.0 面饰（100）在
/// `chara/equipment/e####` 下，饰品在 `chara/accessory/a####` 下。腰带（6）自
/// 6.0 起没有模型；组合槽位（15/16/18/20-23）覆盖多个槽位的模型，暂不支持；
/// 右手戒指使用 12（`rir`，默认兼容旧调用），左手戒指使用 24（`ril`），
/// 7.0 面饰/眼镜使用 100（挂载 `_met.mdl` 但与头盔槽 3 互不冲突且不触发头部 EQP）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EquipmentSlotInfo {
    pub abbreviation: &'static str,
    pub is_accessory: bool,
}

pub fn equipment_slot_info(category: u32) -> Option<EquipmentSlotInfo> {
    let (abbreviation, is_accessory) = match category {
        EQUIP_SLOT_CATEGORY_HEAD | EQUIP_SLOT_CATEGORY_FACEWEAR => ("met", false),
        EQUIP_SLOT_CATEGORY_BODY => ("top", false),
        EQUIP_SLOT_CATEGORY_HANDS => ("glv", false),
        EQUIP_SLOT_CATEGORY_LEGS => ("dwn", false),
        EQUIP_SLOT_CATEGORY_FEET => ("sho", false),
        EQUIP_SLOT_CATEGORY_EARS => ("ear", true),
        EQUIP_SLOT_CATEGORY_NECK => ("nek", true),
        EQUIP_SLOT_CATEGORY_WRISTS => ("wrs", true),
        EQUIP_SLOT_CATEGORY_RING_RIGHT => ("rir", true),
        EQUIP_SLOT_CATEGORY_RING_LEFT => ("ril", true),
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
#[path = "model_tests.rs"]
mod model_tests;
