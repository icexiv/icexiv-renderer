use super::batch::ReadLayer;
use super::material_diagnostics::{
    MaterialConstantDebug, MaterialSamplerLogicalRole, hex_u32,
    material_texture_paths_from_offsets, model_color_dye_table,
};
use super::mesh::ModelPathContext;
use super::mtrl_adapter::ParsedMaterial;
use super::staining::{LoadedMaterialColorTable, WeaponStainingTemplates, apply_weapon_staining};
use super::texture::{
    BakedWeaponTextureIndices, ColorTableDiffuseComposition, WeaponTextureSet,
    apply_color_table_index_fallback, assign_weapon_texture_slot, choose_fallback_base_texture,
    color_table_diffuse_composition, fallback_weapon_material, preview_emissive_color,
    push_or_replace_baked_texture, push_or_replace_baked_texture_with_float_channels,
    refresh_texture_set_alpha, resolve_color_table_base_texture, summarize_material_colors,
    weapon_color_table_rows,
};
use crate::assets::model::{
    ColorTableRowColors, MaterialAlphaMode, MaterialCharacterScrollVariant, MaterialDecalColorMode,
    MaterialDrawDepthMode, MaterialFlowMode, MaterialLightShaftType, MaterialLightingMode,
    MaterialRenderMode, MaterialShaderFamily, MaterialSkinValueMode, MaterialSpecularType,
    MaterialSubColorMode, MaterialValueMode, ModelColorDyeTable, ModelMaterial, ModelMaterialReferenceFallback,
    ModelMaterialReferenceFallbackKind, ModelMaterialTextureArrays, ModelMesh, ModelTexture,
    ModelTextureKind, ModelTextureTexelLayout, VerticalFogMaterial, bake_color_table_ab_maps,
    material_color, material_shader_family,
};
use crate::assets::resource::AsyncResource;
use std::collections::HashMap;

pub(super) const APPLY_ALPHA_TEST: u32 = 0xA9A3_EE25;

pub(super) const APPLY_ALPHA_TEST_ON: u32 = 0x72AA_A9AE;

pub(super) const G_ALPHA_THRESHOLD: u32 = 0x29AC_0223;

pub(super) const G_ALPHA_APERTURE: u32 = 0xD62B_F368;

pub(super) const G_ALPHA_OFFSET: u32 = 0xD07A_6A65;

pub(super) const G_VERTEX_ALPHA_TO_ONE: u32 = 0xAD94_E254;

pub(super) const G_SHADOW_ALPHA_THRESHOLD: u32 = 0xD925_FF32;

pub(super) const G_TRANSPARENCY: u32 = 0x53E8_417B;

pub(super) const G_WATER_DEEP_COLOR: u32 = 0xD315_E728;

pub(super) const G_WATER_REFRACTION_COLOR: u32 = 0xBA16_3700;

pub(super) const G_WATER_WHITECAP_COLOR: u32 = 0x29FA_2AC1;

pub(super) const DRAW_DEPTH_MODE: u32 = 0xE8DA_5B62;

pub(super) const DRAW_DEPTH_MODE_DITHER: u32 = 0x7B80_4D6E;

pub(super) const ENABLE_LIGHTING: u32 = 0x0033_C8B5;

pub(super) const ENABLE_LIGHTING_OFF: u32 = 0x93D6_C21A;

pub(super) const ENABLE_LIGHTING_ON: u32 = 0xD1E6_0FD9;

pub(super) const CATEGORY_FLOW_MAP_TYPE: u32 = 0x40D1_481E;

pub(super) const FLOW_MAP_STANDARD: u32 = 0x337C_6BC4;

pub(super) const FLOW_MAP_FLOW: u32 = 0x71AD_A939;

pub(super) const CATEGORY_SPECULAR_TYPE: u32 = 0xC8BD_1DEF;

pub(super) const SPECULAR_TYPE_DEFAULT: u32 = 0x198D_11CD;

pub(super) const SPECULAR_TYPE_MASK: u32 = 0xA02F_4828;

pub(super) const GET_VALUES: u32 = 0xB616_DC5A;

pub(super) const GET_VALUES_TEXTURE_TYPE: u32 = 0x2877_1DF9;

pub(super) const GET_VALUES_TEXTURE_TYPE_COMPATIBILITY: u32 = 0xCFC6_2513;

pub(super) const GET_VALUES_MULTI: u32 = 0x1DF2_985C;

pub(super) const GET_VALUES_MULTI_MATERIAL: u32 = 0x5CC6_05B5;

pub(super) const GET_VALUES_COMPATIBILITY: u32 = 0x600E_F9DF;

pub(super) const GET_VALUES_SINGLE: u32 = 0x669A_451B;

pub(super) const GET_ALPHA_MULTI_VALUES: u32 = 0x9418_20BE;

pub(super) const GET_ALPHA_MULTI_VALUES2: u32 = 0xE49A_D72B;

pub(super) const GET_ALPHA_MULTI_VALUES3: u32 = 0x939D_E7BD;

pub(super) const GET_SUB_COLOR: u32 = 0x2482_6489;

pub(super) const GET_SUB_COLOR_FACE: u32 = 0x6E5B_8F10;

pub(super) const GET_SUB_COLOR_HAIR: u32 = 0xF7B8_956E;

pub(super) const GET_DECAL_COLOR: u32 = 0xD277_7173;

pub(super) const GET_DECAL_COLOR_OFF: u32 = 0x4242_B842;

pub(super) const GET_DECAL_COLOR_ALPHA: u32 = 0x5842_65DD;

pub(super) const GET_DECAL_COLOR_RGBA: u32 = 0xF35F_5131;

pub(super) const GET_MATERIAL_VALUE: u32 = 0x380C_AED0;

pub(super) const GET_MATERIAL_VALUE_BODY: u32 = 0x2BDB_45F1;

pub(super) const GET_MATERIAL_VALUE_BODY_JJM: u32 = 0x57FF_3B64;

pub(super) const GET_MATERIAL_VALUE_FACE_EMISSIVE: u32 = 0x72E6_97CD;

pub(super) const GET_MATERIAL_VALUE_FACE: u32 = 0xF567_3524;

pub(super) const CHARACTER_SCROLL_VARIANT: u32 = 0xF886_E10E;

pub(super) const CHARACTER_SCROLL_VARIANT_69EB4AE0: u32 = 0x69EB_4AE0;

pub(super) const CHARACTER_SCROLL_VARIANT_D21B9BED: u32 = 0xD21B_9BED;

pub(super) const CHARACTER_SCROLL_VARIANT_9A8A46F5: u32 = 0x9A8A_46F5;

// `characterscroll.shpk` UV1 dual-slot scroll constants (cb0[19].w..cb0[22].x).
pub(super) const G_CHARACTER_SCROLL_SCALE_U0: u32 = 0x4334_5395;
pub(super) const G_CHARACTER_SCROLL_SCALE_V0: u32 = 0x4172_EDCC;
pub(super) const G_CHARACTER_SCROLL_SPEED_U0: u32 = 0x738A_241C;
pub(super) const G_CHARACTER_SCROLL_SPEED_V0: u32 = 0x71CC_9A45;
pub(super) const G_CHARACTER_SCROLL_SCALE_U1: u32 = 0xDA3D_022F;
pub(super) const G_CHARACTER_SCROLL_SCALE_V1: u32 = 0xD87B_BC76;
pub(super) const G_CHARACTER_SCROLL_SPEED_U1: u32 = 0xEA83_75A6;
pub(super) const G_CHARACTER_SCROLL_SPEED_V1: u32 = 0xE8C5_CBFF;

pub(super) const LIGHTSHAFT_TYPE: u32 = 0x0DA8_270B;

pub(super) const LIGHTSHAFT_TYPE_0: u32 = 0xB106_4103;

pub(super) const LIGHTSHAFT_TYPE_1: u32 = 0xC601_7195;

pub(super) const G_GLASS_IOR: u32 = 0x7801_E004;

pub(super) const G_GLASS_THICKNESS_MAX: u32 = 0xC464_7F37;

// crystal.shpk PS material buffer cb0[22].y.
const CRYSTAL_ENV_BLEND: u32 = 0xEEF5_665F;

pub(super) const G_NORMAL_SCALE: u32 = 0xB554_5FBB;

pub(super) const G_MULTI_NORMAL_SCALE: u32 = 0x793A_C5A3;

pub(super) const G_DETAIL_NORMAL_SCALE: u32 = 0x9F42_EDA2;

pub(super) const G_MULTI_DETAIL_NORMAL_SCALE: u32 = 0xA83D_BDF1;

pub(super) const G_TILE_ALPHA: u32 = 0x12C6_AC9F;

pub(super) const G_TILE_INDEX: u32 = 0x4255_F2F4;

pub(super) const G_TILE_SCALE: u32 = 0x2E60_B071;

pub(super) const G_TOON_INDEX: u32 = 0xDF15_112D;

pub(super) const G_TOON_LIGHT_SCALE: u32 = 0x3CCE_9E4C;

pub(super) const G_TOON_LIGHT_SPEC_APERTURE: u32 = 0x7590_36EE;

pub(super) const G_TOON_REFLECTION_SCALE: u32 = 0xD96F_AF7A;

pub(super) const G_TOON_SPEC_INDEX: u32 = 0x00A6_80BC;

pub(super) const G_SHEEN_APERTURE: u32 = 0xF490_F76E;

pub(super) const G_SHEEN_RATE: u32 = 0x800E_E35F;

pub(super) const G_SHEEN_TINT_RATE: u32 = 0x1F26_4897;

pub(super) const G_SPHERE_MAP_INDEX: u32 = 0x0749_53E9;

pub(super) const G_DETAIL_COLOR_UV_SCALE: u32 = 0xC63D_9716;

pub(super) const G_DETAIL_ID: u32 = 0x8981_D4D9;

pub(super) const G_DETAIL_NORMAL_UV_SCALE: u32 = 0x025A_9BEE;

pub(super) const G_MULTI_DETAIL_ID: u32 = 0xAC15_6136;

pub(super) const G_DETAIL_COLOR: u32 = 0xDD93_D839;
pub(super) const G_DETAIL_COLOR_STRENGTH: u32 = 0xF769_298E;

pub(super) const G_MULTI_DETAIL_COLOR: u32 = 0x11FD_4221;

pub(super) const G_DIFFUSE_COLOR: u32 = 0x2C2A_34DD;

pub(super) const G_MULTI_DIFFUSE_COLOR: u32 = 0x3F8A_C211;

const CATEGORY_VERTEX_COLOR_MODE: u32 = 0xF52C_CF05;
const VERTEX_COLOR_EMISSIVE: u32 = 0xA7D2_FF60;
const G_SPECULAR_COLOR: u32 = 0x1417_22D5;
const G_ALPHA_MULTI_PARAM: u32 = 0x07ED_A444;
const G_MULTI_SPECULAR_COLOR: u32 = 0x86D6_0CB8;
const G_EMISSIVE_GLARE_POWER: u32 = 0xBFE9_D12D;
pub(super) const G_EMISSIVE_COLOR: u32 = 0x38A6_4362;

pub(super) const G_MULTI_EMISSIVE_COLOR: u32 = 0xAA67_6D0F;

pub(super) const G_OUTLINE_COLOR: u32 = 0x623C_C4FE;

pub(super) const G_OUTLINE_WIDTH: u32 = 0x8870_C938;

pub(super) const G_SPECULAR_COLOR_MASK: u32 = 0xCB03_38DC;

pub(super) const G_SSAO_MASK: u32 = 0xB7FA_33E2;

pub(super) const G_AMBIENT_OCCLUSION_MASK: u32 = 0x575A_BFB2;

pub(super) const G_TEXTURE_MIP_BIAS: u32 = 0x3955_1220;

pub(super) const G_TILE_MIP_BIAS_OFFSET: u32 = 0x6421_DD30;

pub(super) const G_VERTEX_MOVEMENT_SCALE: u32 = 0x641E_0F22;

pub(super) const G_VERTEX_MOVEMENT_MAX_LENGTH: u32 = 0xD26F_F0AE;

pub(super) const G_SHADOW_POS_OFFSET: u32 = 0x5351_646E;

pub(super) const G_UV_SCROLL_TIME: u32 = 0x9A69_6A17;

pub(super) const G_LIGHTSHAFT_TEX_ANIM: u32 = 0x14D8_E13D;

pub(super) const G_LIGHTSHAFT_TEX_U: u32 = 0x5926_A043;

pub(super) const G_LIGHTSHAFT_TEX_V: u32 = 0xC02F_F1F9;

pub(super) const G_LIGHTSHAFT_RAY: u32 = 0x827B_DD09;

pub(super) const G_LIGHTSHAFT_COLOR: u32 = 0xD27C_58B9;

// iris.shpk 眼白与角膜环参数(Meddle Names.cs CRC;缺省值同 MeddleTools 节点组)。
// bg 域逐贴图 UV 缩放(每常量 4 浮点 = map0.xy + map1.xy;缺省 1,1,1,1)。
const G_COLOR_UV_SCALE: u32 = 0xA5D0_2C52;

const G_NORMAL_UV_SCALE: u32 = 0xBB99_CF76;

const G_SPECULAR_UV_SCALE: u32 = 0x8D03_A782;

const G_WHITE_EYE_COLOR: u32 = 0x11C9_0091;

pub(super) const G_IRIS_RING_COLOR: u32 = 0x50E3_6D56;

pub(super) const G_IRIS_RING_EMISSIVE_INTENSITY: u32 = 0x7DAB_A471;

pub(super) const G_IRIS_RING_UV_RADIUS: u32 = 0xE183_98AE;

const G_IRIS_RING_UV_FADE_WIDTH: u32 = 0x5B60_8CFE;

pub(super) const G_LIGHTSHAFT_ANGLE_CLIP: u32 = 0x71DB_DA81;

pub(super) const G_LIGHTSHAFT_NEAR_CLIP: u32 = 0x17A5_2926;

#[cfg(test)]
pub(super) const APPLY_ALPHA_TEST_OFF: u32 = 0x5D14_6A23;

const APPLY_VERTEX_COLOR: u32 = 0x4F4F_0636;

const APPLY_VERTEX_COLOR_ON: u32 = 0xBD94_649A;

