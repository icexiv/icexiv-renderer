#[cfg(test)]
use crate::assets::resource::{block_on_ready, SyncResource};
use super::material::push_loaded_path;
use super::material::{MaterialColorSummary, add_unique_index, brighter_color};
use super::material_diagnostics::MaterialSamplerLogicalRole;
use super::mtrl_adapter::ParsedColorTable;
use super::{
    BG_DETAIL_DIFFUSE_ARRAY_PATH, BG_DETAIL_NORMAL_ARRAY_PATH, CHARACTER_TILE_NORMAL_ARRAY_PATH,
    CHARACTER_TILE_ORB_ARRAY_PATH,
};
use crate::assets::model::{
    ColorTableRowColors, MaterialCharacterScrollVariant, MaterialDecalColorMode,
    MaterialDrawDepthMode, MaterialFlowMode, MaterialLightShaftType, MaterialLightingMode,
    MaterialShaderFamily, MaterialSkinValueMode, MaterialSpecularType, MaterialSubColorMode,
    MaterialValueMode, ModelMaterialTextureArrays, ModelTextureTexelLayout,
    MaterialAlphaMode, MaterialRenderMode, ModelMaterial, ModelTexture,
    ModelTextureKind,
};
use crate::assets::resource::AsyncResource;

#[derive(Default)]
pub(super) struct WeaponTextureSet {
    pub(super) indices: Vec<usize>,
    pub(super) base_color: Option<usize>,
    pub(super) colorset_diffuse: Option<usize>,
    pub(super) secondary_base_color: Option<usize>,
    pub(super) normal: Option<usize>,
    pub(super) secondary_normal: Option<usize>,
    pub(super) mask: Option<usize>,
    pub(super) skin_diffuse: Option<usize>,
    pub(super) skin_normal: Option<usize>,
    pub(super) skin_mask: Option<usize>,
    pub(super) material_map: Option<usize>,
    pub(super) multi_map: Option<usize>,
    pub(super) specular: Option<usize>,
    pub(super) secondary_specular: Option<usize>,
    pub(super) emissive: Option<usize>,
    pub(super) environment: Option<usize>,
    pub(super) catchlight: Option<usize>,
    pub(super) material_properties: Option<usize>,
    pub(super) tile_properties: Option<usize>,
    pub(super) sheen_properties: Option<usize>,
    pub(super) sphere_properties: Option<usize>,
    pub(super) tile_matrix: Option<usize>,
    pub(super) index: Option<usize>,
    pub(super) wrinkle_mask: Option<usize>,
    pub(super) water_wave: Option<usize>,
    pub(super) water_wave1: Option<usize>,
    pub(super) water_whitecap: Option<usize>,
    pub(super) has_alpha: bool,
}

pub(super) fn apply_color_table_index_fallback(
    set: &mut WeaponTextureSet,
    fallback_index_texture: Option<usize>,
    textures: &[ModelTexture],
) {
    if set.index.is_some() {
        return;
    }
    let Some(texture_index) = fallback_index_texture.filter(|texture_index| {
        textures
            .get(*texture_index)
            .is_some_and(|texture| texture.kind == ModelTextureKind::Index)
    }) else {
        return;
    };

    set.index = Some(texture_index);
    add_unique_index(&mut set.indices, texture_index);
}