pub(super) async fn assign_model_materials_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    paths: ModelPathContext,
    material_version: Option<u16>,
    model_path: &str,
    staining: &WeaponStainingTemplates,
    meshes: &mut [ModelMesh],
    materials: &mut Vec<ModelMaterial>,
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
    color_table_sources: &mut HashMap<u16, LoadedMaterialColorTable>,
) {
    let mut slots = Vec::<(u16, usize)>::new();
    let mut material_specs = Vec::<(u16, String)>::new();
    for mesh in meshes.iter() {
        if !material_specs
            .iter()
            .any(|(index, _)| *index == mesh.material_index)
        {
            material_specs.push((mesh.material_index, mesh.material_name.clone()));
        }
    }

    let paths_to_fetch = material_specs.iter().filter_map(|(_, name)| {
        paths
            .material_candidate_paths(model_path, name, material_version)
            .into_iter()
            .next()
    });
    let materials_layer = ReadLayer::fetch(resource, paths_to_fetch).await;
    let mut selected = Vec::with_capacity(material_specs.len());
    let mut dependency_paths = Vec::new();
    for (index, name) in material_specs {
        let candidates = paths.material_candidate_paths(model_path, &name, material_version);
        let input = select_material(&materials_layer, candidates, &name).await;
        if let Some(file) = &input {
            dependency_paths.push(file.shader_path.clone());
            if file.material.shader_package_name == "characterinc.shpk" {
                dependency_paths.push(TOON_RAMP_PATH.to_owned());
            }
            dependency_paths.extend(
                file.texture_paths
                    .iter()
                    .filter_map(|raw| {
                        weapon_texture_candidate_paths(&file.path, raw)
                            .into_iter()
                            .next()
                    })
                    .filter(|path| !textures.iter().any(|loaded| &loaded.path == path)),
            );
        }
        selected.push((index, name, input));
    }
    let dependencies = ReadLayer::fetch(resource, dependency_paths).await;
    let mut shaders = HashMap::new();
    for (material_index, material_name, input) in selected {
        let slot = materials.len();
        let material = load_model_material_from_async_resource(
            &dependencies,
            input,
            &mut shaders,
            staining,
            material_index,
            material_name,
            slot,
            materials,
            textures,
            loaded_paths,
            color_table_sources,
        )
        .await;
        let material = reuse_loaded_material_for_missing_reference(material, materials);
        materials.push(material);
        slots.push((material_index, slot));
    }

    for mesh in meshes {
        if let Some((_, slot)) = slots
            .iter()
            .find(|(material_index, _)| *material_index == mesh.material_index)
        {
            mesh.material_slot = *slot;
        }
    }
}

const TOON_RAMP_PATH: &str = "chara/common/texture/-toon.tex";

struct MaterialFile {
    path: String,
    bytes: Vec<u8>,
    material: ParsedMaterial,
    texture_paths: Vec<String>,
    shader_path: String,
}

async fn select_material<R: AsyncResource + ?Sized>(
    resource: &R,
    candidates: Vec<String>,
    _material_name: &str,
) -> Option<MaterialFile> {
    for (_index, path) in candidates.into_iter().enumerate() {
        let bytes = match resource.read(&path).await {
            Ok(bytes) => bytes,
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => continue,
            Err(_) => break,
        };
        let Ok(material) = ParsedMaterial::parse(&bytes) else {
            #[cfg(feature = "assembly-audit")]
            resource.assembly_choice("mtrl-parse", &path, None, None);
            continue;
        };
        #[cfg(feature = "assembly-audit")]
        resource.assembly_choice("mtrl", _material_name, Some(&path), Some(_index));
        let texture_paths = material_texture_paths_from_offsets(&bytes, &material.texture_paths);

        let shader_path = normalize_game_resource_path(&format!(
            "shader/sm5/shpk/{}",
            material.shader_package_name
        ));
        return Some(MaterialFile {
            path,
            bytes,
            material,
            texture_paths,
            shader_path,
        });
    }
    #[cfg(feature = "assembly-audit")]
    resource.assembly_choice("mtrl", _material_name, None, None);
    None
}

async fn load_model_material_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    input: Option<MaterialFile>,
    shaders: &mut HashMap<String, Option<Vec<u8>>>,
    staining: &WeaponStainingTemplates,
    material_index: u16,
    material_name: String,
    slot: usize,
    loaded_materials: &[ModelMaterial],
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
    color_table_sources: &mut HashMap<u16, LoadedMaterialColorTable>,
) -> ModelMaterial {
    let fallback = material_color(material_index);
    let Some(MaterialFile {
        path,
        bytes,
        material,
        texture_paths,
        shader_path,
    }) = input
    else {
        return fallback_weapon_material(slot, material_index, material_name, fallback);
    };
    push_loaded_path(loaded_paths, path.clone());
    let shader_package_name = material.shader_package_name.clone();
    if !shaders.contains_key(&shader_path) {
        let bytes = resource.read(&shader_path).await.ok();
        shaders.insert(shader_path.clone(), bytes);
    }
    let mut color_dye_table = model_color_dye_table(material.color_dye_table.as_ref());
    let mut color_table_rows = material
        .color_table
        .as_ref()
        .and_then(weapon_color_table_rows);
    let reference_fallback = resolve_loaded_color_table_reference(
        slot,
        material_index,
        &material_name,
        &path,
        &mut color_table_rows,
        &mut color_dye_table,
        color_table_sources,
    );
    let fallback_index_texture =
        loaded_color_table_reference_index_texture(reference_fallback.as_ref(), loaded_materials);
    let base_color_table_rows = color_table_rows.clone();
    let staining_application = apply_weapon_staining(
        color_table_rows.as_deref_mut(),
        color_dye_table.as_ref(),
        staining,
    );
    let summary = summarize_material_colors(color_table_rows.as_deref(), fallback);
    let semantics = compose_material_semantics(
        &shader_path,
        shaders[&shader_path].as_deref(),
        &material,
        &bytes,
        loaded_paths,
    );
    let mut sampler_roles = parse_material_sampler_roles(&bytes, &semantics);
    if shader_package_name == "verticalfog.shpk" {
        // Only this package assigns the unqualified g_Sampler to a linear noise mask.
        for record in parse_material_sampler_records(&bytes, &semantics) {
            if record.texture_usage == icexiv_data::shpk::name_id(b"g_Sampler") {
                sampler_roles.push(MaterialSamplerRole {
                    texture_index: record.texture_index,
                    logical_role: MaterialSamplerLogicalRole::Mask,
                    kind: ModelTextureKind::Mask,
                });
            }
        }
    }
    let family = material_shader_family(Some(&shader_package_name));
    let toon_ramp_texture = if shader_package_name == "characterinc.shpk" {
        load_weapon_texture_from_async_resource(resource, &path, TOON_RAMP_PATH, ModelTextureKind::Other,
            None, textures, loaded_paths).await
    } else {
        None
    };
    let vertex_color_emissive = composed_vertex_color_emissive(&semantics, family);
    let bg_surface = shader_package_name
        .eq_ignore_ascii_case("bg.shpk")
        .then(|| composed_bg_surface(&semantics));
    let shader_flags = parse_material_shader_flags(&bytes);
    let alpha_test = semantics.has_material_key(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_ON);
    let apply_vertex_color = semantics.has_material_key(APPLY_VERTEX_COLOR, APPLY_VERTEX_COLOR_ON);
    let material_alpha_threshold = composed_material_alpha_threshold(&semantics);
    let draw_depth_mode = composed_material_draw_depth_mode(&semantics);
    let lighting_mode = composed_material_lighting_mode(&semantics);
    let flow_mode = composed_material_flow_mode(&semantics);
    let (specular_type, specular_type_raw) = composed_material_specular_type(&semantics);
    let (value_mode, value_mode_raw) = composed_material_value_mode(&semantics);
    let color_table_diffuse_composition = color_table_diffuse_composition(
        material_shader_family(Some(&shader_package_name)),
        composed_material_uses_compatibility_values(&semantics),
    );
    let sub_color_mode = composed_material_sub_color_mode(&semantics);
    let (decal_color_mode, decal_color_mode_raw) = composed_material_decal_color_mode(&semantics);
    let skin_value_mode = composed_material_skin_value_mode(&semantics);
    let (character_scroll_variant, character_scroll_variant_raw) =
        composed_material_character_scroll_variant(&semantics);
    let character_scroll_slot0 = composed_material_character_scroll_slot0(&semantics);
    let character_scroll_slot1 = composed_material_character_scroll_slot1(&semantics);
    let (lightshaft_type, lightshaft_type_raw) = composed_material_lightshaft_type(&semantics);
    let transparency = composed_material_transparency(&semantics, &shader_package_name);
    let water_deep_color = composed_material_water_deep_color(&semantics);
    let water_refraction_color = composed_material_water_refraction_color(&semantics);
    let river_whitecap = shader_package_name.eq_ignore_ascii_case("river.shpk")
        .then(|| river_whitecap_parameters(&semantics));
    let water_whitecap_color = composed_material_water_whitecap_color(&semantics);
    let alpha_aperture = composed_material_alpha_aperture(&semantics);
    let alpha_offset = composed_material_alpha_offset(&semantics);
    let vertex_alpha_to_one = composed_material_vertex_alpha_to_one(&semantics);
    let shadow_alpha_threshold = composed_material_shadow_alpha_threshold(&semantics);
    let glass_ior = composed_material_glass_ior(&semantics);
    let glass_thickness_max = composed_material_glass_thickness_max(&semantics);
    let normal_scale = composed_material_normal_scale(&semantics);
    let multi_normal_scale = composed_material_multi_normal_scale(&semantics);
    let detail_normal_scale = composed_material_detail_normal_scale(&semantics);
    let multi_detail_normal_scale = composed_material_multi_detail_normal_scale(&semantics);
    let tile_index = composed_material_tile_index(&semantics);
    let tile_alpha = composed_material_tile_alpha(&semantics);
    let tile_scale = composed_material_tile_scale(&semantics);
    let toon_index = composed_material_toon_index(&semantics);
    let toon_light_scale = composed_material_toon_light_scale(&semantics);
    let toon_light_spec_aperture = composed_material_toon_light_spec_aperture(&semantics);
    let toon_reflection_scale = composed_material_toon_reflection_scale(&semantics);
    let toon_spec_index = composed_material_toon_spec_index(&semantics);
    let sheen_rate = composed_material_sheen_rate(&semantics);
    let sheen_tint_rate = composed_material_sheen_tint_rate(&semantics);
    let sheen_aperture = composed_material_sheen_aperture(&semantics);
    let sphere_map_index = composed_material_sphere_map_index(&semantics);
    let detail_id = composed_material_detail_id(&semantics);
    let multi_detail_id = composed_material_multi_detail_id(&semantics);
    let detail_color = composed_material_detail_color(&semantics);
    let multi_detail_color = composed_material_multi_detail_color(&semantics);
    let detail_color_strength = composed_material_detail_color_strength(&semantics);
    let shader_diffuse_color = composed_material_shader_diffuse_color(&semantics);
    let shader_multi_diffuse_color = composed_material_shader_multi_diffuse_color(&semantics);
    let shader_emissive_color = composed_material_shader_emissive_color(&semantics);
    let shader_multi_emissive_color = composed_material_shader_multi_emissive_color(&semantics);
    let outline_color = composed_material_outline_color(&semantics);
    let outline_width = composed_material_outline_width(&semantics);
    let specular_color_mask = composed_material_specular_color_mask(&semantics);
    let ssao_mask = composed_material_ssao_mask(&semantics);
    let ambient_occlusion_mask = composed_material_ambient_occlusion_mask(&semantics);
    let texture_mip_bias = composed_material_texture_mip_bias(&semantics);
    let tile_mip_bias_offset = composed_material_tile_mip_bias_offset(&semantics);
    let vertex_movement_scale = composed_material_vertex_movement_scale(&semantics);
    let vertex_movement_max_length = composed_material_vertex_movement_max_length(&semantics);
    let shadow_pos_offset = composed_material_shadow_pos_offset(&semantics);
    let detail_color_uv_scale = composed_material_detail_color_uv_scale(&semantics);
    let detail_normal_uv_scale = composed_material_detail_normal_uv_scale(&semantics);
    let uv_scroll = composed_material_uv_scroll(&semantics);
    let color_uv_scale = composed_material_color_uv_scale(&semantics);
    let normal_uv_scale = composed_material_normal_uv_scale(&semantics);
    let specular_uv_scale = composed_material_specular_uv_scale(&semantics);
    let white_eye_color = composed_material_white_eye_color(&semantics);
    let iris_ring_color = composed_material_iris_ring_color(&semantics);
    let iris_ring_emissive_intensity = composed_material_iris_ring_emissive_intensity(&semantics);
    let iris_ring_uv_radius = composed_material_iris_ring_uv_radius(&semantics);
    let iris_ring_uv_fade_width = composed_material_iris_ring_uv_fade_width(&semantics);
    let lightshaft_color = composed_material_lightshaft_color(&semantics);
    let lightshaft_tex_anim = composed_material_lightshaft_tex_anim(&semantics);
    let lightshaft_tex_u = composed_material_lightshaft_tex_u(&semantics);
    let lightshaft_tex_v = composed_material_lightshaft_tex_v(&semantics);
    let lightshaft_ray = composed_material_lightshaft_ray(&semantics);
    let lightshaft_angle_clip = composed_material_lightshaft_angle_clip(&semantics);
    let lightshaft_near_clip = composed_material_lightshaft_near_clip(&semantics);
    let mut texture_set = load_weapon_material_textures_from_async_resource(
        resource,
        &path,
        &texture_paths,
        color_table_rows.as_deref(),
        &sampler_roles,
        color_table_diffuse_composition,
        fallback_index_texture,
        textures,
        loaded_paths,
    )
    .await;

    let water_caustics_texture = if family == MaterialShaderFamily::Water {
        super::texture::load_water_caustics(resource, textures, loaded_paths).await
    } else { None };
    if let Some(index) = water_caustics_texture {
        add_unique_index(&mut texture_set.indices, index);
    }
    let alpha_mode = weapon_material_alpha_mode(
        &shader_package_name,
        shader_flags,
        &texture_set,
        alpha_test,
        material_alpha_threshold,
    );
    let alpha_threshold =
        material_alpha_threshold.unwrap_or_else(|| default_alpha_threshold(alpha_mode));
    let render_mode = weapon_material_render_mode(alpha_mode);
    let opacity = weapon_material_opacity(render_mode);
    let render_backfaces = material_render_backfaces(shader_flags);
    let diffuse_color = if texture_set.base_color.is_some() {
        [1.0, 1.0, 1.0]
    } else {
        summary.diffuse
    };
    let emissive_color = preview_emissive_color(summary.emissive, &texture_set);

    ModelMaterial {
        slot,
        material_index,
        name: material_name,
        path: Some(path),
        reference_fallback,
        toon_bands: 0,
        toon_ramp_texture,
        crest_texture: None,
        vertical_fog: (material_shader_family(Some(&shader_package_name)) == MaterialShaderFamily::VerticalFog)
            .then(|| composed_vertical_fog(&semantics)),
        water_optics: water_optics(&shader_package_name, &semantics),
        shader_package_name: Some(shader_package_name),
        render_mode,
        alpha_mode,
        alpha_threshold,
        draw_depth_mode,
        lighting_mode,
        flow_mode,
        specular_type,
        specular_type_raw,
        value_mode,
        value_mode_raw,
        sub_color_mode,
        decal_color_mode,
        decal_color_mode_raw,
        skin_value_mode,
        character_scroll_variant,
        character_scroll_variant_raw,
        character_scroll_slot0,
        character_scroll_slot1,
        lightshaft_type,
        lightshaft_type_raw,
        transparency,
        water_deep_color,
        water_refraction_color,
        water_whitecap_color,
        river_whitecap,
        lip_roughness_scale: lip_roughness_scale(&semantics),
        alpha_aperture,
        alpha_offset,
        vertex_alpha_to_one,
        shadow_alpha_threshold,
        glass_ior,
        glass_thickness_max,
        bg_surface,
        vertex_color_emissive,
        crystal_env_blend: semantics
            .material_constant_first_f32(CRYSTAL_ENV_BLEND)
            .unwrap_or(0.0),
        normal_scale,
        multi_normal_scale,
        detail_normal_scale,
        multi_detail_normal_scale,
        tile_index,
        tile_alpha,
        tile_scale,
        toon_index,
        toon_light_scale,
        toon_light_spec_aperture,
        toon_reflection_scale,
        toon_spec_index,
        sheen_rate,
        sheen_tint_rate,
        sheen_aperture,
        sphere_map_index,
        detail_id,
        multi_detail_id,
        detail_color,
        multi_detail_color,
        detail_color_strength,
        shader_diffuse_color,
        shader_multi_diffuse_color,
        shader_emissive_color,
        shader_multi_emissive_color,
        outline_color,
        outline_width,
        specular_color_mask,
        ssao_mask,
        ambient_occlusion_mask,
        texture_mip_bias,
        tile_mip_bias_offset,
        vertex_movement_scale,
        vertex_movement_max_length,
        shadow_pos_offset,
        detail_color_uv_scale,
        detail_normal_uv_scale,
        uv_scroll,
        color_uv_scale,
        normal_uv_scale,
        specular_uv_scale,
        white_eye_color,
        iris_ring_color,
        iris_ring_emissive_intensity,
        iris_ring_uv_radius,
        iris_ring_uv_fade_width,
        lightshaft_color,
        lightshaft_tex_anim,
        lightshaft_tex_u,
        lightshaft_tex_v,
        lightshaft_ray,
        lightshaft_angle_clip,
        lightshaft_near_clip,
        opacity,
        render_backfaces,
        apply_vertex_color,
        has_color_dye_table: color_dye_table.is_some(),
        color_dye_table,
        color_table_rows: base_color_table_rows,
        staining_application,
        character_colors: None,
        texture_arrays: ModelMaterialTextureArrays::default(),
        fallback_color: fallback,
        diffuse_color,
        specular_color: summary.specular,
        emissive_color,
        roughness: summary.roughness,
        metalness: summary.metalness,
        texture_indices: texture_set.indices,
        base_color_texture: texture_set.base_color,
        colorset_diffuse_texture: texture_set.colorset_diffuse,
        secondary_base_color_texture: texture_set.secondary_base_color,
        normal_texture: texture_set.normal,
        secondary_normal_texture: texture_set.secondary_normal,
        mask_texture: texture_set.mask,
        skin_diffuse_texture: texture_set.skin_diffuse,
        skin_normal_texture: texture_set.skin_normal,
        skin_mask_texture: texture_set.skin_mask,
        material_map_texture: texture_set.material_map,
        multi_map_texture: texture_set.multi_map,
        specular_texture: texture_set.specular,
        secondary_specular_texture: texture_set.secondary_specular,
        emissive_texture: texture_set.emissive,
        environment_texture: texture_set.environment,
        catchlight_texture: texture_set.catchlight,
        material_properties_texture: texture_set.material_properties,
        tile_properties_texture: texture_set.tile_properties,
        sheen_properties_texture: texture_set.sheen_properties,
        sphere_properties_texture: texture_set.sphere_properties,
        tile_matrix_texture: texture_set.tile_matrix,
        index_texture: texture_set.index,
        water_wave_texture: texture_set.water_wave,
        water_wave1_texture: texture_set.water_wave1,
        water_whitecap_texture: texture_set.water_whitecap,
        wrinkle_mask_texture: texture_set.wrinkle_mask,
        water_caustics_texture,
    }
}

async fn load_weapon_material_textures_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    material_path: &str,
    texture_paths: &[String],
    color_table_rows: Option<&[ColorTableRowColors]>,
    sampler_roles: &[MaterialSamplerRole],
    color_table_diffuse_composition: ColorTableDiffuseComposition,
    fallback_index_texture: Option<usize>,
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) -> WeaponTextureSet {
    let mut set = WeaponTextureSet::default();
    for (texture_order, raw_texture_path) in texture_paths.iter().enumerate() {
        let sampler_role = sampler_role_for_texture(sampler_roles, texture_order);
        let sampler_kind = sampler_role.map(|role| role.kind);
        let kind = classify_weapon_texture(raw_texture_path, sampler_kind);
        let Some(texture_index) = load_weapon_texture_from_async_resource(
            resource,
            material_path,
            raw_texture_path,
            kind,
            sampler_kind,
            textures,
            loaded_paths,
        )
        .await
        else {
            continue;
        };
        if !set.indices.contains(&texture_index) {
            set.indices.push(texture_index);
        }
        assign_weapon_texture_slot(
            &mut set,
            texture_index,
            &textures[texture_index],
            sampler_role.map(|role| role.logical_role),
        );
    }
    apply_color_table_index_fallback(&mut set, fallback_index_texture, textures);

    if let Some(baked) = bake_weapon_color_table_textures(
        material_path,
        color_table_rows,
        set.index,
        set.emissive.is_none(),
        textures,
    ) {
        let resolved_base = resolve_color_table_base_texture(
            set.base_color,
            baked.base_color,
            color_table_diffuse_composition,
        );
        set.base_color = Some(resolved_base.base_color);
        add_unique_index(&mut set.indices, resolved_base.base_color);
        set.colorset_diffuse = resolved_base.colorset_diffuse;
        if let Some(colorset_diffuse) = resolved_base.colorset_diffuse {
            add_unique_index(&mut set.indices, colorset_diffuse);
        }

        if set.emissive.is_none() {
            if let Some(emissive) = baked.emissive {
                set.emissive = Some(emissive);
                add_unique_index(&mut set.indices, emissive);
            }
        }

        set.specular.get_or_insert(baked.specular);
        add_unique_index(&mut set.indices, baked.specular);
        set.material_properties
            .get_or_insert(baked.material_properties);
        add_unique_index(&mut set.indices, baked.material_properties);
        set.tile_properties.get_or_insert(baked.tile_properties);
        add_unique_index(&mut set.indices, baked.tile_properties);
        set.sheen_properties.get_or_insert(baked.sheen_properties);
        add_unique_index(&mut set.indices, baked.sheen_properties);
        set.sphere_properties.get_or_insert(baked.sphere_properties);
        add_unique_index(&mut set.indices, baked.sphere_properties);
        set.tile_matrix.get_or_insert(baked.tile_matrix);
        add_unique_index(&mut set.indices, baked.tile_matrix);
    }

    if set.base_color.is_none() {
        set.base_color = choose_fallback_base_texture(&set.indices, textures);
    }
    refresh_texture_set_alpha(&mut set, textures);

    set
}

async fn load_weapon_texture_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    material_path: &str,
    raw_texture_path: &str,
    kind: ModelTextureKind,
    sampler_kind: Option<ModelTextureKind>,
    textures: &mut Vec<ModelTexture>,
    loaded_paths: &mut Vec<String>,
) -> Option<usize> {
    for (_index, path) in weapon_texture_candidate_paths(material_path, raw_texture_path)
        .into_iter()
        .enumerate()
    {
        if let Some(index) = textures.iter().position(|texture| texture.path == path) {
            if !textures[index].cube_mips.is_empty() && kind != ModelTextureKind::Environment {
                continue;
            }
            textures[index].kind =
                merge_texture_kind(textures[index].kind, kind, sampler_kind.is_some());
            #[cfg(feature = "assembly-audit")]
            resource.assembly_choice("tex", raw_texture_path, Some(&path), Some(_index));
            return Some(index);
        }

        let bytes = match resource.read(&path).await {
            Ok(bytes) => bytes,
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => continue,
            Err(_) => break,
        };
        let Some(decoded) = crate::assets::texture_decode::decode_tex_bytes_for_model(
            &bytes,
            kind,
        ) else {
            #[cfg(feature = "assembly-audit")]
            resource.assembly_choice("tex-decode", &path, None, None);
            continue;
        };
        let index = textures.len();
        textures.push(ModelTexture {
            path: path.clone(),
            kind,
            cube_mips: decoded.cube_mips,
            texel_layout: ModelTextureTexelLayout::Standard,
            width: decoded.width,
            height: decoded.height,
            array_size: decoded.array_size,
            array_layer_height: decoded.array_layer_height,
            rgba: decoded.rgba,
            rgba_f32: None,
            bc: decoded.bc,
        });
        #[cfg(feature = "assembly-audit")]
        resource.assembly_choice("tex", raw_texture_path, Some(&path), Some(_index));
        push_loaded_path(loaded_paths, path);
        return Some(index);
    }

    #[cfg(feature = "assembly-audit")]
    resource.assembly_choice("tex", raw_texture_path, None, None);
    None
}

#[derive(Clone, Copy, Debug)]
pub(super) struct MaterialSamplerRole {
    pub(super) texture_index: usize,
    pub(super) logical_role: MaterialSamplerLogicalRole,
    pub(super) kind: ModelTextureKind,
}

#[derive(Clone, Debug)]
pub(super) struct MaterialSamplerRecord {
    pub(super) texture_index: usize,
    pub(super) texture_usage: u32,
    pub(super) texture_usage_name: Option<String>,
    pub(super) flags: u32,
    pub(super) logical_role: Option<MaterialSamplerLogicalRole>,
    pub(super) kind: Option<ModelTextureKind>,
    pub(super) kind_source: Option<&'static str>,
}

#[derive(Default)]
pub(super) struct ComposedMaterialSemantics {
    pub(super) material_keys: HashMap<u32, ResolvedMaterialValue<u32>>,
    pub(super) material_constants: HashMap<u32, ResolvedMaterialValue<Vec<f32>>>,
    pub(super) resource_names: HashMap<u32, String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ResolvedMaterialValue<T> {
    pub(super) value: T,
    pub(super) source: &'static str,
}

impl ComposedMaterialSemantics {
    pub(super) fn has_material_key(&self, key: u32, value: u32) -> bool {
        self.material_keys.get(&key).map(|entry| entry.value) == Some(value)
    }

    pub(super) fn material_key_value(&self, key: u32) -> Option<u32> {
        self.material_keys.get(&key).map(|entry| entry.value)
    }

    fn sampler_kind_resolution(&self, texture_usage: u32) -> MaterialSamplerKindResolution {
        if let Some(name) = self.resource_names.get(&texture_usage) {
            let logical_role = classify_sampler_logical_role_name(name);
            return MaterialSamplerKindResolution {
                texture_usage_name: Some(name.clone()),
                logical_role,
                kind: logical_role.map(MaterialSamplerLogicalRole::texture_kind),
                kind_source: logical_role.map(|_| "shpkResourceName"),
            };
        }

        if let Some((name, logical_role)) = known_sampler_names()
            .iter()
            .find(|(name, _)| icexiv_data::shpk::name_id((name).as_bytes()) == texture_usage)
        {
            return MaterialSamplerKindResolution {
                texture_usage_name: Some((*name).to_string()),
                logical_role: Some(*logical_role),
                kind: Some(logical_role.texture_kind()),
                kind_source: Some("knownCrc"),
            };
        }

        MaterialSamplerKindResolution {
            texture_usage_name: None,
            logical_role: None,
            kind: None,
            kind_source: None,
        }
    }

    pub(super) fn material_constant_first_f32(&self, constant_id: u32) -> Option<f32> {
        self.material_constants
            .get(&constant_id)
            .and_then(|entry| entry.value.first())
            .copied()
    }

    pub(super) fn material_constant_f32_values(&self, constant_id: u32) -> Option<&[f32]> {
        self.material_constants
            .get(&constant_id)
            .map(|entry| entry.value.as_slice())
    }

    pub(super) fn apply_shader_package(&mut self, shader_package: &icexiv_data::shpk::Shpk<'_>) {
        use icexiv_data::shpk::{KeyGroup, ResourceKind};

        for group in [KeyGroup::Material, KeyGroup::System, KeyGroup::Scene] {
            for index in 0..shader_package.key_count(group) {
                if let Ok(key) = shader_package.key(group, index) {
                    self.apply_shader_package_key_default(key.id, key.default_value);
                }
            }
        }

        for kind in [
            ResourceKind::Sampler,
            ResourceKind::Constant,
            ResourceKind::Texture,
            ResourceKind::UnorderedAccess,
        ] {
            for index in 0..shader_package.resource_count(kind) {
                if let Ok(parameter) = shader_package.resource(kind, index) {
                    self.register_resource_parameter(parameter);
                }
            }
        }
    }

    pub(super) fn apply_material(&mut self, material: &ParsedMaterial) {
        for key in &material.shader_keys {
            self.apply_material_key(key.category, key.value);
        }
    }

    pub(super) fn apply_shader_package_material_constants(&mut self, bytes: &[u8]) {
        for (id, values) in shader_package_material_defaults(bytes) {
            self.material_constants
                .entry(id)
                .or_insert(ResolvedMaterialValue {
                    value: values,
                    source: "shaderPackageDefault",
                });
        }
    }

    pub(super) fn apply_material_constants(&mut self, bytes: &[u8]) {
        for (id, values) in material_constants(bytes) {
            self.material_constants.insert(
                id,
                ResolvedMaterialValue {
                    value: values,
                    source: "materialOverride",
                },
            );
        }
    }