pub(super) fn assign_weapon_texture_slot(
    set: &mut WeaponTextureSet,
    texture_index: usize,
    texture: &ModelTexture,
    logical_role: Option<MaterialSamplerLogicalRole>,
) {
    use MaterialSamplerLogicalRole as Role;

    match logical_role {
        Some(Role::BaseColor) => {
            set.base_color.get_or_insert(texture_index);
            set.has_alpha |= texture_has_alpha(texture);
        }
        Some(Role::SecondaryBaseColor) => {
            set.secondary_base_color.get_or_insert(texture_index);
            set.has_alpha |= texture_has_alpha(texture);
        }
        Some(Role::Normal) => {
            set.normal.get_or_insert(texture_index);
        }
        Some(Role::SecondaryNormal) => {
            set.secondary_normal.get_or_insert(texture_index);
        }
        Some(Role::WrinklesMask) => { set.wrinkle_mask = Some(texture_index); }
        Some(Role::Mask) => {
            set.mask.get_or_insert(texture_index);
        }
        Some(Role::SkinDiffuse) => {
            set.skin_diffuse.get_or_insert(texture_index);
        }
        Some(Role::SkinNormal) => {
            set.skin_normal.get_or_insert(texture_index);
        }
        Some(Role::SkinMask) => {
            set.skin_mask.get_or_insert(texture_index);
        }
        Some(Role::MaterialMap) => {
            set.material_map.get_or_insert(texture_index);
        }
        Some(Role::MultiMap) => {
            set.multi_map.get_or_insert(texture_index);
        }
        Some(Role::Specular) => {
            set.specular.get_or_insert(texture_index);
        }
        Some(Role::SecondarySpecular) => {
            set.secondary_specular.get_or_insert(texture_index);
        }
        Some(Role::Emissive) => {
            set.emissive.get_or_insert(texture_index);
        }
        Some(Role::Index) => {
            set.index.get_or_insert(texture_index);
        }
        Some(Role::Environment) => {
            set.environment.get_or_insert(texture_index);
        }
        Some(Role::Catchlight) => {
            set.catchlight.get_or_insert(texture_index);
        }
        Some(Role::WaterWave) => {
            set.water_wave.get_or_insert(texture_index);
        }
        Some(Role::WaterWaveSecondary) => {
            set.water_wave1.get_or_insert(texture_index);
        }
        Some(Role::WaterWhitecap) => {
            set.water_whitecap.get_or_insert(texture_index);
        }
        None => assign_weapon_texture_slot_from_kind(set, texture_index, texture),
    }
}

fn assign_weapon_texture_slot_from_kind(
    set: &mut WeaponTextureSet,
    texture_index: usize,
    texture: &ModelTexture,
) {
    match texture.kind {
        ModelTextureKind::BaseColor => {
            set.base_color.get_or_insert(texture_index);
            if texture_alpha_affects_material_transparency(texture) {
                set.has_alpha = true;
            }
        }
        ModelTextureKind::SecondaryBaseColor => {
            set.secondary_base_color.get_or_insert(texture_index);
            if texture_alpha_affects_material_transparency(texture) {
                set.has_alpha = true;
            }
        }
        ModelTextureKind::Normal => {
            set.normal.get_or_insert(texture_index);
        }
        ModelTextureKind::SecondaryNormal => {
            set.secondary_normal.get_or_insert(texture_index);
        }
        ModelTextureKind::Mask => {
            set.mask.get_or_insert(texture_index);
        }
        ModelTextureKind::MaterialMap => {
            set.material_map.get_or_insert(texture_index);
        }
        ModelTextureKind::MultiMap => {
            set.multi_map.get_or_insert(texture_index);
        }
        ModelTextureKind::Specular => {
            set.specular.get_or_insert(texture_index);
        }
        ModelTextureKind::SecondarySpecular => {
            set.secondary_specular.get_or_insert(texture_index);
        }
        ModelTextureKind::Emissive => {
            set.emissive.get_or_insert(texture_index);
        }
        ModelTextureKind::Environment => {
            set.environment.get_or_insert(texture_index);
        }
        ModelTextureKind::MaterialProperties => {
            set.material_properties.get_or_insert(texture_index);
        }
        ModelTextureKind::TileProperties => {
            set.tile_properties.get_or_insert(texture_index);
        }
        ModelTextureKind::SheenProperties => {
            set.sheen_properties.get_or_insert(texture_index);
        }
        ModelTextureKind::SphereProperties => {
            set.sphere_properties.get_or_insert(texture_index);
        }
        ModelTextureKind::TileMatrixProperties => {
            set.tile_matrix.get_or_insert(texture_index);
        }
        ModelTextureKind::Index => {
            set.index.get_or_insert(texture_index);
        }
        ModelTextureKind::WaterWave => {
            set.water_wave.get_or_insert(texture_index);
        }
        ModelTextureKind::WaterWaveSecondary => {
            set.water_wave1.get_or_insert(texture_index);
        }
        ModelTextureKind::WaterWhitecap => {
            set.water_whitecap.get_or_insert(texture_index);
        }
        ModelTextureKind::TileNormalArray
        | ModelTextureKind::TileOrbArray
        | ModelTextureKind::DetailDiffuseArray
        | ModelTextureKind::DetailNormalArray
        | ModelTextureKind::SphereMapArray
        | ModelTextureKind::Other => {}
    }
}