    pub(super) fn apply_shader_package_key_default(&mut self, key: u32, value: u32) {
        self.material_keys
            .entry(key)
            .or_insert(ResolvedMaterialValue {
                value,
                source: "shaderPackageDefault",
            });
    }

    pub(super) fn apply_material_key(&mut self, key: u32, value: u32) {
        self.material_keys.insert(
            key,
            ResolvedMaterialValue {
                value,
                source: "materialOverride",
            },
        );
    }

    pub(super) fn register_resource_parameter(
        &mut self,
        parameter: icexiv_data::shpk::Resource<'_>,
    ) {
        if parameter.slot == 2 {
            self.register_resource_name(String::from_utf8_lossy(parameter.name).into_owned());
        }
    }

    pub(super) fn register_resource_name(&mut self, name: String) {
        let id = icexiv_data::shpk::name_id(name.as_bytes());
        self.resource_names.insert(id, name);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MaterialSamplerKindResolution {
    texture_usage_name: Option<String>,
    logical_role: Option<MaterialSamplerLogicalRole>,
    kind: Option<ModelTextureKind>,
    kind_source: Option<&'static str>,
}

pub(super) async fn load_composed_material_semantics_from_async_resource<
    R: AsyncResource + ?Sized,
>(
    resource: &R,
    shader_package_name: &str,
    material: &ParsedMaterial,
    material_bytes: &[u8],
    loaded_paths: &mut Vec<String>,
) -> ComposedMaterialSemantics {
    let path = normalize_game_resource_path(&format!("shader/sm5/shpk/{shader_package_name}"));
    let bytes = resource.read(&path).await.ok();
    compose_material_semantics(
        &path,
        bytes.as_deref(),
        material,
        material_bytes,
        loaded_paths,
    )
}

fn compose_material_semantics(
    path: &str,
    shader_bytes: Option<&[u8]>,
    material: &ParsedMaterial,
    material_bytes: &[u8],
    loaded_paths: &mut Vec<String>,
) -> ComposedMaterialSemantics {
    let mut semantics = ComposedMaterialSemantics::default();
    if let Some(bytes) = shader_bytes
        && let Ok(package) = icexiv_data::shpk::Shpk::parse(bytes)
    {
        semantics.apply_shader_package(&package);
        semantics.apply_shader_package_material_constants(bytes);
        push_loaded_path(loaded_paths, path.to_owned());
    }
    semantics.apply_material(material);
    semantics.apply_material_constants(material_bytes);
    semantics
}

pub(super) struct MaterialColorSummary {
    pub(super) diffuse: [f32; 3],
    pub(super) specular: [f32; 3],
    pub(super) emissive: [f32; 3],
    pub(super) roughness: f32,
    pub(super) metalness: f32,
}

pub(super) fn add_unique_index(indices: &mut Vec<usize>, index: usize) {
    if !indices.contains(&index) {
        indices.push(index);
    }
}

pub(super) fn bake_weapon_color_table_textures(
    material_path: &str,
    rows: Option<&[ColorTableRowColors]>,
    index_texture: Option<usize>,
    bake_emissive: bool,
    textures: &mut Vec<ModelTexture>,
) -> Option<BakedWeaponTextureIndices> {
    let rows = rows?;
    let index_texture = textures.get(index_texture?)?;
    let width = index_texture.width;
    let height = index_texture.height;
    let tile_ramp_width = width.checked_mul(2)?;
    let id_rgba = index_texture.decoded_rgba();
    let baked = bake_color_table_ab_maps(rows, id_rgba.as_ref(), bake_emissive)?;
    let material_key = normalize_game_resource_path(material_path);

    let base_path = format!("baked://{material_key}#colorset-diffuse");
    let base_color = push_or_replace_baked_texture_with_float_channels(
        textures,
        base_path,
        ModelTextureKind::BaseColor,
        tile_ramp_width,
        height,
        baked.diffuse_ab_rgba,
        Some(baked.diffuse_ab_rgba_f32),
    );
    textures[base_color].texel_layout = ModelTextureTexelLayout::ColorTableRampAb;

    let specular = push_or_replace_baked_texture_with_float_channels(
        textures,
        format!("baked://{material_key}#colorset-specular"),
        ModelTextureKind::Specular,
        tile_ramp_width,
        height,
        baked.specular_ab_rgba,
        Some(baked.specular_ab_rgba_f32),
    );
    textures[specular].texel_layout = ModelTextureTexelLayout::ColorTableRampAb;

    let material_properties = push_or_replace_baked_texture_with_float_channels(
        textures,
        format!("baked://{material_key}#colorset-material-properties"),
        ModelTextureKind::MaterialProperties,
        tile_ramp_width,
        height,
        baked.material_ab_rgba,
        Some(baked.material_ab_rgba_f32),
    );
    textures[material_properties].texel_layout = ModelTextureTexelLayout::ColorTableRampAb;

    let tile_properties = push_or_replace_baked_texture(
        textures,
        format!("baked://{material_key}#colorset-tile-properties-ab"),
        ModelTextureKind::TileProperties,
        tile_ramp_width,
        height,
        baked.tile_properties_ab_rgba,
    );
    textures[tile_properties].texel_layout = ModelTextureTexelLayout::ColorTableTileRampAb;

    let sheen_properties = push_or_replace_baked_texture_with_float_channels(
        textures,
        format!("baked://{material_key}#colorset-sheen-properties"),
        ModelTextureKind::SheenProperties,
        tile_ramp_width,
        height,
        baked.sheen_properties_ab_rgba,
        Some(baked.sheen_properties_ab_rgba_f32),
    );
    textures[sheen_properties].texel_layout = ModelTextureTexelLayout::ColorTableRampAb;

    let sphere_properties = push_or_replace_baked_texture_with_float_channels(
        textures,
        format!("baked://{material_key}#colorset-sphere-properties"),
        ModelTextureKind::SphereProperties,
        tile_ramp_width,
        height,
        baked.sphere_properties_ab_rgba,
        Some(baked.sphere_properties_ab_rgba_f32),
    );
    textures[sphere_properties].texel_layout = ModelTextureTexelLayout::ColorTableRampAb;

    let tile_matrix = push_or_replace_baked_texture_with_float_channels(
        textures,
        format!("baked://{material_key}#colorset-tile-matrix-ab"),
        ModelTextureKind::TileMatrixProperties,
        tile_ramp_width,
        height,
        baked.tile_matrix_ab_rgba,
        Some(baked.tile_matrix_ab_rgba_f32),
    );
    textures[tile_matrix].texel_layout = ModelTextureTexelLayout::ColorTableTileRampAb;

    let emissive = if bake_emissive {
        baked.emissive_ab_rgba.map(|rgba| {
            let index = push_or_replace_baked_texture_with_float_channels(
                textures,
                format!("baked://{material_key}#colorset-emissive"),
                ModelTextureKind::Emissive,
                tile_ramp_width,
                height,
                rgba,
                baked.emissive_ab_rgba_f32,
            );
            textures[index].texel_layout = ModelTextureTexelLayout::ColorTableRampAb;
            index
        })
    } else {
        None
    };

    Some(BakedWeaponTextureIndices {
        base_color,
        specular,
        material_properties,
        tile_properties,
        sheen_properties,
        sphere_properties,
        tile_matrix,
        emissive,
    })
}

fn weapon_material_render_mode(alpha_mode: MaterialAlphaMode) -> MaterialRenderMode {
    match alpha_mode {
        MaterialAlphaMode::Opaque | MaterialAlphaMode::Mask => MaterialRenderMode::Opaque,
        MaterialAlphaMode::Blend => MaterialRenderMode::Transparent,
        MaterialAlphaMode::Glass => MaterialRenderMode::Glass,
    }
}

pub(super) fn weapon_material_alpha_mode(
    shader_package_name: &str,
    shader_flags: u32,
    texture_set: &WeaponTextureSet,
    alpha_test: bool,
    material_alpha_threshold: Option<f32>,
) -> MaterialAlphaMode {
    const ENABLE_TRANSLUCENCY: u32 = 0x10;
    let shader = shader_package_name.to_ascii_lowercase();
    // The client derives ApplyAlphaClip from the constant, not MTRL flags bit 2.
    // A diffuse atlas with unused transparent texels must never imply skin blending.
    if material_shader_family(Some(&shader)) == MaterialShaderFamily::Skin {
        return if material_alpha_threshold.is_some_and(|t| t > 0.0) {
            MaterialAlphaMode::Mask
        } else {
            MaterialAlphaMode::Opaque
        };
    }
    if shader.contains("glass") {
        MaterialAlphaMode::Glass
    } else if shader.contains("transparency") {
        MaterialAlphaMode::Blend
    } else if shader_flags & ENABLE_TRANSLUCENCY != 0 {
        MaterialAlphaMode::Blend
    } else if alpha_test && apply_alpha_test_material_key_applies(&shader) {
        MaterialAlphaMode::Mask
    } else if character_alpha_threshold_cutout_applies(
        shader_package_name,
        material_alpha_threshold,
    ) {
        MaterialAlphaMode::Mask
    } else if texture_set.has_alpha && !bg_color_change_alpha_is_dye_mask(&shader) {
        MaterialAlphaMode::Blend
    } else {
        MaterialAlphaMode::Opaque
    }
}

/// Installed `character*` shader packages default `g_AlphaThreshold` (`cb0[0].w`)
/// to `0.0` with no `ApplyAlphaTest` key, and discard when
/// `remappedVertexAlpha * normalAlphaChannel < g_AlphaThreshold`.
fn character_alpha_threshold_cutout_applies(
    shader_package_name: &str,
    material_alpha_threshold: Option<f32>,
) -> bool {
    matches!(
        crate::assets::model::material_shader_family(Some(shader_package_name)),
        crate::assets::model::MaterialShaderFamily::Character
            | crate::assets::model::MaterialShaderFamily::CharacterScroll
            | crate::assets::model::MaterialShaderFamily::CharacterTattoo
            | crate::assets::model::MaterialShaderFamily::CharacterOcclusion
            | crate::assets::model::MaterialShaderFamily::Hair
    ) && material_alpha_threshold.is_some_and(|threshold| threshold > 0.0)
}

/// bg 变色（家具染色）材质的漫反射 alpha 是染色遮罩而非透明度：
/// 遮罩为 0 的区域（非可染部件）在游戏中照常不透明渲染，
/// 不能因纹理含 alpha 通道而落入 Blend 透明显示。
fn bg_color_change_alpha_is_dye_mask(shader_package_name: &str) -> bool {
    let shader = shader_package_name
        .rsplit('/')
        .next()
        .unwrap_or(shader_package_name)
        .to_ascii_lowercase();
    matches!(shader.as_str(), "bgcolorchange.shpk" | "bgcrestchange.shpk")
}

fn apply_alpha_test_material_key_applies(shader_package_name: &str) -> bool {
    let shader = shader_package_name
        .rsplit('/')
        .next()
        .unwrap_or(shader_package_name)
        .to_ascii_lowercase();
    matches!(
        shader.as_str(),
        "bg.shpk"
            | "bgcolorchange.shpk"
            | "bgcrestchange.shpk"
            | "bgprop.shpk"
            | "bguvscroll.shpk"
            | "crystal.shpk"
            | "lightshaft.shpk"
    )
}

pub(super) fn weapon_material_opacity(mode: MaterialRenderMode) -> f32 {
    match mode {
        MaterialRenderMode::Opaque => 1.0,
        MaterialRenderMode::Transparent => 1.0,
        MaterialRenderMode::Glass => 1.0,
    }
}

fn material_render_backfaces(shader_flags: u32) -> bool {
    const HIDE_BACKFACES: u32 = 0x01;
    shader_flags & HIDE_BACKFACES == 0
}

fn default_alpha_threshold(_mode: MaterialAlphaMode) -> f32 {
    0.0
}

pub(super) fn composed_material_alpha_threshold(
    semantics: &ComposedMaterialSemantics,
) -> Option<f32> {
    semantics
        .material_constant_first_f32(G_ALPHA_THRESHOLD)
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 1.0))
}

pub(super) fn composed_material_transparency(
    semantics: &ComposedMaterialSemantics,
    shader_package_name: &str,
) -> f32 {
    let default = matches!(
        crate::assets::model::material_shader_family(Some(shader_package_name)),
        crate::assets::model::MaterialShaderFamily::Water
    )
    .then_some(1.0)
    .unwrap_or(0.0);
    composed_material_finite_constant(semantics, G_TRANSPARENCY, default).clamp(0.0, 1.0)
}

fn composed_vertical_fog(semantics: &ComposedMaterialSemantics) -> VerticalFogMaterial {
    // Main-view nodes of verticalfog.shpk, material key 0xdbd08c23.
    let key = semantics.material_key_value(0xdbd0_8c23);
    let fade =
        composed_material_finite_vec4_constant(semantics, 0xc7d0_db1a, [1000., 1500., 0., 0.]);
    let defaults = VerticalFogMaterial::default();
    let [scroll_x, scroll_y, _, _] = composed_material_finite_vec4_constant(semantics, 0x7218_1e22, [10., 0., 0., 0.]);
    VerticalFogMaterial {
        layer_color: composed_material_finite_vec4_constant(semantics, 0x35dc_0b6f, defaults.layer_color),
        scroll: [scroll_x, scroll_y],
        layer_depth: composed_material_finite_constant(semantics, 0xa929_5fef, defaults.layer_depth),
        layer_spread: composed_material_finite_constant(semantics, 0x0a00_b0a1, defaults.layer_spread),
        uv_scale: composed_material_finite_constant(semantics, 0xbfcc_6602, defaults.uv_scale),
        layer_density: composed_material_finite_constant(semantics, 0xd04c_b491, defaults.layer_density),
        color_falloff: composed_material_finite_constant(semantics, 0x94b4_0eee, defaults.color_falloff),
        color: composed_material_finite_vec4_constant(semantics, 0xd27c_58b9, defaults.color),
        density: composed_material_finite_constant(semantics, 0xbcba_70e1, defaults.density),
        radial_fade: matches!(key, Some(0x5492_90ea | 0xb03d_6544)).then_some([fade[0], fade[1]]),
        vertex_alpha: matches!(key, Some(0x0d39_94e3 | 0xb03d_6544)),
    }
}

#[test]
fn vertical_fog_material_key_selects_shader_inputs() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(composed_vertical_fog(&semantics), VerticalFogMaterial::default());
    semantics.material_constants.insert(0xc7d0_db1a, ResolvedMaterialValue {
        value: vec![3., 7.], source: "mtrl",
    });
    for (key, radial, vertex_alpha) in [
        (0x3477_5c9a, false, false),
        (0x5492_90ea, true, false),
        (0x0d39_94e3, false, true),
        (0xb03d_6544, true, true),
    ] {
        semantics.material_keys.insert(0xdbd0_8c23, ResolvedMaterialValue {
            value: key, source: "mtrl",
        });
        let fog = composed_vertical_fog(&semantics);
        assert_eq!(fog.radial_fade, radial.then_some([3., 7.]));
        assert_eq!(fog.vertex_alpha, vertex_alpha);
    }
}

pub(super) fn composed_material_water_deep_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(
        semantics,
        G_WATER_DEEP_COLOR,
        [0.3529, 0.372_549, 0.3921, 1.0],
    )
}

pub(super) fn composed_material_water_refraction_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(
        semantics,
        G_WATER_REFRACTION_COLOR,
        [0.4117, 0.4313, 0.4509, 1.0],
    )
}

fn lip_roughness_scale(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, 0x3632_401a, 0.7).max(0.)
}

fn water_optics(
    package: &str,
    semantics: &ComposedMaterialSemantics,
) -> Option<crate::assets::model::WaterOptics> {
    use crate::assets::model::{WaterColorMode, WaterOptics};
    let river = package.eq_ignore_ascii_case("river.shpk");
    if !river && !package.eq_ignore_ascii_case("water.shpk") {
        return None;
    }
    let defaults = WaterOptics::package_default(river);
    let scalar = |id, default| composed_material_finite_constant(semantics, id, default);
    let color_mode = match semantics.material_key_value(0xf8ef_655e) {
        Some(0x0840_4ec3) => WaterColorMode::Depth,
        Some(0xe6a6_ad27) => WaterColorMode::WaterDepth,
        _ => WaterColorMode::Distance,
    };
    let speed = composed_material_finite_vec4_constant(semantics, 0xe4c6_8ff3, [1.; 4]);
    Some(WaterOptics {
        color_mode,
        shore_foam: (!river && semantics.has_material_key(0x2898_1633, 0xdd54_e76c)).then(|| {
            let noise = composed_material_finite_vec4_constant(semantics, 0x0ff9_5b0c, [0.1; 4]);
            crate::assets::model::ShoreFoam {
                scale: scalar(0xa3ea_47ac, 50.),
                speed: scalar(0x408a_9cde, 15.),
                depth_rate: scalar(0x5d26_b262, 0.5).max(0.),
                distortion: [noise[0], noise[1]],
            }
        }),
        caustics_power: scalar(0x7071_f15d, defaults.caustics_power).max(0.),
        depth_rate: scalar(0x1624_f841, defaults.depth_rate).max(0.),
        reflection_power: scalar(0x223a_3329, defaults.reflection_power),
        distance_offset: scalar(0xb976_6dbb, defaults.distance_offset),
        shore_rate: scalar(0x2a57_c3cc, defaults.shore_rate).max(0.),
        sea_wave_scale: scalar(0xa5ff_109a, defaults.sea_wave_scale),
        wave_time: [
            scalar(0x8eb9_d2a6, defaults.wave_time[0]),
            scalar(0x6ee5_bf35, defaults.wave_time[1]),
        ],
        wave_scale: composed_material_finite_vec4_constant(
            semantics,
            0x5b22_e864,
            defaults.wave_scale,
        ),
        wave_speed: [speed[0], speed[1]],
        second_normal_scale: scalar(0x0dd8_3e61, defaults.second_normal_scale),
    })
}

fn river_whitecap_parameters(semantics: &ComposedMaterialSemantics) -> crate::assets::model::RiverWhitecap {
    // river VS1: material registers 7.xy/zw and 8.xy scale the three layers.
    let scale = |id, default| {
        let [x, y, _, _] = composed_material_finite_vec4_constant(semantics, id, [default; 4]);
        [x, y]
    };
    let [a, b, c, _] = composed_material_finite_vec4_constant(
        semantics, 0x408a_9cde, [6., 3., 3., 0.],
    );
    crate::assets::model::RiverWhitecap {
        uv_scales: [scale(0xb33d_b142, 4.), scale(0x312b_69c1, 4.), scale(0x113b_afdf, 8.)],
        scroll_speeds: [a, b, c],
        time_scale: composed_material_finite_constant(semantics, 0x8eb9_d2a6, 15.),
    }
}

pub(super) fn composed_material_water_whitecap_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(
        semantics,
        G_WATER_WHITECAP_COLOR,
        [0.4509, 0.4705, 0.4901, 0.3],
    )
}

pub(super) fn composed_material_draw_depth_mode(
    semantics: &ComposedMaterialSemantics,
) -> MaterialDrawDepthMode {
    match semantics.material_key_value(DRAW_DEPTH_MODE) {
        None => MaterialDrawDepthMode::None,
        Some(DRAW_DEPTH_MODE_DITHER) => MaterialDrawDepthMode::Dither,
        Some(_) => MaterialDrawDepthMode::Unknown,
    }
}

pub(super) fn composed_material_lighting_mode(
    semantics: &ComposedMaterialSemantics,
) -> MaterialLightingMode {
    match semantics.material_key_value(ENABLE_LIGHTING) {
        None => MaterialLightingMode::Default,
        Some(ENABLE_LIGHTING_ON) => MaterialLightingMode::Enabled,
        Some(ENABLE_LIGHTING_OFF) => MaterialLightingMode::Disabled,
        Some(_) => MaterialLightingMode::Unknown,
    }
}

pub(super) fn composed_material_flow_mode(
    semantics: &ComposedMaterialSemantics,
) -> MaterialFlowMode {
    match semantics.material_key_value(CATEGORY_FLOW_MAP_TYPE) {
        None | Some(FLOW_MAP_STANDARD) => MaterialFlowMode::Standard,
        Some(FLOW_MAP_FLOW) => MaterialFlowMode::Flow,
        Some(_) => MaterialFlowMode::Unknown,
    }
}

pub(super) fn composed_material_specular_type(
    semantics: &ComposedMaterialSemantics,
) -> (MaterialSpecularType, Option<u32>) {
    let raw = semantics.material_key_value(CATEGORY_SPECULAR_TYPE);
    let value = match raw {
        None | Some(SPECULAR_TYPE_DEFAULT) => MaterialSpecularType::Default,
        Some(SPECULAR_TYPE_MASK) => MaterialSpecularType::Mask,
        Some(_) => MaterialSpecularType::Unknown,
    };
    (value, raw)
}

pub(super) fn composed_material_value_mode(
    semantics: &ComposedMaterialSemantics,
) -> (MaterialValueMode, Option<u32>) {
    let raw = semantics.material_key_value(GET_VALUES);
    let value = match raw {
        None | Some(GET_VALUES_SINGLE) => MaterialValueMode::Single,
        Some(GET_VALUES_MULTI) => MaterialValueMode::Multi,
        Some(GET_ALPHA_MULTI_VALUES) => MaterialValueMode::AlphaMulti,
        Some(GET_ALPHA_MULTI_VALUES2) => MaterialValueMode::AlphaMulti2,
        Some(GET_ALPHA_MULTI_VALUES3) => MaterialValueMode::AlphaMulti3,
        Some(GET_VALUES_MULTI_MATERIAL) => MaterialValueMode::MultiMaterial,
        Some(GET_VALUES_COMPATIBILITY) => MaterialValueMode::Compatibility,
        Some(_) => MaterialValueMode::Unknown,
    };
    (value, raw)
}

pub(super) fn composed_material_uses_compatibility_values(
    semantics: &ComposedMaterialSemantics,
) -> bool {
    semantics.material_key_value(GET_VALUES) == Some(GET_VALUES_COMPATIBILITY)
        || semantics.material_key_value(GET_VALUES_TEXTURE_TYPE)
            == Some(GET_VALUES_TEXTURE_TYPE_COMPATIBILITY)
}

pub(super) fn composed_material_sub_color_mode(
    semantics: &ComposedMaterialSemantics,
) -> MaterialSubColorMode {
    match semantics.material_key_value(GET_SUB_COLOR) {
        None => MaterialSubColorMode::None,
        Some(GET_SUB_COLOR_FACE) => MaterialSubColorMode::Face,
        Some(GET_SUB_COLOR_HAIR) => MaterialSubColorMode::Hair,
        Some(_) => MaterialSubColorMode::Unknown,
    }
}

pub(super) fn composed_material_decal_color_mode(
    semantics: &ComposedMaterialSemantics,
) -> (MaterialDecalColorMode, Option<u32>) {
    let raw = semantics.material_key_value(GET_DECAL_COLOR);
    let value = match raw {
        None | Some(GET_DECAL_COLOR_OFF) => MaterialDecalColorMode::Off,
        Some(GET_DECAL_COLOR_ALPHA) => MaterialDecalColorMode::Alpha,
        Some(GET_DECAL_COLOR_RGBA) => MaterialDecalColorMode::Rgba,
        Some(_) => MaterialDecalColorMode::Unknown,
    };
    (value, raw)
}

pub(super) fn composed_material_skin_value_mode(
    semantics: &ComposedMaterialSemantics,
) -> MaterialSkinValueMode {
    match semantics.material_key_value(GET_MATERIAL_VALUE) {
        None => MaterialSkinValueMode::None,
        Some(GET_MATERIAL_VALUE_FACE) => MaterialSkinValueMode::Face,
        Some(GET_MATERIAL_VALUE_BODY) => MaterialSkinValueMode::Body,
        Some(GET_MATERIAL_VALUE_BODY_JJM) => MaterialSkinValueMode::BodyJjm,
        Some(GET_MATERIAL_VALUE_FACE_EMISSIVE) => MaterialSkinValueMode::FaceEmissive,
        Some(_) => MaterialSkinValueMode::Unknown,
    }
}

pub(super) fn composed_material_character_scroll_variant(
    semantics: &ComposedMaterialSemantics,
) -> (MaterialCharacterScrollVariant, Option<u32>) {
    let raw = semantics.material_key_value(CHARACTER_SCROLL_VARIANT);
    let variant = match raw {
        None => MaterialCharacterScrollVariant::None,
        Some(CHARACTER_SCROLL_VARIANT_69EB4AE0) => MaterialCharacterScrollVariant::Value69eb4ae0,
        Some(CHARACTER_SCROLL_VARIANT_D21B9BED) => MaterialCharacterScrollVariant::ValueD21b9bed,
        Some(CHARACTER_SCROLL_VARIANT_9A8A46F5) => MaterialCharacterScrollVariant::Value9a8a46f5,
        Some(_) => MaterialCharacterScrollVariant::Unknown,
    };
    (variant, raw)
}

pub(super) fn composed_material_character_scroll_slot0(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    [
        composed_material_finite_constant(semantics, G_CHARACTER_SCROLL_SCALE_U0, 1.0),
        composed_material_finite_constant(semantics, G_CHARACTER_SCROLL_SCALE_V0, 1.0),
        composed_material_finite_constant(semantics, G_CHARACTER_SCROLL_SPEED_U0, 0.0),
        composed_material_finite_constant(semantics, G_CHARACTER_SCROLL_SPEED_V0, 0.0),
    ]
}

pub(super) fn composed_material_character_scroll_slot1(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    [
        composed_material_finite_constant(semantics, G_CHARACTER_SCROLL_SCALE_U1, 1.0),
        composed_material_finite_constant(semantics, G_CHARACTER_SCROLL_SCALE_V1, 1.0),
        composed_material_finite_constant(semantics, G_CHARACTER_SCROLL_SPEED_U1, 0.0),
        composed_material_finite_constant(semantics, G_CHARACTER_SCROLL_SPEED_V1, 0.0),
    ]
}

pub(super) fn composed_material_lightshaft_type(
    semantics: &ComposedMaterialSemantics,
) -> (MaterialLightShaftType, Option<u32>) {
    let raw = semantics.material_key_value(LIGHTSHAFT_TYPE);
    let value = match raw {
        None => MaterialLightShaftType::None,
        Some(LIGHTSHAFT_TYPE_0) => MaterialLightShaftType::Type0,
        Some(LIGHTSHAFT_TYPE_1) => MaterialLightShaftType::Type1,
        Some(_) => MaterialLightShaftType::Unknown,
    };
    (value, raw)
}

pub(super) fn composed_material_alpha_aperture(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_ALPHA_APERTURE, 2.0)
}

pub(super) fn composed_material_alpha_offset(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_ALPHA_OFFSET, 0.0)
}

pub(super) fn composed_material_vertex_alpha_to_one(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_VERTEX_ALPHA_TO_ONE, 0.0)
}

pub(super) fn composed_material_shadow_alpha_threshold(
    semantics: &ComposedMaterialSemantics,
) -> f32 {
    composed_material_finite_constant(semantics, G_SHADOW_ALPHA_THRESHOLD, 0.5).clamp(0.0, 1.0)
}

pub(super) fn composed_material_glass_ior(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_GLASS_IOR, 1.0)
}

pub(super) fn composed_material_glass_thickness_max(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_GLASS_THICKNESS_MAX, 0.01)
}

pub(super) fn composed_material_normal_scale(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_normal_scale_constant(semantics, G_NORMAL_SCALE)
}

pub(super) fn composed_material_multi_normal_scale(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_normal_scale_constant(semantics, G_MULTI_NORMAL_SCALE)
}

pub(super) fn composed_material_detail_normal_scale(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_normal_scale_constant(semantics, G_DETAIL_NORMAL_SCALE)
}

pub(super) fn composed_material_multi_detail_normal_scale(
    semantics: &ComposedMaterialSemantics,
) -> f32 {
    composed_material_normal_scale_constant(semantics, G_MULTI_DETAIL_NORMAL_SCALE)
}

fn composed_material_normal_scale_constant(
    semantics: &ComposedMaterialSemantics,
    constant_id: u32,
) -> f32 {
    semantics
        .material_constant_first_f32(constant_id)
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0.0, 4.0))
        .unwrap_or(1.0)
}

pub(super) fn composed_material_tile_index(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_TILE_INDEX, 0.0)
}

pub(super) fn composed_material_tile_alpha(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_TILE_ALPHA, 1.0)
}