pub(super) struct BakedWeaponTextureIndices {
    pub(super) base_color: usize,
    pub(super) specular: usize,
    pub(super) material_properties: usize,
    pub(super) tile_properties: usize,
    pub(super) sheen_properties: usize,
    pub(super) sphere_properties: usize,
    pub(super) tile_matrix: usize,
    pub(super) emissive: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColorTableDiffuseComposition {
    Replace,
    Multiply,
}

pub(super) fn color_table_diffuse_composition(
    shader_family: MaterialShaderFamily,
    uses_compatibility_values: bool,
) -> ColorTableDiffuseComposition {
    // These are the packages MeddleTools maps to its character.shpk node group.
    let uses_character_compatibility_gate = matches!(
        shader_family,
        MaterialShaderFamily::Character
            | MaterialShaderFamily::CharacterStockings
            | MaterialShaderFamily::CharacterGlass
            | MaterialShaderFamily::CharacterTransparency
            | MaterialShaderFamily::CharacterScroll
    );
    if uses_character_compatibility_gate && uses_compatibility_values {
        ColorTableDiffuseComposition::Multiply
    } else if uses_character_compatibility_gate {
        ColorTableDiffuseComposition::Replace
    } else {
        ColorTableDiffuseComposition::Multiply
    }
}

fn texture_has_alpha(texture: &ModelTexture) -> bool {
    if !texture.rgba.is_empty() {
        return texture.rgba.chunks_exact(4).any(|pixel| pixel[3] < 250);
    }
    texture
        .bc
        .as_ref()
        .is_some_and(crate::assets::texture_decode::bc_has_alpha)
}

pub(super) fn texture_alpha_affects_material_transparency(texture: &ModelTexture) -> bool {
    matches!(
        texture.kind,
        ModelTextureKind::BaseColor | ModelTextureKind::SecondaryBaseColor
    ) && texture_has_alpha(texture)
}

pub(super) fn refresh_texture_set_alpha(
    set: &mut WeaponTextureSet,
    textures: &[ModelTexture],
) {
    set.has_alpha = set
        .base_color
        .and_then(|index| textures.get(index))
        .is_some_and(texture_alpha_affects_material_transparency)
        || set
            .secondary_base_color
            .and_then(|index| textures.get(index))
            .is_some_and(texture_alpha_affects_material_transparency);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ResolvedColorTableBase {
    pub(super) base_color: usize,
    /// `Multiply` composition with a real diffuse: the renderer samples the
    /// diffuse at its own resolution and multiplies it by this ColorTable ramp
    /// in the shader instead of baking a colorset-resolution composite.
    pub(super) colorset_diffuse: Option<usize>,
}

pub(super) fn resolve_color_table_base_texture(
    base_index: Option<usize>,
    colorset_index: usize,
    composition: ColorTableDiffuseComposition,
) -> ResolvedColorTableBase {
    match (base_index, composition) {
        (Some(base_index), ColorTableDiffuseComposition::Multiply) => ResolvedColorTableBase {
            base_color: base_index,
            colorset_diffuse: Some(colorset_index),
        },
        _ => ResolvedColorTableBase {
            base_color: colorset_index,
            colorset_diffuse: None,
        },
    }
}

pub(super) fn push_or_replace_baked_texture(
    textures: &mut Vec<ModelTexture>,
    path: String,
    kind: ModelTextureKind,
    width: u16,
    height: u16,
    rgba: Vec<u8>,
) -> usize {
    push_or_replace_baked_texture_with_float_channels(
        textures, path, kind, width, height, rgba, None,
    )
}

pub(super) fn push_or_replace_baked_texture_with_float_channels(
    textures: &mut Vec<ModelTexture>,
    path: String,
    kind: ModelTextureKind,
    width: u16,
    height: u16,
    rgba: Vec<u8>,
    rgba_f32: Option<Vec<[f32; 4]>>,
) -> usize {
    if let Some(index) = textures.iter().position(|texture| texture.path == path) {
        textures[index] = ModelTexture {
            path,
            kind,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width,
            height,
            array_size: 1,
            array_layer_height: height,
            rgba,
            rgba_f32,
            bc: None,
        };
        return index;
    }

    let index = textures.len();
    textures.push(ModelTexture {
        path,
        kind,
        cube_mips: Vec::new(),
        texel_layout: ModelTextureTexelLayout::Standard,
        width,
        height,
        array_size: 1,
        array_layer_height: height,
        rgba,
        rgba_f32,
        bc: None,
    });
    index
}

pub(super) fn weapon_color_table_rows(
    color_table: &ParsedColorTable,
) -> Option<Vec<ColorTableRowColors>> {
    match color_table {
        ParsedColorTable::DawntrailColorTable(table) => Some(
            table
                .rows
                .iter()
                .map(|row| ColorTableRowColors {
                    diffuse: row.diffuse_color,
                    specular: row.specular_color,
                    emissive: row.emissive_color,
                    scalar3: row.unknown3,
                    // physis still exposes these Dawntrail fields with placeholder names.
                    // Meddle names them GlossStrength and SpecularStrength respectively.
                    gloss_strength: row.unknown1,
                    specular_strength: row.unknown2,
                    roughness: row.roughness,
                    metalness: row.metalness,
                    anisotropy: row.anisotropy,
                    tile_alpha: row.tile_alpha,
                    tile_index: dawntrail_tile_index(row.tile_set),
                    sheen_rate: row.sheen_rate,
                    sheen_tint: row.sheen_tint,
                    sheen_aperture: row.sheen_aperture,
                    sphere_index: dawntrail_sphere_index(row.sphere_index),
                    sphere_mask: row.sphere_mask,
                    scroll_slot: row.unknown8,
                    tile_matrix: [
                        row.material_repeat[0],
                        row.material_repeat[1],
                        row.material_skew[0],
                        row.material_skew[1],
                    ],
                })
                .collect(),
        ),
        ParsedColorTable::LegacyColorTable(table) => Some(
            table
                .rows
                .iter()
                .map(|row| ColorTableRowColors {
                    diffuse: row.diffuse_color,
                    specular: row.specular_color,
                    emissive: row.emissive_color,
                    gloss_strength: row.gloss_strength,
                    specular_strength: row.specular_strength,
                    tile_index: dawntrail_tile_index(row.tile_set),
                    tile_matrix: [
                        row.material_repeat_x,
                        row.material_skew[0],
                        row.material_skew[1],
                        row.material_repeat_y,
                    ],
                    ..Default::default()
                })
                .collect(),
        ),
        ParsedColorTable::OpaqueColorTable(_) => None,
    }
}

pub(super) fn dawntrail_tile_index(tile_set: u16) -> f32 {
    half_to_f32(tile_set) * 64.0
}

fn dawntrail_sphere_index(sphere_index: u16) -> f32 {
    half_to_f32(sphere_index)
}

fn half_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = (bits >> 10) & 0x1f;
    let mantissa = u32::from(bits & 0x03ff);
    let value = match exponent {
        0 => {
            if mantissa == 0 {
                sign
            } else {
                let mut mantissa = mantissa;
                let mut exponent = -14_i32;
                while (mantissa & 0x0400) == 0 {
                    mantissa <<= 1;
                    exponent -= 1;
                }
                mantissa &= 0x03ff;
                let exponent = u32::try_from(exponent + 127).unwrap_or(0);
                sign | (exponent << 23) | (mantissa << 13)
            }
        }
        0x1f => sign | 0x7f80_0000 | (mantissa << 13),
        _ => {
            let exponent = u32::from(exponent) + 112;
            sign | (exponent << 23) | (mantissa << 13)
        }
    };
    f32::from_bits(value)
}

pub(super) fn choose_fallback_base_texture(
    indices: &[usize],
    textures: &[ModelTexture],
) -> Option<usize> {
    indices.iter().copied().find(|index| {
        textures
            .get(*index)
            .is_some_and(|texture| texture.kind == ModelTextureKind::Other)
    })
}

pub(super) fn preview_emissive_color(
    emissive: [f32; 3],
    texture_set: &WeaponTextureSet,
) -> [f32; 3] {
    let scale = if texture_set.emissive.is_some() {
        1.0
    } else if texture_set.mask.is_some() {
        0.25
    } else {
        0.0
    };
    [
        emissive[0].clamp(0.0, 4.0) * scale,
        emissive[1].clamp(0.0, 4.0) * scale,
        emissive[2].clamp(0.0, 4.0) * scale,
    ]
}

pub(super) fn summarize_material_colors(
    rows: Option<&[ColorTableRowColors]>,
    fallback: [f32; 3],
) -> MaterialColorSummary {
    let mut diffuse = ColorAccumulator::default();
    let mut specular = ColorAccumulator::default();
    let mut emissive = [0.0; 3];
    let mut roughness_total = 0.0;
    let mut metalness_total = 0.0;
    let mut physical_rows = 0_u32;

    for row in rows.unwrap_or_default() {
        diffuse.add_nonzero(row.diffuse);
        specular.add_nonzero(row.specular);
        emissive = brighter_color(emissive, row.emissive);
        if row.roughness.is_finite() && row.metalness.is_finite() {
            roughness_total += row.roughness.clamp(0.0, 1.0);
            metalness_total += row.metalness.clamp(0.0, 1.0);
            physical_rows += 1;
        }
    }

    MaterialColorSummary {
        diffuse: diffuse.average().unwrap_or(fallback),
        specular: specular.average().unwrap_or([0.45, 0.45, 0.45]),
        emissive,
        roughness: if physical_rows == 0 {
            0.5
        } else {
            roughness_total / physical_rows as f32
        },
        metalness: if physical_rows == 0 {
            0.0
        } else {
            metalness_total / physical_rows as f32
        },
    }
}

#[derive(Default)]
struct ColorAccumulator {
    total: [f32; 3],
    count: u32,
}

impl ColorAccumulator {
    pub(super) fn add_nonzero(&mut self, color: [f32; 3]) {
        if color.iter().any(|value| value.abs() > 0.0001) {
            for (slot, value) in self.total.iter_mut().zip(color) {
                *slot += value;
            }
            self.count += 1;
        }
    }