pub(super) fn composed_material_tile_scale(semantics: &ComposedMaterialSemantics) -> [f32; 2] {
    let mut scale = [16.0, 16.0];
    if let Some(values) = semantics.material_constant_f32_values(G_TILE_SCALE) {
        for (target, value) in scale.iter_mut().zip(values.iter().copied()) {
            if value.is_finite() {
                *target = value;
            }
        }
    }
    scale
}

pub(super) fn composed_material_toon_index(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_TOON_INDEX, 0.0)
}

pub(super) fn composed_material_toon_light_scale(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_TOON_LIGHT_SCALE, 2.0)
}

pub(super) fn composed_material_toon_light_spec_aperture(
    semantics: &ComposedMaterialSemantics,
) -> f32 {
    composed_material_finite_constant(semantics, G_TOON_LIGHT_SPEC_APERTURE, 50.0)
}

pub(super) fn composed_material_toon_reflection_scale(
    semantics: &ComposedMaterialSemantics,
) -> f32 {
    composed_material_finite_constant(semantics, G_TOON_REFLECTION_SCALE, 2.5)
}

pub(super) fn composed_material_toon_spec_index(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_TOON_SPEC_INDEX, 4.0e-45)
}

pub(super) fn composed_material_sheen_rate(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_SHEEN_RATE, 0.0)
}

pub(super) fn composed_material_sheen_tint_rate(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_SHEEN_TINT_RATE, 0.0)
}

pub(super) fn composed_material_sheen_aperture(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_SHEEN_APERTURE, 1.0)
}

pub(super) fn composed_material_sphere_map_index(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_SPHERE_MAP_INDEX, 0.0)
}

pub(super) fn composed_material_detail_id(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_DETAIL_ID, 0.0)
}

pub(super) fn composed_material_multi_detail_id(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_MULTI_DETAIL_ID, 0.0)
}

pub(super) fn composed_material_detail_color(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_DETAIL_COLOR, [0.5, 0.5, 0.5, 1.0])
}

pub(super) fn composed_material_multi_detail_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_MULTI_DETAIL_COLOR, [0.5, 0.5, 0.5, 1.0])
}

pub(super) fn composed_material_detail_color_strength(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_DETAIL_COLOR_STRENGTH, [0.3; 4])
}

fn composed_vertex_color_emissive(
    semantics: &ComposedMaterialSemantics,
    family: MaterialShaderFamily,
) -> bool {
    family.has_vertex_color_mode()
        && semantics.has_material_key(CATEGORY_VERTEX_COLOR_MODE, VERTEX_COLOR_EMISSIVE)
}

#[test]
fn bg_noise_selectors_and_default_ranges_match_package() {
    let mut semantics = ComposedMaterialSemantics::default();
    for (key, mask) in [
        (0x88a3_965a, 0), (0x1e31_4009, 1), (0x6936_709f, 2), (0x9807_bac4, 3),
    ] {
        semantics.material_keys.insert(0x36f7_2d5f, ResolvedMaterialValue { value: key, source: "material" });
        let bg = composed_bg_surface(&semantics);
        assert_eq!(bg.noise_layers, mask);
        assert_eq!(bg.noise_range, [50., 100., 50., 100.]);
    }
}

fn composed_bg_surface(
    semantics: &ComposedMaterialSemantics,
) -> crate::assets::model::BgSurfaceParameters {
    let rgb = |id| {
        let [r, g, b, _] = composed_material_finite_vec4_constant(semantics, id, [1.; 4]);
        [r, g, b]
    };
    crate::assets::model::BgSurfaceParameters {
        noise_layers: match semantics.material_key_value(0x36f7_2d5f) {
            Some(0x1e31_4009) => 1,
            Some(0x6936_709f) => 2,
            Some(0x9807_bac4) => 3,
            _ => 0,
        },
        noise_range: composed_material_finite_vec4_constant(
            semantics, 0xb8ac_ce58, crate::assets::model::default_bg_noise_range(),
        ),
        specular: rgb(G_SPECULAR_COLOR),
        multi_specular: rgb(G_MULTI_SPECULAR_COLOR),
        alpha_multi_param: composed_material_finite_vec4_constant(
            semantics,
            G_ALPHA_MULTI_PARAM,
            [0.; 4],
        ),
        emissive_glare_power: composed_material_finite_constant(
            semantics,
            G_EMISSIVE_GLARE_POWER,
            1.,
        ),
    }
}

pub(super) fn composed_material_shader_diffuse_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_DIFFUSE_COLOR, [1.0; 4])
}

pub(super) fn composed_material_shader_multi_diffuse_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_MULTI_DIFFUSE_COLOR, [1.0; 4])
}

pub(super) fn composed_material_shader_emissive_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_EMISSIVE_COLOR, [0.0, 0.0, 0.0, 1.0])
}

pub(super) fn composed_material_shader_multi_emissive_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_MULTI_EMISSIVE_COLOR, [0.0, 0.0, 0.0, 1.0])
}

pub(super) fn composed_material_outline_color(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_OUTLINE_COLOR, [0.0, 0.0, 0.0, 1.0])
}

pub(super) fn composed_material_outline_width(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_OUTLINE_WIDTH, 0.0)
}

pub(super) fn composed_material_specular_color_mask(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_SPECULAR_COLOR_MASK, [1.0; 4])
}

pub(super) fn composed_material_ssao_mask(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_SSAO_MASK, 1.0)
}

pub(super) fn composed_material_ambient_occlusion_mask(
    semantics: &ComposedMaterialSemantics,
) -> Option<f32> {
    semantics
        .material_constant_f32_values(G_AMBIENT_OCCLUSION_MASK)
        .and_then(|values| values.first())
        .copied()
        .filter(|value| value.is_finite())
}

pub(super) fn composed_material_texture_mip_bias(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_TEXTURE_MIP_BIAS, 0.0)
}

pub(super) fn composed_material_tile_mip_bias_offset(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_TILE_MIP_BIAS_OFFSET, 0.0)
}

pub(super) fn composed_material_vertex_movement_scale(
    semantics: &ComposedMaterialSemantics,
) -> f32 {
    composed_material_finite_constant(semantics, G_VERTEX_MOVEMENT_SCALE, 1.0)
}

pub(super) fn composed_material_vertex_movement_max_length(
    semantics: &ComposedMaterialSemantics,
) -> f32 {
    composed_material_finite_constant(semantics, G_VERTEX_MOVEMENT_MAX_LENGTH, 1.0)
}

pub(super) fn composed_material_shadow_pos_offset(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_SHADOW_POS_OFFSET, 0.0)
}

pub(super) fn composed_material_detail_color_uv_scale(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_DETAIL_COLOR_UV_SCALE, [4.0; 4])
}

pub(super) fn composed_material_detail_normal_uv_scale(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_DETAIL_NORMAL_UV_SCALE, [4.0; 4])
}

pub(super) fn composed_material_uv_scroll(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    let raw = composed_material_finite_vec4_constant(semantics, G_UV_SCROLL_TIME, [0.0; 4]);
    [-raw[0], raw[1], -raw[2], raw[3]]
}

fn composed_material_color_uv_scale(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_COLOR_UV_SCALE, [1.0; 4])
}

fn composed_material_normal_uv_scale(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_NORMAL_UV_SCALE, [1.0; 4])
}

fn composed_material_specular_uv_scale(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_SPECULAR_UV_SCALE, [1.0; 4])
}

pub(super) fn composed_material_white_eye_color(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_WHITE_EYE_COLOR, [1.0, 1.0, 1.0, 0.0])
}

pub(super) fn composed_material_iris_ring_color(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_IRIS_RING_COLOR, [1.0, 1.0, 1.0, 1.0])
}

pub(super) fn composed_material_iris_ring_emissive_intensity(
    semantics: &ComposedMaterialSemantics,
) -> f32 {
    composed_material_finite_vec4_constant(
        semantics,
        G_IRIS_RING_EMISSIVE_INTENSITY,
        [0.25, 0.0, 0.0, 0.0],
    )[0]
}

pub(super) fn composed_material_iris_ring_uv_radius(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 2] {
    let values = composed_material_finite_vec4_constant(
        semantics,
        G_IRIS_RING_UV_RADIUS,
        [0.158, 0.174, 0.0, 0.0],
    );
    [values[0], values[1]]
}

pub(super) fn composed_material_iris_ring_uv_fade_width(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 2] {
    let values = composed_material_finite_vec4_constant(
        semantics,
        G_IRIS_RING_UV_FADE_WIDTH,
        [0.04, 0.02, 0.0, 0.0],
    );
    [values[0], values[1]]
}

pub(super) fn composed_material_lightshaft_color(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_LIGHTSHAFT_COLOR, [1.0; 4])
}

pub(super) fn composed_material_lightshaft_tex_anim(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_LIGHTSHAFT_TEX_ANIM, [0.0; 4])
}

pub(super) fn composed_material_lightshaft_tex_u(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_LIGHTSHAFT_TEX_U, [1.0, 0.0, 0.0, 0.0])
}

pub(super) fn composed_material_lightshaft_tex_v(
    semantics: &ComposedMaterialSemantics,
) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_LIGHTSHAFT_TEX_V, [0.0, 1.0, 0.0, 0.0])
}

pub(super) fn composed_material_lightshaft_ray(semantics: &ComposedMaterialSemantics) -> [f32; 4] {
    composed_material_finite_vec4_constant(semantics, G_LIGHTSHAFT_RAY, [0.0; 4])
}

pub(super) fn composed_material_lightshaft_angle_clip(
    semantics: &ComposedMaterialSemantics,
) -> f32 {
    composed_material_finite_constant(semantics, G_LIGHTSHAFT_ANGLE_CLIP, 0.0)
}

pub(super) fn composed_material_lightshaft_near_clip(semantics: &ComposedMaterialSemantics) -> f32 {
    composed_material_finite_constant(semantics, G_LIGHTSHAFT_NEAR_CLIP, 0.25)
}

fn composed_material_finite_vec4_constant(
    semantics: &ComposedMaterialSemantics,
    constant_id: u32,
    default: [f32; 4],
) -> [f32; 4] {
    let mut values = default;
    if let Some(source) = semantics.material_constant_f32_values(constant_id) {
        for (target, value) in values.iter_mut().zip(source.iter().copied()) {
            if value.is_finite() {
                *target = value;
            }
        }
    }
    values
}

fn composed_material_finite_constant(
    semantics: &ComposedMaterialSemantics,
    constant_id: u32,
    default: f32,
) -> f32 {
    semantics
        .material_constant_first_f32(constant_id)
        .filter(|value| value.is_finite())
        .unwrap_or(default)
}

pub(super) fn reuse_loaded_material_for_missing_reference(
    material: ModelMaterial,
    loaded_materials: &[ModelMaterial],
) -> ModelMaterial {
    if material.path.is_some() {
        return material;
    }
    let Some(source) = loaded_materials.iter().find(|source| {
        source.material_index == material.material_index
            && source.path.is_some()
            && source.reference_fallback.is_none()
    }) else {
        return material;
    };

    let reference_fallback = ModelMaterialReferenceFallback {
        kind: ModelMaterialReferenceFallbackKind::SameIndexLoadedMaterial,
        requested_name: material.name.clone(),
        source_slot: source.slot,
        source_material_index: source.material_index,
        source_name: source.name.clone(),
        source_path: source.path.clone().expect("filtered material path"),
    };
    let mut reused = source.clone();
    reused.slot = material.slot;
    reused.material_index = material.material_index;
    reused.name = material.name;
    reused.reference_fallback = Some(reference_fallback);
    reused
}

pub(super) fn resolve_loaded_color_table_reference(
    slot: usize,
    material_index: u16,
    material_name: &str,
    material_path: &str,
    rows: &mut Option<Vec<ColorTableRowColors>>,
    dye_table: &mut Option<ModelColorDyeTable>,
    sources: &mut HashMap<u16, LoadedMaterialColorTable>,
) -> Option<ModelMaterialReferenceFallback> {
    if rows
        .as_deref()
        .is_some_and(color_table_rows_are_neutral_placeholder)
    {
        if let Some(source) = sources.get(&material_index).cloned() {
            *rows = Some(source.rows.clone());
            *dye_table = source.dye_table.clone();
            return Some(ModelMaterialReferenceFallback {
                kind: ModelMaterialReferenceFallbackKind::SameIndexLoadedColorTable,
                requested_name: material_name.to_string(),
                source_slot: source.slot,
                source_material_index: source.material_index,
                source_name: source.name,
                source_path: source.path,
            });
        }
    }

    if let Some(rows) = rows
        .as_ref()
        .filter(|rows| color_table_rows_have_visible_values(rows))
    {
        sources
            .entry(material_index)
            .or_insert_with(|| LoadedMaterialColorTable {
                slot,
                material_index,
                name: material_name.to_string(),
                path: material_path.to_string(),
                rows: rows.clone(),
                dye_table: dye_table.clone(),
            });
    }
    None
}

pub(super) fn loaded_color_table_reference_index_texture(
    reference: Option<&ModelMaterialReferenceFallback>,
    loaded_materials: &[ModelMaterial],
) -> Option<usize> {
    let reference = reference?;
    if !matches!(
        reference.kind,
        ModelMaterialReferenceFallbackKind::SameIndexLoadedColorTable
    ) {
        return None;
    }

    loaded_materials
        .iter()
        .find(|material| {
            material.slot == reference.source_slot
                && material.material_index == reference.source_material_index
        })
        .and_then(|material| material.index_texture)
}

fn color_table_rows_are_neutral_placeholder(rows: &[ColorTableRowColors]) -> bool {
    !rows.is_empty()
        && rows.iter().all(|row| {
            vec3_approximately(row.diffuse, [1.0; 3])
                && vec3_approximately(row.specular, [1.0; 3])
                && vec3_approximately(row.emissive, [0.0; 3])
        })
}

fn color_table_rows_have_visible_values(rows: &[ColorTableRowColors]) -> bool {
    rows.iter().any(|row| {
        !vec3_approximately(row.diffuse, [1.0; 3])
            || !vec3_approximately(row.specular, [1.0; 3])
            || !vec3_approximately(row.emissive, [0.0; 3])
    })
}

fn vec3_approximately(left: [f32; 3], right: [f32; 3]) -> bool {
    left.into_iter()
        .zip(right)
        .all(|(left, right)| (left - right).abs() <= 1.0e-4)
}

pub(super) fn brighter_color(current: [f32; 3], candidate: [f32; 3]) -> [f32; 3] {
    let current_luma = current[0] * 0.2126 + current[1] * 0.7152 + current[2] * 0.0722;
    let candidate_luma = candidate[0] * 0.2126 + candidate[1] * 0.7152 + candidate[2] * 0.0722;
    if candidate_luma > current_luma {
        candidate
    } else {
        current
    }
}

pub(super) fn parse_material_sampler_roles(
    bytes: &[u8],
    semantics: &ComposedMaterialSemantics,
) -> Vec<MaterialSamplerRole> {
    parse_material_sampler_records(bytes, semantics)
        .into_iter()
        .filter_map(|record| match (record.logical_role, record.kind) {
            (Some(logical_role), Some(kind)) => Some(MaterialSamplerRole {
                texture_index: record.texture_index,
                logical_role,
                kind,
            }),
            _ => None,
        })
        .collect()
}

pub(super) fn parse_material_sampler_records(
    bytes: &[u8],
    semantics: &ComposedMaterialSemantics,
) -> Vec<MaterialSamplerRecord> {
    let Some(layout) = material_shader_table_layout(bytes) else {
        return Vec::new();
    };
    let mut sampler_offset = layout.sampler_offset;

    let mut records = Vec::new();
    for _ in 0..layout.sampler_count {
        let Some(texture_usage) = read_u32_le(bytes, sampler_offset) else {
            return records;
        };
        let Some(flags) = read_u32_le(bytes, sampler_offset + 4) else {
            return records;
        };
        let Some(texture_index) = bytes.get(sampler_offset + 8).copied().map(usize::from) else {
            return records;
        };
        if texture_index < layout.texture_count {
            let resolution = semantics.sampler_kind_resolution(texture_usage);
            records.push(MaterialSamplerRecord {
                texture_index,
                texture_usage,
                texture_usage_name: resolution.texture_usage_name,
                flags,
                logical_role: resolution.logical_role,
                kind: resolution.kind,
                kind_source: resolution.kind_source,
            });
        }
        let Some(next) = checked_advance(sampler_offset, 12, bytes.len()) else {
            return records;
        };
        sampler_offset = next;
    }

    records
}

pub(super) fn parse_material_shader_flags(bytes: &[u8]) -> u32 {
    material_shader_table_layout(bytes)
        .and_then(|layout| read_u32_le(bytes, layout.table_offset + 8))
        .unwrap_or(0)
}

pub(super) fn material_constants(bytes: &[u8]) -> Vec<(u32, Vec<f32>)> {
    let Some(layout) = material_shader_table_layout(bytes) else {
        return Vec::new();
    };
    let mut constant_offset = layout.constant_offset;
    let mut constants = Vec::new();

    for _ in 0..layout.constant_count {
        let Some(id) = read_u32_le(bytes, constant_offset) else {
            return constants;
        };
        let Some(value_offset) = read_u16_le(bytes, constant_offset + 4).map(usize::from) else {
            return constants;
        };
        let Some(value_size) = read_u16_le(bytes, constant_offset + 6).map(usize::from) else {
            return constants;
        };
        if value_size >= 4
            && value_offset.saturating_add(value_size) <= layout.shader_value_list_size
        {
            let value_start = match layout.shader_values_offset.checked_add(value_offset) {
                Some(value_start) => value_start,
                None => return constants,
            };
            if let Some(values) = read_f32_values(bytes, value_start, value_size / 4) {
                constants.push((id, values));
            }
        }
        let Some(next) = checked_advance(constant_offset, 8, bytes.len()) else {
            return constants;
        };
        constant_offset = next;
    }

    constants
}

pub(super) fn material_constant_debug(bytes: &[u8]) -> Vec<MaterialConstantDebug> {
    let Some(layout) = material_shader_table_layout(bytes) else {
        return Vec::new();
    };
    let mut constant_offset = layout.constant_offset;
    let mut constants = Vec::new();

    for _ in 0..layout.constant_count {
        let Some(id) = read_u32_le(bytes, constant_offset) else {
            return constants;
        };
        let Some(value_offset) = read_u16_le(bytes, constant_offset + 4) else {
            return constants;
        };
        let Some(value_size) = read_u16_le(bytes, constant_offset + 6) else {
            return constants;
        };

        let value_offset_usize = usize::from(value_offset);
        let value_size_usize = usize::from(value_size);
        let mut raw_values = Vec::new();
        let mut values = Vec::new();

        if value_size_usize >= 4
            && value_offset_usize.saturating_add(value_size_usize) <= layout.shader_value_list_size
        {
            let Some(value_start) = layout.shader_values_offset.checked_add(value_offset_usize)
            else {
                return constants;
            };
            let value_count = value_size_usize / 4;
            for index in 0..value_count {
                let value_offset = value_start + index * 4;
                let Some(raw_value) = read_u32_le(bytes, value_offset) else {
                    return constants;
                };
                let Some(value) = read_f32_le(bytes, value_offset) else {
                    return constants;
                };
                raw_values.push(raw_value);
                values.push(value);
            }
        }

        constants.push(MaterialConstantDebug {
            id,
            id_hex: hex_u32(id),
            value_offset,
            value_size,
            value_count: raw_values.len(),
            raw_values_hex: raw_values.iter().copied().map(hex_u32).collect(),
            raw_values,
            values,
        });

        let Some(next) = checked_advance(constant_offset, 8, bytes.len()) else {
            return constants;
        };
        constant_offset = next;
    }

    constants
}