    pub(super) fn average(&self) -> Option<[f32; 3]> {
        (self.count != 0).then(|| {
            [
                self.total[0] / self.count as f32,
                self.total[1] / self.count as f32,
                self.total[2] / self.count as f32,
            ]
        })
    }
}

pub(super) fn fallback_weapon_material(
    slot: usize,
    material_index: u16,
    name: String,
    fallback: [f32; 3],
) -> ModelMaterial {
    ModelMaterial {
        slot,
        material_index,
        name,
        path: None,
        reference_fallback: None,
        shader_package_name: None,
        render_mode: MaterialRenderMode::Opaque,
        alpha_mode: MaterialAlphaMode::Opaque,
        alpha_threshold: 0.0,
        draw_depth_mode: MaterialDrawDepthMode::None,
        lighting_mode: MaterialLightingMode::Default,
        flow_mode: MaterialFlowMode::Standard,
        specular_type: MaterialSpecularType::Default,
        specular_type_raw: None,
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
        vertex_movement_scale: 1.0,
        vertex_movement_max_length: 1.0,
        shadow_pos_offset: 0.0,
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
        fallback_color: fallback,
        diffuse_color: fallback,
        specular_color: [0.35, 0.35, 0.35],
        emissive_color: [0.0, 0.0, 0.0],
        roughness: 0.55,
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

fn material_needs_tile_arrays(material: &ModelMaterial) -> bool {
    let shader_family =
        crate::assets::model::material_shader_family(material.shader_package_name.as_deref());
    if !matches!(
        shader_family,
        crate::assets::model::MaterialShaderFamily::Character
            | crate::assets::model::MaterialShaderFamily::CharacterStockings
            | crate::assets::model::MaterialShaderFamily::CharacterGlass
            | crate::assets::model::MaterialShaderFamily::CharacterReflection
            | crate::assets::model::MaterialShaderFamily::CharacterTransparency
            | crate::assets::model::MaterialShaderFamily::CharacterScroll
            | crate::assets::model::MaterialShaderFamily::CharacterTattoo
            | crate::assets::model::MaterialShaderFamily::CharacterOcclusion
    ) {
        return false;
    }
    let bindings = crate::assets::model::prepared_texture_bindings(Some(material));
    crate::assets::model::prepared_material_feature_flags(Some(material), shader_family, bindings)
        .uses_tile
}

fn material_needs_detail_arrays(material: &ModelMaterial) -> bool {
    let shader_family =
        crate::assets::model::material_shader_family(material.shader_package_name.as_deref());
    if !matches!(
        shader_family,
        crate::assets::model::MaterialShaderFamily::Bg
            | crate::assets::model::MaterialShaderFamily::BgUvScroll
    ) {
        return false;
    }
    let bindings = crate::assets::model::prepared_texture_bindings(Some(material));
    crate::assets::model::prepared_material_feature_flags(Some(material), shader_family, bindings)
        .uses_detail
}

pub(super) async fn attach_sphere_array_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    materials: &mut [ModelMaterial],
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) {
    use crate::assets::model::{material_has_sphere_input, material_shader_family};
    let consumers: Vec<_> = materials
        .iter_mut()
        .filter(|m| {
            material_shader_family(m.shader_package_name.as_deref()).uses_sphere_map()
                && material_has_sphere_input(m, textures)
        })
        .collect();
    if consumers.is_empty() {
        return;
    }
    let sphere = Some(
        load_shared_texture_array_from_async_resource(
            resource,
            "chara/common/texture/sphere_d_array.tex",
            ModelTextureKind::SphereMapArray,
            textures,
            loaded_paths,
        )
        .await,
    );
    for material in consumers {
        apply_shared_array_result(material, &sphere, SharedArraySlot::SphereMap);
    }
}

pub(super) async fn attach_shared_material_arrays_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    materials: &mut [ModelMaterial],
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) {
    attach_sphere_array_from_async_resource(resource, materials, textures, loaded_paths).await;
    let needs_tile = materials.iter().any(material_needs_tile_arrays);
    let needs_detail = materials.iter().any(material_needs_detail_arrays);
    let tile_normal = if needs_tile {
        Some(
            load_shared_texture_array_from_async_resource(
                resource,
                CHARACTER_TILE_NORMAL_ARRAY_PATH,
                ModelTextureKind::TileNormalArray,
                textures,
                loaded_paths,
            )
            .await,
        )
    } else {
        None
    };
    let tile_orb = if needs_tile {
        Some(
            load_shared_texture_array_from_async_resource(
                resource,
                CHARACTER_TILE_ORB_ARRAY_PATH,
                ModelTextureKind::TileOrbArray,
                textures,
                loaded_paths,
            )
            .await,
        )
    } else {
        None
    };
    let detail_diffuse = if needs_detail {
        Some(
            load_shared_texture_array_from_async_resource(
                resource,
                BG_DETAIL_DIFFUSE_ARRAY_PATH,
                ModelTextureKind::DetailDiffuseArray,
                textures,
                loaded_paths,
            )
            .await,
        )
    } else {
        None
    };
    let detail_normal = if needs_detail {
        Some(
            load_shared_texture_array_from_async_resource(
                resource,
                BG_DETAIL_NORMAL_ARRAY_PATH,
                ModelTextureKind::DetailNormalArray,
                textures,
                loaded_paths,
            )
            .await,
        )
    } else {
        None
    };

    for material in materials {
        if material_needs_tile_arrays(material) {
            apply_shared_array_result(material, &tile_normal, SharedArraySlot::TileNormal);
            apply_shared_array_result(material, &tile_orb, SharedArraySlot::TileOrb);
        }
        if material_needs_detail_arrays(material) {
            apply_shared_array_result(material, &detail_diffuse, SharedArraySlot::DetailDiffuse);
            apply_shared_array_result(material, &detail_normal, SharedArraySlot::DetailNormal);
        }
    }
}

#[derive(Clone, Copy)]
enum SharedArraySlot {
    TileNormal,
    TileOrb,
    DetailDiffuse,
    DetailNormal,
    SphereMap,
}

fn apply_shared_array_result(
    material: &mut ModelMaterial,
    result: &Option<Result<usize, String>>,
    slot: SharedArraySlot,
) {
    let Some(result) = result else {
        return;
    };
    match result {
        Ok(index) => {
            let target = match slot {
                SharedArraySlot::SphereMap => &mut material.texture_arrays.sphere_map,
                SharedArraySlot::TileNormal => &mut material.texture_arrays.tile_normal,
                SharedArraySlot::TileOrb => &mut material.texture_arrays.tile_orb,
                SharedArraySlot::DetailDiffuse => &mut material.texture_arrays.detail_diffuse,
                SharedArraySlot::DetailNormal => &mut material.texture_arrays.detail_normal,
            };
            *target = Some(*index);
            add_unique_index(&mut material.texture_indices, *index);
        }
        Err(error) => {
            if !material.texture_arrays.errors.contains(error) {
                material.texture_arrays.errors.push(error.clone());
            }
        }
    }
}

#[cfg(test)]
pub(super) fn load_shared_texture_array_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    path: &str,
    kind: ModelTextureKind,
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) -> Result<usize, String> {
    block_on_ready(load_shared_texture_array_from_async_resource(
        &SyncResource::new(resource),
        path,
        kind,
        textures,
        loaded_paths,
    ))
}