pub(super) fn shader_package_material_defaults(bytes: &[u8]) -> Vec<(u32, Vec<f32>)> {
    shader_package_material_parameters_for_platform(bytes, crate::assets::resource::Platform::Win32)
        .into_iter()
        .filter_map(|parameter| {
            parameter
                .default_values
                .map(|values| (parameter.id, values))
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ShaderPackageMaterialParameter {
    pub(super) id: u32,
    pub(super) byte_offset: u16,
    pub(super) byte_size: u16,
    pub(super) default_values: Option<Vec<f32>>,
}

pub(super) fn shader_package_material_parameters_for_platform(
    bytes: &[u8],
    platform: crate::assets::resource::Platform,
) -> Vec<ShaderPackageMaterialParameter> {
    let Some(layout) = shader_package_material_defaults_layout(bytes, platform) else {
        return Vec::new();
    };

    let mut parameters = Vec::new();
    let mut parameter_offset = layout.parameter_offset;
    let defaults_offset = layout.defaults_offset;

    for _ in 0..layout.parameter_count {
        let Some(id) = read_shpk_u32(bytes, parameter_offset, platform) else {
            return parameters;
        };
        let Some(byte_offset) = read_shpk_u16(bytes, parameter_offset + 4, platform) else {
            return parameters;
        };
        let Some(byte_size) = read_shpk_u16(bytes, parameter_offset + 6, platform) else {
            return parameters;
        };
        let byte_offset_usize = usize::from(byte_offset);
        let byte_size_usize = usize::from(byte_size);
        let default_values = (layout.has_defaults
            && byte_size_usize % 4 == 0
            && byte_offset_usize.saturating_add(byte_size_usize) <= layout.defaults_size)
            .then(|| {
                defaults_offset
                    .checked_add(byte_offset_usize)
                    .and_then(|value_start| {
                        read_shpk_f32_values(bytes, value_start, byte_size_usize / 4, platform)
                    })
            })
            .flatten();
        parameters.push(ShaderPackageMaterialParameter {
            id,
            byte_offset,
            byte_size,
            default_values,
        });
        let Some(next) = checked_advance(parameter_offset, 8, bytes.len()) else {
            return parameters;
        };
        parameter_offset = next;
    }

    parameters
}

#[derive(Clone, Copy, Debug)]
struct ShaderPackageMaterialDefaultsLayout {
    parameter_offset: usize,
    defaults_offset: usize,
    defaults_size: usize,
    parameter_count: usize,
    has_defaults: bool,
}

fn shader_package_material_defaults_layout(
    bytes: &[u8],
    platform: crate::assets::resource::Platform,
) -> Option<ShaderPackageMaterialDefaultsLayout> {
    if bytes.get(0..4)? != b"ShPk" {
        return None;
    }

    let version = read_shpk_u32(bytes, 4, platform)?;
    let vertex_shader_count = usize::try_from(read_shpk_u32(bytes, 24, platform)?).ok()?;
    let pixel_shader_count = usize::try_from(read_shpk_u32(bytes, 28, platform)?).ok()?;
    let defaults_size = usize::try_from(read_shpk_u32(bytes, 32, platform)?).ok()?;
    let parameter_count = usize::from(read_shpk_u16(bytes, 36, platform)?);
    let has_defaults = read_shpk_u16(bytes, 38, platform)? != 0;
    if parameter_count == 0 {
        return None;
    }

    let mut offset = 72_usize;
    if version >= 0x0D01 {
        offset = checked_advance(offset, 12, bytes.len())?;
    }
    if version >= 0x0E01 {
        offset = checked_advance(offset, 4, bytes.len())?;
    }

    for _ in 0..vertex_shader_count.saturating_add(pixel_shader_count) {
        offset = shader_package_skip_shader(bytes, offset, version, platform)?;
    }

    let parameter_offset = offset;
    let defaults_offset = checked_advance(
        parameter_offset,
        parameter_count.saturating_mul(8),
        bytes.len(),
    )?;
    let stored_defaults_size = if has_defaults { defaults_size } else { 0 };
    checked_advance(defaults_offset, stored_defaults_size, bytes.len())?;

    Some(ShaderPackageMaterialDefaultsLayout {
        parameter_offset,
        defaults_offset,
        defaults_size,
        parameter_count,
        has_defaults,
    })
}

fn shader_package_skip_shader(
    bytes: &[u8],
    offset: usize,
    version: u32,
    platform: crate::assets::resource::Platform,
) -> Option<usize> {
    let scalar_count = usize::from(read_shpk_u16(bytes, offset + 8, platform)?);
    let resource_count = usize::from(read_shpk_u16(bytes, offset + 10, platform)?);
    let uav_count = usize::from(read_shpk_u16(bytes, offset + 12, platform)?);
    let texture_count = usize::from(read_shpk_u16(bytes, offset + 14, platform)?);
    let header_size = if version >= 0x0D01 { 20 } else { 16 };
    let parameter_count = scalar_count
        .saturating_add(resource_count)
        .saturating_add(uav_count)
        .saturating_add(texture_count);
    let offset = checked_advance(offset, header_size, bytes.len())?;
    checked_advance(offset, parameter_count.saturating_mul(16), bytes.len())
}

fn read_shpk_u16(
    bytes: &[u8],
    offset: usize,
    platform: crate::assets::resource::Platform,
) -> Option<u16> {
    let raw = bytes.get(offset..offset + 2)?.try_into().ok()?;
    Some(match platform {
        crate::assets::resource::Platform::PS3 => u16::from_be_bytes(raw),
        _ => u16::from_le_bytes(raw),
    })
}

fn read_shpk_u32(
    bytes: &[u8],
    offset: usize,
    platform: crate::assets::resource::Platform,
) -> Option<u32> {
    let raw = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(match platform {
        crate::assets::resource::Platform::PS3 => u32::from_be_bytes(raw),
        _ => u32::from_le_bytes(raw),
    })
}

fn read_shpk_f32_values(
    bytes: &[u8],
    offset: usize,
    count: usize,
    platform: crate::assets::resource::Platform,
) -> Option<Vec<f32>> {
    (0..count)
        .map(|index| read_shpk_u32(bytes, offset + index * 4, platform).map(f32::from_bits))
        .collect()
}

#[derive(Clone, Copy, Debug)]
pub(super) struct MaterialShaderTableLayout {
    texture_count: usize,
    table_offset: usize,
    pub(super) constant_offset: usize,
    sampler_offset: usize,
    shader_values_offset: usize,
    shader_value_list_size: usize,
    constant_count: usize,
    sampler_count: usize,
}

pub(super) fn material_shader_table_layout(bytes: &[u8]) -> Option<MaterialShaderTableLayout> {
    let Some(texture_count) = bytes.get(12).copied().map(usize::from) else {
        return None;
    };
    let Some(uv_set_count) = bytes.get(13).copied().map(usize::from) else {
        return None;
    };
    let Some(color_set_count) = bytes.get(14).copied().map(usize::from) else {
        return None;
    };
    let Some(additional_data_size) = bytes.get(15).copied().map(usize::from) else {
        return None;
    };
    let Some(data_set_size) = read_u16_le(bytes, 6).map(usize::from) else {
        return None;
    };
    let Some(string_table_size) = read_u16_le(bytes, 8).map(usize::from) else {
        return None;
    };

    let mut offset = 16_usize;
    for byte_count in [
        texture_count.saturating_mul(4),
        uv_set_count.saturating_mul(4),
        color_set_count.saturating_mul(4),
        string_table_size,
    ] {
        let Some(next) = checked_advance(offset, byte_count, bytes.len()) else {
            return None;
        };
        offset = next;
    }

    let Some(next) = checked_advance(offset, additional_data_size, bytes.len()) else {
        return None;
    };
    offset = next;

    let Some(next) = checked_advance(offset, data_set_size, bytes.len()) else {
        return None;
    };
    offset = next;

    let shader_value_list_size = read_u16_le(bytes, offset).map(usize::from)?;
    let shader_key_count = read_u16_le(bytes, offset + 2).map(usize::from)?;
    let constant_count = read_u16_le(bytes, offset + 4).map(usize::from)?;
    let sampler_count = read_u16_le(bytes, offset + 6).map(usize::from)?;
    let constant_offset =
        checked_advance(offset, 12 + shader_key_count.saturating_mul(8), bytes.len())?;
    let sampler_offset = checked_advance(
        constant_offset,
        constant_count.saturating_mul(8),
        bytes.len(),
    )?;
    let shader_values_offset = checked_advance(
        sampler_offset,
        sampler_count.saturating_mul(12),
        bytes.len(),
    )?;
    checked_advance(shader_values_offset, shader_value_list_size, bytes.len())?;

    Some(MaterialShaderTableLayout {
        texture_count,
        table_offset: offset,
        constant_offset,
        sampler_offset,
        shader_values_offset,
        shader_value_list_size,
        constant_count,
        sampler_count,
    })
}

fn sampler_role_for_texture(
    sampler_roles: &[MaterialSamplerRole],
    texture_index: usize,
) -> Option<MaterialSamplerRole> {
    sampler_roles
        .iter()
        .find(|role| role.texture_index == texture_index)
        .copied()
}

#[cfg(test)]
pub(super) fn classify_sampler_usage(texture_usage: u32) -> Option<ModelTextureKind> {
    known_sampler_names()
        .iter()
        .find(|(name, _)| icexiv_data::shpk::name_id((name).as_bytes()) == texture_usage)
        .map(|(_, logical_role)| logical_role.texture_kind())
}

#[cfg(test)]
pub(super) fn classify_sampler_name(name: &str) -> Option<ModelTextureKind> {
    classify_sampler_logical_role_name(name).map(MaterialSamplerLogicalRole::texture_kind)
}

pub(super) fn classify_sampler_logical_role_name(name: &str) -> Option<MaterialSamplerLogicalRole> {
    known_sampler_names()
        .iter()
        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
        .map(|(_, logical_role)| *logical_role)
}

fn known_sampler_names() -> &'static [(&'static str, MaterialSamplerLogicalRole)] {
    use MaterialSamplerLogicalRole as Role;

    &[
        ("g_SamplerNormal", Role::Normal),
        ("g_NormalSampler", Role::Normal),
        ("g_SamplerNormalMap", Role::Normal),
        ("g_NormalMapSampler", Role::Normal),
        ("g_SamplerNormalMap0", Role::Normal),
        ("g_SamplerNormalMap1", Role::SecondaryNormal),
        ("g_SamplerNormal2", Role::SecondaryNormal),
        ("g_SamplerWrinklesMask", Role::WrinklesMask),
        ("g_SamplerSkinNormal", Role::SkinNormal),
        ("g_SamplerEmissive", Role::Emissive),
        ("g_EmissiveSampler", Role::Emissive),
        ("g_SamplerEmission", Role::Emissive),
        ("g_EmissionSampler", Role::Emissive),
        ("g_SamplerLight", Role::Emissive),
        ("g_LightSampler", Role::Emissive),
        ("g_SamplerIndex", Role::Index),
        ("g_IndexSampler", Role::Index),
        ("g_SamplerMask", Role::Mask),
        ("g_MaskSampler", Role::Mask),
        ("g_SamplerSkinMask", Role::SkinMask),
        ("g_SamplerMaterial", Role::MaterialMap),
        ("g_MaterialSampler", Role::MaterialMap),
        ("g_SamplerMulti", Role::MultiMap),
        ("g_MultiSampler", Role::MultiMap),
        ("g_SamplerSpecular", Role::Specular),
        ("g_SpecularSampler", Role::Specular),
        ("g_SamplerSpecularMap", Role::Specular),
        ("g_SpecularMapSampler", Role::Specular),
        ("g_SamplerSpecularMap0", Role::Specular),
        ("g_SamplerSpecularMap1", Role::SecondarySpecular),
        ("g_SamplerReflect", Role::Specular),
        ("g_ReflectSampler", Role::Specular),
        ("g_SamplerDiffuse", Role::BaseColor),
        ("g_DiffuseSampler", Role::BaseColor),
        ("g_SamplerColor", Role::BaseColor),
        ("g_ColorSampler", Role::BaseColor),
        ("g_SamplerColorMap", Role::BaseColor),
        ("g_ColorMapSampler", Role::BaseColor),
        ("g_SamplerColorMap0", Role::BaseColor),
        ("g_SamplerColorMap1", Role::SecondaryBaseColor),
        ("g_SamplerSkinDiffuse", Role::SkinDiffuse),
        ("g_SamplerAlbedo", Role::BaseColor),
        ("g_AlbedoSampler", Role::BaseColor),
        ("g_SamplerBaseColor", Role::BaseColor),
        ("g_BaseColorSampler", Role::BaseColor),
        ("g_Sampler0", Role::BaseColor),
        ("g_Sampler1", Role::SecondaryBaseColor),
        ("g_SamplerEnvMap", Role::Environment),
        ("g_SamplerCatchlight", Role::Catchlight),
        ("g_SamplerWaveMap", Role::WaterWave),
        ("g_SamplerWaveMap1", Role::WaterWaveSecondary),
        ("g_SamplerWhitecapMap", Role::WaterWhitecap),
    ]
}

pub(super) fn classify_weapon_texture(
    path: &str,
    sampler_kind: Option<ModelTextureKind>,
) -> ModelTextureKind {
    if let Some(kind) = sampler_kind {
        return kind;
    }

    let path = path.to_ascii_lowercase();
    let stem = path
        .rsplit('/')
        .next()
        .unwrap_or(path.as_str())
        .trim_end_matches(".tex");

    if stem.ends_with("_id") || stem.contains("_id_") || stem.contains("index") {
        return ModelTextureKind::Index;
    }

    if stem.ends_with("_n") || stem.contains("_n_") || stem.contains("normal") {
        ModelTextureKind::Normal
    } else if stem.ends_with("_s") || stem.contains("_s_") || stem.contains("spec") {
        ModelTextureKind::Specular
    } else if stem.ends_with("_m") || stem.contains("_m_") || stem.contains("mask") {
        ModelTextureKind::Mask
    } else if stem.ends_with("_e") || stem.contains("_e_") || stem.contains("emit") {
        ModelTextureKind::Emissive
    } else if stem.ends_with("_a")
        || stem.contains("_a_")
        || stem.ends_with("_d")
        || stem.contains("_d_")
        || stem.contains("albedo")
        || stem.contains("diff")
        || stem.contains("base")
    {
        ModelTextureKind::BaseColor
    } else {
        ModelTextureKind::Other
    }
}

pub(super) fn merge_texture_kind(
    existing: ModelTextureKind,
    incoming: ModelTextureKind,
    incoming_from_sampler: bool,
) -> ModelTextureKind {
    if incoming_from_sampler {
        return incoming;
    }

    match (existing, incoming) {
        (ModelTextureKind::Other, kind) => kind,
        (kind, ModelTextureKind::Other) => kind,
        (ModelTextureKind::Mask, ModelTextureKind::Index) => ModelTextureKind::Index,
        (ModelTextureKind::Index, ModelTextureKind::Mask) => ModelTextureKind::Index,
        (kind, _) => kind,
    }
}

pub(super) fn checked_advance(offset: usize, byte_count: usize, len: usize) -> Option<usize> {
    let next = offset.checked_add(byte_count)?;
    (next <= len).then_some(next)
}

pub(super) fn read_u16_le(bytes: &[u8], offset: usize) -> Option<u16> {
    let bytes = bytes.get(offset..offset + 2)?;
    Some(u16::from_le_bytes(bytes.try_into().ok()?))
}

pub(super) fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let bytes = bytes.get(offset..offset + 4)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

pub(super) fn read_bytes(bytes: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    bytes.get(offset..offset.checked_add(len)?)
}

pub(super) fn read_string_at(bytes: &[u8], offset: usize) -> Option<String> {
    let bytes = bytes.get(offset..)?;
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    std::str::from_utf8(&bytes[..end])
        .ok()
        .map(ToString::to_string)
}

fn read_f32_le(bytes: &[u8], offset: usize) -> Option<f32> {
    let bytes = bytes.get(offset..offset + 4)?;
    Some(f32::from_le_bytes(bytes.try_into().ok()?))
}

fn read_f32_values(bytes: &[u8], offset: usize, count: usize) -> Option<Vec<f32>> {
    let byte_count = count.checked_mul(4)?;
    checked_advance(offset, byte_count, bytes.len())?;
    let mut values = Vec::with_capacity(count);
    for index in 0..count {
        values.push(read_f32_le(bytes, offset + index * 4)?);
    }
    Some(values)
}

fn weapon_texture_candidate_paths(material_path: &str, texture_path: &str) -> Vec<String> {
    let mut candidates = Vec::new();
    let texture_path = normalize_game_resource_path(texture_path);
    if texture_path.is_empty() {
        return candidates;
    }

    if texture_path.starts_with("chara/")
        || texture_path.starts_with("bgcommon/")
        || texture_path.starts_with("bg/")
        || texture_path.starts_with("ui/")
        || texture_path.starts_with("common/")
    {
        push_unique_path(&mut candidates, texture_path);
        return candidates;
    }

    let material_path = normalize_game_resource_path(material_path);
    let texture_file = texture_path
        .rsplit('/')
        .next()
        .unwrap_or(texture_path.as_str());
    if let Some((object_root, material_tail)) = material_path.split_once("/material/") {
        let texture_root = format!("{object_root}/texture");
        if let Some((version, _)) = material_tail.split_once('/') {
            if version.starts_with('v') {
                push_unique_path(
                    &mut candidates,
                    format!("{texture_root}/{version}/{texture_file}"),
                );
            }
        }
        push_unique_path(&mut candidates, format!("{texture_root}/{texture_file}"));
    }

    if let Some((material_dir, _)) = material_path.rsplit_once('/') {
        push_unique_path(&mut candidates, format!("{material_dir}/{texture_file}"));
    }

    candidates
}

pub(super) fn normalize_game_resource_path(path: &str) -> String {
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

pub(super) fn push_loaded_path(paths: &mut Vec<String>, path: String) {
    if !paths.iter().any(|existing| existing == &path) {
        paths.push(path);
    }
}

pub(super) fn push_unique_path(paths: &mut Vec<String>, path: String) {
    if !path.is_empty() && !paths.iter().any(|existing| existing == &path) {
        paths.push(path);
    }
}

#[cfg(test)]
mod specular_and_emissive_tests {
    use super::*;

    #[test]
    fn character_vertex_mode_follows_the_composed_key() {
        let mut semantics = ComposedMaterialSemantics::default();
        let character = MaterialShaderFamily::Character;
        assert!(!composed_vertex_color_emissive(&semantics, character));
        semantics.apply_shader_package_key_default(CATEGORY_VERTEX_COLOR_MODE, 0xDFE7_4BAC);
        assert!(!composed_vertex_color_emissive(&semantics, character));
        semantics.apply_material_key(CATEGORY_VERTEX_COLOR_MODE, VERTEX_COLOR_EMISSIVE);
        assert!(composed_vertex_color_emissive(&semantics, character));
        assert!(!composed_vertex_color_emissive(
            &semantics,
            MaterialShaderFamily::Bg
        ));
    }

    #[test]
    fn bg_specular_and_glare_use_identity_defaults_and_keep_hdr_overrides() {
        let mut semantics = ComposedMaterialSemantics::default();
        let default = composed_bg_surface(&semantics);
        assert_eq!(default.specular, [1.; 3]);
        assert_eq!(default.multi_specular, [1.; 3]);
        assert_eq!(default.emissive_glare_power, 1.);
        for (id, value) in [
            (G_SPECULAR_COLOR, vec![1.76, 2.83, 4.]),
            (G_MULTI_SPECULAR_COLOR, vec![0.25, f32::NAN, 0.5]),
            (G_EMISSIVE_GLARE_POWER, vec![0.1]),
        ] {
            semantics.material_constants.insert(
                id,
                ResolvedMaterialValue {
                    value,
                    source: "material",
                },
            );
        }
        let bg = composed_bg_surface(&semantics);
        assert_eq!(bg.specular, [1.76, 2.83, 4.]);
        assert_eq!(bg.multi_specular, [0.25, 1., 0.5]);
        assert_eq!(bg.emissive_glare_power, 0.1);
    }
}

#[cfg(test)]
mod skin_water_tests {
    use super::*;
    use crate::assets::model::WaterColorMode;

    #[test]
    fn missing_or_unknown_optical_inputs_use_package_defaults() {
        let mut semantics = ComposedMaterialSemantics::default();
        for (package, rate) in [("river.shpk", 50.), ("water.shpk", 100.)] {
            let p = water_optics(package, &semantics).unwrap();
            assert_eq!(
                (p.color_mode, p.depth_rate),
                (WaterColorMode::Distance, rate)
            );
            assert_eq!(p.reflection_power, 0.25);
        }
        semantics.apply_material_key(0xf8ef_655e, 1);
        assert_eq!(
            water_optics("water.shpk", &semantics).unwrap().color_mode,
            WaterColorMode::Distance
        );
        assert!(water_optics("skin.shpk", &semantics).is_none());
        assert_eq!(lip_roughness_scale(&semantics), 0.7);
    }

    #[test]
    #[ignore = "requires installed Win32 SqPack"]
    fn retail_skin_and_water_optical_parameters() -> anyhow::Result<()> {
        use crate::assets::{Resource, SqPackResource};
        let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
        let mut read = |package: &str, path: &str| -> anyhow::Result<ComposedMaterialSemantics> {
            let shader_path = format!("shader/sm5/shpk/{package}");
            let shpk = Resource::read(&mut game, &shader_path)?;
            let bytes = Resource::read(&mut game, path)?;
            let material = ParsedMaterial::parse(&bytes)?;
            assert_eq!(material.shader_package_name, package);
            Ok(compose_material_semantics(
                &shader_path,
                Some(&shpk),
                &material,
                &bytes,
                &mut Vec::new(),
            ))
        };
        let shore = read("water.shpk", "bg/ex1/01_roc_r2/dun/r2d3/material/r2d3_u0_wat01a.mtrl")?;
        let foam = water_optics("water.shpk", &shore).unwrap().shore_foam.unwrap();
        assert_eq!((foam.scale, foam.speed, foam.depth_rate, foam.distortion), (0.05, 100., 0.1, [0.1; 2]));
        let skin = read(
            "skin.shpk",
            "chara/human/c0101/obj/face/f0001/material/mt_c0101f0001_fac_a.mtrl",
        )?;
        assert_eq!(
            skin.material_constants[&0x3632_401a].source,
            "materialOverride"
        );
        assert_eq!(lip_roughness_scale(&skin), 0.7);
        for (package, path, mode, depth, reflection, time) in [
            (
                "water.shpk",
                "bg/ex1/01_roc_r2/dun/r2d2/material/r2d2_a0_wat01a.mtrl",
                WaterColorMode::Depth,
                1. / 6.,
                0.125,
                0.02,
            ),
            (
                "river.shpk",
                "bg/ex1/03_abr_a2/fld/a2f2/material/a2f2_w1_wate1a.mtrl",
                WaterColorMode::WaterDepth,
                0.002,
                0.25,
                0.066,
            ),
            (
                "river.shpk",
                "bgcommon/hou/outdoor/general/0289/material/gar_b0_m0289_0d.mtrl",
                WaterColorMode::Distance,
                0.03125,
                0.125,
                0.033,
            ),
        ] {
            let semantics = read(package, path)?;
            let p = water_optics(package, &semantics).unwrap();
            assert_eq!(
                (
                    p.color_mode,
                    p.depth_rate,
                    p.reflection_power,
                    p.wave_time[0]
                ),
                (mode, depth, reflection, time)
            );
        }
        Ok(())
    }
}