async fn load_shared_texture_array_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    path: &str,
    kind: ModelTextureKind,
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) -> Result<usize, String> {
    if let Some(index) = textures.iter().position(|texture| texture.path == path) {
        return Ok(index);
    }
    let bytes = resource
        .read(path)
        .await
        .map_err(|error| format!("failed to read shared texture array {path}: {error}"))?;
    decode_and_push_shared_texture_array(
        resource.platform(),
        path,
        kind,
        &bytes,
        textures,
        loaded_paths,
    )
}

fn decode_and_push_shared_texture_array(
    _platform: crate::assets::resource::Platform,
    path: &str,
    kind: ModelTextureKind,
    bytes: &[u8],
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) -> Result<usize, String> {
    let decoded = crate::assets::texture_decode::decode_tex_bytes_rgba_with_layout(bytes)
        .ok_or_else(|| format!("failed to decode shared texture array {path}"))?;
    if decoded.array_size <= 1 {
        return Err(format!("shared texture {path} is not a 2D array"));
    }
    let index = textures.len();
    textures.push(ModelTexture {
        path: path.to_string(),
        kind,
        cube_mips: Vec::new(),
        texel_layout: ModelTextureTexelLayout::Standard,
        width: decoded.width,
        height: decoded.height,
        array_size: decoded.array_size,
        array_layer_height: decoded.array_layer_height,
        rgba: decoded.rgba,
        rgba_f32: None,
        bc: None,
    });
    push_loaded_path(loaded_paths, path.to_string());
    Ok(index)
}

// This global texture has one mip. Preserve its third axis in the model so
// renderers can upload it after the resource provider has gone away.
pub(super) async fn load_water_caustics(
    resource: &(impl AsyncResource + ?Sized),
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) -> Option<usize> {
    const PATH: &str = "common/graphics/texture/-caustics.tex";
    if let Some(i) = textures
        .iter()
        .position(|t| t.path == PATH && t.texel_layout == ModelTextureTexelLayout::Volume)
    {
        return Some(i);
    }
    let bytes = resource.read(PATH).await.ok()?;
    let tex = parse_volume(&bytes).ok()?;
    if tex.mip_count() != 1 || (tex.width(), tex.height(), tex.depth()) != (256, 256, 32) {
        return None;
    }
    let rgba = tex.mip(0).ok()?.decode_rgba8(256 * 256 * 32 * 4).ok()?;
    let index = textures.len();
    textures.push(ModelTexture {
        path: PATH.into(),
        kind: ModelTextureKind::Other,
        texel_layout: ModelTextureTexelLayout::Volume,
        width: tex.width(),
        height: tex.height(),
        array_size: tex.depth(),
        array_layer_height: tex.height(),
        cube_mips: Vec::new(),
        rgba,
        rgba_f32: None,
        bc: None,
    });
    push_loaded_path(loaded_paths, PATH.into());
    Some(index)
}

/// Load every authored volume mip as filterable RGBA8. Decoding BC by surface
/// keeps small mip and Z-slice block padding out of the WebGPU row stride and
/// works on devices without sliced-3D BC support.
pub async fn load_volume_texture(
    resource: &impl AsyncResource,
    path: &str,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> anyhow::Result<wgpu::TextureView> {
    use anyhow::{Context, ensure};

    let bytes = resource.read(path).await?;
    let tex = parse_volume(&bytes).with_context(|| format!("invalid volume TEX {path}"))?;
    let size = wgpu::Extent3d {
        width: tex.width().into(),
        height: tex.height().into(),
        depth_or_array_layers: tex.depth().into(),
    };
    let limit = device.limits().max_texture_dimension_3d;
    ensure!(
        size.width.max(size.height).max(size.depth_or_array_layers) <= limit,
        "volume exceeds GPU dimension limit"
    );
    let decoded_bytes: u64 = tex
        .mips()
        .map(|m| u64::from(m.width()) * u64::from(m.height()) * u64::from(m.depth()) * 4)
        .sum();
    ensure!(
        decoded_bytes <= 256 * 1024 * 1024,
        "volume exceeds upload budget"
    );
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(path),
        size,
        mip_level_count: tex.mip_count() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, mip) in tex.mips().enumerate() {
        let rgba = mip.decode_rgba8(decoded_bytes as usize)?;
        let extent = size.mip_level_size(level as u32, wgpu::TextureDimension::D3);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                mip_level: level as u32,
                ..texture.as_image_copy()
            },
            &rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * extent.width),
                rows_per_image: Some(extent.height),
            },
            extent,
        );
    }
    Ok(texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D3),
        ..Default::default()
    }))
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "volume_tests.rs"]
mod volume_tests;

fn parse_volume(bytes: &[u8]) -> anyhow::Result<icexiv_data::tex::Tex<'_>> {
    use icexiv_data::tex::{Layout, Tex};
    let tex = Tex::parse(bytes).or_else(|_| Tex::parse_packed_volume(bytes))?;
    anyhow::ensure!(tex.layout() == Layout::Volume, "expected a volume TEX");
    Ok(tex)
}

#[cfg(test)]
#[test]
fn bc_volume_subblock_mips_preserve_slice_boundaries() {
    let mut bytes = vec![0u8; 80];
    bytes[..4].copy_from_slice(&0x0100_0000u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&0x3420u32.to_le_bytes());
    for offset in [8, 10, 12] {
        bytes[offset..offset + 2].copy_from_slice(&2u16.to_le_bytes());
    }
    bytes[14] = 2;
    bytes[28..32].copy_from_slice(&80u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&96u32.to_le_bytes());
    for endpoint in [0xf800u16, 0x07e0, 0x001f] {
        bytes.extend(endpoint.to_le_bytes());
        bytes.extend([0; 6]);
    }
    let volume = parse_volume(&bytes).unwrap();
    let base = volume.mip(0).unwrap().decode_rgba8(32).unwrap();
    assert_eq!(&base[..16], [255, 0, 0, 255].repeat(4));
    assert_eq!(&base[16..], [0, 255, 0, 255].repeat(4));
    assert_eq!(
        volume.mip(1).unwrap().decode_rgba8(4).unwrap(),
        [0, 0, 255, 255]
    );
    assert!(parse_volume(&bytes[..103]).is_err());
}
