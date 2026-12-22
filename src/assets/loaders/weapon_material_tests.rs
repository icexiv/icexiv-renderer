use super::equipment::EquipmentModelLoadRequest;
use super::material::{
    APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_OFF, APPLY_ALPHA_TEST_ON, CATEGORY_FLOW_MAP_TYPE,
    CATEGORY_SPECULAR_TYPE, CHARACTER_SCROLL_VARIANT, CHARACTER_SCROLL_VARIANT_9A8A46F5,
    CHARACTER_SCROLL_VARIANT_69EB4AE0, CHARACTER_SCROLL_VARIANT_D21B9BED,
    ComposedMaterialSemantics, DRAW_DEPTH_MODE, DRAW_DEPTH_MODE_DITHER, ENABLE_LIGHTING,
    ENABLE_LIGHTING_OFF, ENABLE_LIGHTING_ON, FLOW_MAP_FLOW, FLOW_MAP_STANDARD, G_ALPHA_APERTURE,
    G_ALPHA_OFFSET, G_ALPHA_THRESHOLD, G_AMBIENT_OCCLUSION_MASK, G_CHARACTER_SCROLL_SCALE_U0,
    G_CHARACTER_SCROLL_SCALE_U1, G_CHARACTER_SCROLL_SCALE_V0, G_CHARACTER_SCROLL_SCALE_V1,
    G_CHARACTER_SCROLL_SPEED_U0, G_CHARACTER_SCROLL_SPEED_U1, G_CHARACTER_SCROLL_SPEED_V0,
    G_CHARACTER_SCROLL_SPEED_V1, G_DETAIL_COLOR, G_DETAIL_COLOR_UV_SCALE, G_DETAIL_ID,
    G_DETAIL_NORMAL_SCALE, G_DETAIL_NORMAL_UV_SCALE, G_DIFFUSE_COLOR, G_EMISSIVE_COLOR,
    G_GLASS_IOR, G_GLASS_THICKNESS_MAX, G_IRIS_RING_EMISSIVE_INTENSITY, G_IRIS_RING_OVERRIDE_COLOR,
    G_IRIS_RING_UV_RADIUS, G_LIGHTSHAFT_ANGLE_CLIP, G_LIGHTSHAFT_COLOR, G_LIGHTSHAFT_NEAR_CLIP,
    G_LIGHTSHAFT_RAY, G_LIGHTSHAFT_TEX_ANIM, G_LIGHTSHAFT_TEX_U, G_LIGHTSHAFT_TEX_V,
    G_MULTI_DETAIL_COLOR, G_MULTI_DETAIL_ID, G_MULTI_DETAIL_NORMAL_SCALE, G_MULTI_DIFFUSE_COLOR,
    G_MULTI_EMISSIVE_COLOR, G_MULTI_NORMAL_SCALE, G_NORMAL_SCALE, G_OUTLINE_COLOR, G_OUTLINE_WIDTH,
    G_SHADOW_ALPHA_THRESHOLD, G_SHADOW_POS_OFFSET, G_SHEEN_APERTURE, G_SHEEN_RATE,
    G_SHEEN_TINT_RATE, G_SPECULAR_COLOR_MASK, G_SPHERE_MAP_INDEX, G_SSAO_MASK, G_TEXTURE_MIP_BIAS,
    G_TILE_ALPHA, G_TILE_INDEX, G_TILE_MIP_BIAS_OFFSET, G_TILE_SCALE, G_TOON_INDEX,
    G_TOON_LIGHT_SCALE, G_TOON_LIGHT_SPEC_APERTURE, G_TOON_REFLECTION_SCALE, G_TOON_SPEC_INDEX,
    G_TRANSPARENCY, G_UV_SCROLL_TIME, G_VERTEX_ALPHA_TO_ONE, G_VERTEX_MOVEMENT_MAX_LENGTH,
    G_VERTEX_MOVEMENT_SCALE, G_WATER_DEEP_COLOR, G_WATER_REFRACTION_COLOR, G_WATER_WHITECAP_COLOR,
    GET_ALPHA_MULTI_VALUES, GET_ALPHA_MULTI_VALUES2, GET_ALPHA_MULTI_VALUES3, GET_DECAL_COLOR,
    GET_DECAL_COLOR_ALPHA, GET_DECAL_COLOR_OFF, GET_DECAL_COLOR_RGBA, GET_MATERIAL_VALUE,
    GET_MATERIAL_VALUE_BODY, GET_MATERIAL_VALUE_BODY_JJM, GET_MATERIAL_VALUE_FACE,
    GET_MATERIAL_VALUE_FACE_EMISSIVE, GET_SUB_COLOR, GET_SUB_COLOR_FACE, GET_SUB_COLOR_HAIR,
    GET_VALUES, GET_VALUES_COMPATIBILITY, GET_VALUES_MULTI, GET_VALUES_MULTI_MATERIAL,
    GET_VALUES_SINGLE, GET_VALUES_TEXTURE_TYPE, GET_VALUES_TEXTURE_TYPE_COMPATIBILITY,
    LIGHTSHAFT_TYPE, LIGHTSHAFT_TYPE_0, LIGHTSHAFT_TYPE_1, ResolvedMaterialValue,
    SPECULAR_TYPE_DEFAULT, SPECULAR_TYPE_MASK, classify_sampler_logical_role_name,
    classify_sampler_name, classify_sampler_usage, classify_model_texture,
    composed_material_alpha_aperture, composed_material_alpha_offset,
    composed_material_alpha_threshold, composed_material_ambient_occlusion_mask,
    composed_material_character_scroll_slot0, composed_material_character_scroll_slot1,
    composed_material_character_scroll_variant, composed_material_decal_color_mode,
    composed_material_detail_color, composed_material_detail_color_uv_scale,
    composed_material_detail_id, composed_material_detail_normal_scale,
    composed_material_detail_normal_uv_scale, composed_material_draw_depth_mode,
    composed_material_flow_mode, composed_material_glass_ior,
    composed_material_glass_thickness_max, composed_material_iris_ring_color,
    composed_material_iris_ring_emissive_intensity, composed_material_iris_ring_uv_fade_width,
    composed_material_iris_ring_uv_radius, composed_material_lighting_mode,
    composed_material_lightshaft_angle_clip, composed_material_lightshaft_color,
    composed_material_lightshaft_near_clip, composed_material_lightshaft_ray,
    composed_material_lightshaft_tex_anim, composed_material_lightshaft_tex_u,
    composed_material_lightshaft_tex_v, composed_material_lightshaft_type,
    composed_material_multi_detail_color, composed_material_multi_detail_id,
    composed_material_multi_detail_normal_scale, composed_material_multi_normal_scale,
    composed_material_normal_scale, composed_material_outline_color,
    composed_material_outline_width, composed_material_shader_diffuse_color,
    composed_material_shader_emissive_color, composed_material_shader_multi_diffuse_color,
    composed_material_shader_multi_emissive_color, composed_material_shadow_alpha_threshold,
    composed_material_shadow_pos_offset, composed_material_sheen_aperture,
    composed_material_sheen_rate, composed_material_sheen_tint_rate,
    composed_material_skin_value_mode, composed_material_specular_color_mask,
    composed_material_specular_type, composed_material_sphere_map_index,
    composed_material_ssao_mask, composed_material_sub_color_mode,
    composed_material_texture_mip_bias, composed_material_tile_alpha, composed_material_tile_index,
    composed_material_tile_mip_bias_offset, composed_material_tile_scale,
    composed_material_toon_index, composed_material_toon_light_scale,
    composed_material_toon_light_spec_aperture, composed_material_toon_reflection_scale,
    composed_material_toon_spec_index, composed_material_transparency,
    composed_material_uses_compatibility_values, composed_material_uv_scroll,
    composed_material_value_mode, composed_material_vertex_alpha_to_one,
    composed_material_vertex_movement_max_length, composed_material_vertex_movement_scale,
    composed_material_water_deep_color, composed_material_water_refraction_color,
    composed_material_water_whitecap_color, composed_material_white_eye_color,
    loaded_color_table_reference_index_texture, material_constant_debug, material_constants,
    material_shader_table_layout, merge_texture_kind, parse_material_sampler_records,
    parse_material_sampler_roles, resolve_loaded_color_table_reference,
    reuse_loaded_material_for_missing_reference, shader_package_material_defaults,
    shader_package_material_parameters_for_platform, model_material_alpha_mode,
    model_material_opacity,
};
use super::material_diagnostics::{
    MaterialSamplerDebug, MaterialSamplerLogicalRole, MaterialShaderKeyDebug,
    ShaderPackageKeyDefaultDebug, ShaderPackageMaterialConstantDebug, hex_u32,
    known_material_constant_name, known_shader_label, material_color_dye_table_debug,
    material_color_table_debug, material_low_level_debug, material_semantic_summary,
    material_texture_paths_from_offsets, model_color_dye_table,
    shader_package_semantic_debug_from_resource, shader_package_semantic_debug_from_shpk_bytes,
};
use super::mesh::{
    MeshIndexRange, load_exact_model_from_async_resource, meshes_from_mdl_bytes,
    normalize_submesh_index_ranges, remap_mesh_vertices, remap_mesh_vertices_with_shapes,
};
use super::mtrl_adapter::{
    DawntrailColorDyeTableData, DawntrailColorDyeTableRow, DawntrailColorTableData,
    DawntrailColorTableRow, LegacyColorDyeTableData, LegacyColorDyeTableRow, LegacyColorTableData,
    LegacyColorTableRow, ParsedColorDyeTable, ParsedColorTable, ParsedMaterial,
};
use super::staining::{
    StainingTemplates, apply_model_stains,
    load_staining_templates_from_resource,
};
use super::texture::load_shared_texture_array_from_resource;
use super::texture::{
    ColorTableDiffuseComposition, ModelTextureSet, apply_color_table_index_fallback,
    assign_model_texture_slot, choose_fallback_base_texture, color_table_diffuse_composition,
    dawntrail_tile_index, fallback_model_material, refresh_texture_set_alpha,
    texture_alpha_affects_material_transparency, model_color_table_rows,
};
use super::model_load::{ModelLoadRequest, ModelMeshLoadFailure, model_load_candidate};
use super::weapon::load_weapon_model_from_resource_request;
use super::{
    BG_DETAIL_DIFFUSE_ARRAY_PATH, BG_DETAIL_NORMAL_ARRAY_PATH, CHARACTER_TILE_NORMAL_ARRAY_PATH,
    CHARACTER_TILE_ORB_ARRAY_PATH,
};
use crate::assets::model::{
    ColorTableRowColors, LoadedModel, MaterialAlphaMode, MaterialCharacterScrollVariant,
    MaterialDecalColorMode, MaterialDrawDepthMode, MaterialFlowMode, MaterialLightShaftType,
    MaterialLightingMode, MaterialRenderMode, MaterialShaderFamily, MaterialSkinValueMode,
    MaterialSpecularType, MaterialSubColorMode, MaterialValueMode, ModelBounds, ModelColorDyeTable,
    ModelDawntrailColorDyeTableRow, ModelLegacyColorDyeTableRow, ModelLoadCandidateStatus,
    ModelLoadRole, ModelMaterialReferenceFallback, ModelMaterialReferenceFallbackKind,
    ModelMeshDrawRole, ModelSubmeshInfo, ModelTexture, ModelTextureKind, ModelTextureTexelLayout,
    ModelVertex, PackedModelId, ModelCatalogItem,
};
use crate::assets::resource::AsyncResource;
use crate::assets::staining::{DAWNTRAIL_STAINING_TEMPLATE_PATH, MAX_STAIN_ID};
use std::collections::HashMap;

#[test]
fn composed_iris_ring_constants_use_dxbc_defaults_and_overrides() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_white_eye_color(&semantics),
        [1.0, 1.0, 1.0, 0.0]
    );
    assert_eq!(
        composed_material_iris_ring_color(&semantics),
        [0.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(
        composed_material_iris_ring_emissive_intensity(&semantics),
        0.25
    );
    assert_eq!(
        composed_material_iris_ring_uv_radius(&semantics),
        [0.158, 0.174]
    );
    assert_eq!(
        composed_material_iris_ring_uv_fade_width(&semantics),
        [0.04, 0.02]
    );

    // 未被原包 PS1/PS3/PS6 读取的旧常量 0x50E36D56 不应触发材质覆写环色。
    semantics.material_constants.insert(
        0x50E3_6D56,
        ResolvedMaterialValue {
            value: vec![1.0, 1.0, 1.0],
            source: "test",
        },
    );
    assert_eq!(
        composed_material_iris_ring_color(&semantics),
        [0.0, 0.0, 0.0, 0.0]
    );

    // 原包材质覆写常量 0x58DE06E2（如夕雾金环 c1401f0201）。
    semantics.material_constants.insert(
        G_IRIS_RING_OVERRIDE_COLOR,
        ResolvedMaterialValue {
            value: vec![0.45, 0.3046, 0.18],
            source: "test",
        },
    );
    semantics.material_constants.insert(
        G_IRIS_RING_EMISSIVE_INTENSITY,
        ResolvedMaterialValue {
            value: vec![2.0],
            source: "test",
        },
    );
    semantics.material_constants.insert(
        G_IRIS_RING_UV_RADIUS,
        ResolvedMaterialValue {
            value: vec![0.2, 0.3],
            source: "test",
        },
    );
    assert_eq!(
        composed_material_iris_ring_color(&semantics),
        [0.45, 0.3046, 0.18, 0.0]
    );
    assert_eq!(
        composed_material_iris_ring_emissive_intensity(&semantics),
        2.0
    );
    assert_eq!(
        composed_material_iris_ring_uv_radius(&semantics),
        [0.2, 0.3]
    );
}


#[test]
fn weapon_model_load_request_normalizes_stain_ids() {
    let request = ModelLoadRequest {
        item_id: 1,
        item_name: "test".to_string(),
        model_main: 2,
        model_sub: 3,
        stain_ids: [MAX_STAIN_ID, u8::MAX],
    };

    assert_eq!(request.normalized_stain_ids(), [MAX_STAIN_ID, 0]);
    assert_eq!(request.clone().with_stain_ids([17, 93]).stain_ids, [17, 93]);
}

#[test]
fn equipment_model_load_request_decodes_and_builds() {
    let item = ModelCatalogItem {
        id: 7,
        name: "test gloves".to_string(),
        description: String::new(),
        icon: 0,
        item_ui_category: 0,
        item_search_category: 0,
        equip_slot_category: 5,
        price_mid: 0,
        price_low: 0,
        model_main: 0x0000_0000_0001_2276,
        model_sub: 0,
    };
    let request = EquipmentModelLoadRequest::from(&item)
        .with_race_id(401)
        .with_stain_ids([1, u8::MAX]);

    assert_eq!(request.equip_slot_category, 5);
    assert_eq!(request.race_id, 401);
    let model = request.primary_model();
    assert_eq!(model.set_id, 8_822);
    assert_eq!(model.variant_id, 1);
    assert!(request.secondary_model().is_none());
    assert_eq!(request.normalized_stain_ids(), [1, 0]);
}

#[test]
fn runtime_staining_reuses_base_rows_and_non_color_table_assets() {
    let base_row = ColorTableRowColors {
        diffuse: [0.1, 0.2, 0.3],
        specular: [0.2, 0.3, 0.4],
        ..ColorTableRowColors::default()
    };
    let dye_row = ModelLegacyColorDyeTableRow {
        template: 42,
        diffuse: true,
        specular: false,
        emissive: false,
        gloss: false,
        specular_strength: false,
    };
    let mut material = fallback_model_material(0, 0, "test.mtrl".to_string(), [0.5; 3]);
    material.path = Some("chara/weapon/test.mtrl".to_string());
    material.has_color_dye_table = true;
    material.color_dye_table = Some(ModelColorDyeTable::Legacy(vec![dye_row.clone(), dye_row]));
    material.color_table_rows = Some(vec![base_row, base_row]);
    material.index_texture = Some(0);
    material.texture_indices = vec![0];

    let base = LoadedModel {
        item_id: 1,
        item_name: "test".to_string(),
        model_main: PackedModelId::from_raw(1),
        model_sub: None,
        stain_ids: [0, 0],
        load_diagnostics: Vec::new(),
        loaded_paths: vec!["model.mdl".to_string(), "test.mtrl".to_string()],
        bounds: ModelBounds::default(),
        materials: vec![material],
        textures: vec![ModelTexture {
            path: "index.tex".to_string(),
            kind: ModelTextureKind::Index,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width: 1,
            height: 1,
            array_size: 1,
            array_layer_height: 1,
            rgba: vec![0, 0, 0, 255],
            rgba_f32: None,
            bc: None,
        }],
        meshes: Vec::new(),
    };
    let templates = StainingTemplates::from_load_results(
        Ok(legacy_staining_fixture(42, [0.8, 0.4, 0.2])),
        Err("not needed".to_string()),
    );

    let neutral = apply_model_stains(&base, [0, 0], &templates);
    let stained = apply_model_stains(&neutral, [1, 0], &templates);
    let reset = apply_model_stains(&stained, [0, 0], &templates);
    assert_ne!(
        neutral.materials[0].active_color_table(),
        stained.materials[0].active_color_table()
    );
    assert_eq!(
        neutral.materials[0].active_color_table(),
        reset.materials[0].active_color_table()
    );
    assert_eq!(neutral.textures, stained.textures);
    assert_eq!(neutral.textures, reset.textures);
    assert_eq!(stained.loaded_paths, base.loaded_paths);
    assert_eq!(stained.meshes, base.meshes);
    assert_eq!(stained.textures[0], base.textures[0]);
    assert_eq!(
        stained.materials[0].color_table_rows,
        Some(vec![base_row, base_row])
    );
    assert_eq!(
        stained.materials[0]
            .staining_application
            .as_ref()
            .map(|application| application.report.rows_changed),
        Some(2)
    );
}

fn legacy_staining_fixture(template: u32, diffuse: [f32; 3]) -> Vec<u8> {
    const STM_MAGIC: u16 = 0x534d;
    const STM_VERSION_LEGACY: u16 = 0x0101;
    let columns = vec![
        diffuse
            .into_iter()
            .flat_map(|value| half::f16::from_f32(value).to_bits().to_le_bytes())
            .collect::<Vec<_>>(),
        vec![0; 6],
        vec![0; 6],
        half::f16::from_f32(1.0).to_bits().to_le_bytes().to_vec(),
        half::f16::from_f32(1.0).to_bits().to_le_bytes().to_vec(),
    ];
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&STM_MAGIC.to_le_bytes());
    bytes.extend_from_slice(&STM_VERSION_LEGACY.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&template.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    let mut cumulative_bytes = 0_usize;
    for column in &columns {
        cumulative_bytes += column.len();
        bytes.extend_from_slice(
            &u16::try_from(cumulative_bytes / 2)
                .expect("fixture offset")
                .to_le_bytes(),
        );
    }
    for column in columns {
        bytes.extend_from_slice(&column);
    }
    bytes
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_shared_texture_arrays_decode_as_vertical_atlases() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let cases = [
        (
            CHARACTER_TILE_NORMAL_ARRAY_PATH,
            ModelTextureKind::TileNormalArray,
        ),
        (
            CHARACTER_TILE_ORB_ARRAY_PATH,
            ModelTextureKind::TileOrbArray,
        ),
        (
            BG_DETAIL_DIFFUSE_ARRAY_PATH,
            ModelTextureKind::DetailDiffuseArray,
        ),
        (
            BG_DETAIL_NORMAL_ARRAY_PATH,
            ModelTextureKind::DetailNormalArray,
        ),
    ];

    for (path, kind) in cases {
        let mut textures = Vec::new();
        let mut loaded_paths = Vec::new();
        let index = load_shared_texture_array_from_resource(
            &mut resource,
            path,
            kind,
            &mut textures,
            &mut loaded_paths,
        )
        .unwrap_or_else(|error| panic!("{path}: {error}"));
        let texture = &textures[index];

        eprintln!(
            "{path}: kind={:?}, {}x{}, layers={}, layer_height={}, rgba={}",
            texture.kind,
            texture.width,
            texture.height,
            texture.array_size,
            texture.array_layer_height,
            texture.rgba.len()
        );
        assert_eq!(texture.path, path);
        assert_eq!(texture.kind, kind);
        assert!(texture.array_size > 1);
        assert_eq!(
            u32::from(texture.height),
            u32::from(texture.array_layer_height) * u32::from(texture.array_size)
        );
        assert_eq!(
            texture.rgba.len(),
            usize::from(texture.width) * usize::from(texture.height) * 4
        );
        assert_eq!(loaded_paths, vec![path.to_string()]);
    }
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_character_weapon_attaches_tile_texture_arrays() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 45052,
        item_name: "奶油之幻梦".to_string(),
        model_main: 4_295_295_803,
        model_sub: 0,
        stain_ids: [0, 0],
    };
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");
    let material = model
        .materials
        .iter()
        .find(|material| material.texture_arrays.tile_normal.is_some())
        .expect("material using character tile arrays");
    let prepared =
        crate::assets::model::prepare_material_for_draw_role(Some(material), ModelMeshDrawRole::Normal);

    assert!(material.texture_arrays.tile_orb.is_some());
    assert!(material.texture_arrays.errors.is_empty());
    assert!(prepared.resource_availability.tile_array_complete);
    assert!(!prepared.unsupported_inputs.tile_array);
    let normal = material.texture_arrays.tile_normal.expect("tile normal index");
    let orb = material.texture_arrays.tile_orb.expect("tile orb index");
    assert_eq!(model.textures[normal].kind, ModelTextureKind::TileNormalArray);
    assert_eq!(model.textures[orb].kind, ModelTextureKind::TileOrbArray);
    assert!(
        model
            .loaded_paths
            .iter()
            .any(|path| path == CHARACTER_TILE_NORMAL_ARRAY_PATH)
    );
    assert!(
        model
            .loaded_paths
            .iter()
            .any(|path| path == CHARACTER_TILE_ORB_ARRAY_PATH)
    );
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_character_glass_uses_normal_blue_alpha_policy() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 45059,
        item_name: "冬雪之幻梦".to_string(),
        model_main: 4_295_034_963,
        model_sub: 773_094_181_015,
        stain_ids: [0, 0],
    };
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");
    let material = model
        .materials
        .iter()
        .find(|material| material.shader_package_name.as_deref() == Some("characterglass.shpk"))
        .expect("character glass material");
    let normal = &model.textures[material.normal_texture.expect("glass normal texture")];
    let (blue_min, blue_max) = normal
        .decoded_rgba()
        .chunks_exact(4)
        .fold((u8::MAX, u8::MIN), |(min, max), pixel| {
            (min.min(pixel[2]), max.max(pixel[2]))
        });
    let prepared =
        crate::assets::model::prepare_material_for_draw_role(Some(material), ModelMeshDrawRole::Normal);

    eprintln!(
        "glass normal blue range={blue_min}..{blue_max}, depth={:?}, lighting={:?}",
        material.draw_depth_mode, material.lighting_mode
    );
    assert_eq!(material.draw_depth_mode, MaterialDrawDepthMode::Dither);
    assert_eq!(material.lighting_mode, MaterialLightingMode::Default);
    assert_eq!(
        prepared.render_pass,
        crate::assets::model::PreparedRenderPass::Glass
    );
    assert_eq!(
        prepared.alpha_policy.source,
        crate::assets::model::PreparedAlphaSource::NormalBlue
    );
    assert!(blue_min < blue_max);
    assert!(blue_min < u8::MAX);
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_45068_compatibility_multiplies_colorset_diffuse() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 45068,
        item_name: "菜蔬之幻梦".to_string(),
        model_main: 4_295_032_946,
        model_sub: 0,
        stain_ids: [0, 0],
    };
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");
    let material = model.materials.first().expect("45068 material");
    let base = &model.textures[material.base_color_texture.expect("active base texture")];
    let prepared =
        crate::assets::model::prepare_material_for_draw_role(Some(material), ModelMeshDrawRole::Normal);

    assert_eq!(material.value_mode, MaterialValueMode::Compatibility);
    assert_eq!(material.vertex_movement_scale, 0.0);
    assert_eq!(material.vertex_movement_max_length, 0.0);
    assert!(!prepared.unsupported_inputs.vertex_movement_parameters);
    assert!(base.path.ends_with("v01_w0114b0001_base.tex"));
    assert_eq!(base.texel_layout, ModelTextureTexelLayout::Standard);
    assert_eq!(material.active_color_table().unwrap().len(), 32);
    assert!(
        model
            .textures
            .iter()
            .all(|t| !t.path.starts_with("baked://"))
    );
    assert!(material.texture_indices.iter().any(|index| {
        model.textures[*index]
            .path
            .ends_with("v01_w0114b0001_base.tex")
    }));
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_audited_tile_mip_bias_offsets_are_preserved() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    for (item_id, item_name, model_main, expected_bias, expected_scale) in [
        (47320, "改良型护锁刃魔导典", 4_295_034_596, 1.0, 1.010_056),
        (46462, "女王骑士之典", 8_590_591_710, -1.0, 1.0),
    ] {
        let request = ModelLoadRequest {
            item_id,
            item_name: item_name.to_string(),
            model_main,
            model_sub: 0,
            stain_ids: [0, 0],
        };
        let model = load_weapon_model_from_resource_request(&mut resource, &request)
            .unwrap_or_else(|error| panic!("{item_id}: {error:#}"));
        let material = model
            .materials
            .iter()
            .find(|material| material.tile_mip_bias_offset == expected_bias)
            .unwrap_or_else(|| panic!("{item_id}: audited tile bias material"));
        let prepared = crate::assets::model::prepare_material_for_draw_role(
            Some(material),
            ModelMeshDrawRole::Normal,
        );

        assert_eq!(material.tile_mip_bias_offset, expected_bias);
        assert!((material.vertex_movement_scale - expected_scale).abs() < 0.000_01);
        assert!(!prepared.unsupported_inputs.tile_mip_bias_offset);
    }
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_legacy_specular_mask_is_structured_and_supported() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 30520,
        item_name: "改良型伊修加德新型天星盘".to_string(),
        model_main: 8_593_934_389,
        model_sub: 0,
        stain_ids: [0, 0],
    };
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");
    let material = model
        .materials
        .iter()
        .find(|material| material.specular_type == MaterialSpecularType::Mask)
        .expect("legacy specular mask material");
    let prepared =
        crate::assets::model::prepare_material_for_draw_role(Some(material), ModelMeshDrawRole::Normal);

    assert_eq!(material.specular_type_raw, Some(SPECULAR_TYPE_MASK));
    assert!(!prepared.unsupported_inputs.legacy_specular_type);
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_weapon_stain_changes_color_table_rows() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 45052,
        item_name: "奶油之幻梦".to_string(),
        model_main: 4_295_295_803,
        model_sub: 0,
        stain_ids: [0, 0],
    };

    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let unstained =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("unstained");
    let mut template_paths = Vec::new();
    let templates = load_staining_templates_from_resource(
        &mut resource,
        [1, 0],
        &mut template_paths,
    );
    let stained = apply_model_stains(&unstained, [1, 0], &templates);

    assert_eq!(unstained.stain_ids, [0, 0]);
    assert_eq!(stained.stain_ids, [1, 0]);
    assert_eq!(stained.loaded_paths, unstained.loaded_paths);
    assert!(
        template_paths
            .iter()
            .any(|path| path == DAWNTRAIL_STAINING_TEMPLATE_PATH)
    );

    let stained_material = stained
        .materials
        .iter()
        .find(|material| {
            material
                .staining_application
                .as_ref()
                .is_some_and(|application| {
                    application.error.is_none() && application.report.rows_changed != 0
                })
        })
        .expect("stained material");
    let unstained_material = unstained
        .materials
        .iter()
        .find(|material| material.path == stained_material.path)
        .expect("matching unstained material");
    assert_ne!(
        stained_material.active_color_table(),
        unstained_material.active_color_table()
    );
    assert_eq!(stained.textures, unstained.textures);
    assert!(
        !crate::assets::model::prepare_material_for_draw_role(
            Some(stained_material),
            ModelMeshDrawRole::Normal
        )
        .unsupported_inputs
        .dye_application
    );
}

#[test]
fn sub_model_load_failure_diagnostic_preserves_candidate_errors() {
    let model = PackedModelId::from_raw(0x0001_0002_0064);
    let failure = ModelMeshLoadFailure::new(
        model,
        vec![
            model_load_candidate(
                "chara/weapon/w0064/obj/body/b0002/model/w0064b0002.mdl".to_string(),
                ModelLoadCandidateStatus::Missing,
                "resource read returned no bytes",
            ),
            model_load_candidate(
                "chara/weapon/w0064/obj/body/b0002/model/w0064b0002_damaged.mdl".to_string(),
                ModelLoadCandidateStatus::ParseError,
                "failed to load render meshes",
            ),
        ],
    );

    let diagnostic = failure.into_diagnostic(ModelLoadRole::Secondary);

    assert_eq!(diagnostic.role, ModelLoadRole::Secondary);
    assert_eq!(diagnostic.model, model);
    assert!(diagnostic.error.contains("unable to read model"));
    assert_eq!(diagnostic.candidates.len(), 2);
    assert_eq!(
        diagnostic.candidates[0].status,
        ModelLoadCandidateStatus::Missing
    );
    assert_eq!(
        diagnostic.candidates[1].status,
        ModelLoadCandidateStatus::ParseError
    );
    assert!(
        diagnostic.candidates[1]
            .error
            .contains("failed to load render meshes")
    );
}

#[test]
fn parse_material_sampler_roles_uses_sampler_texture_index() {
    let mut bytes = vec![0; 16];
    bytes[12] = 2;
    bytes.extend_from_slice(&[0; 8]);
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&icexiv_data::shpk::name_id(("g_SamplerNormal").as_bytes()).to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.push(1);
    bytes.extend_from_slice(&[0; 3]);

    let roles = parse_material_sampler_roles(&bytes, &ComposedMaterialSemantics::default());

    assert_eq!(roles.len(), 1);
    assert_eq!(roles[0].texture_index, 1);
    assert_eq!(roles[0].logical_role, MaterialSamplerLogicalRole::Normal);
    assert_eq!(roles[0].kind, ModelTextureKind::Normal);
}

#[test]
fn composed_material_semantics_material_key_overrides_shader_package_default() {
    let mut semantics = ComposedMaterialSemantics::default();

    semantics.apply_shader_package_key_default(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_OFF);
    assert!(!semantics.has_material_key(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_ON));

    semantics.apply_material_key(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_ON);
    assert!(semantics.has_material_key(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_ON));
}

#[test]
fn known_shader_labels_include_all_meddle_decal_color_values() {
    for (value, expected) in [
        (GET_DECAL_COLOR_OFF, "GetDecalColorOff"),
        (GET_DECAL_COLOR_ALPHA, "GetDecalColorAlpha"),
        (GET_DECAL_COLOR_RGBA, "GetDecalColorRGBA"),
    ] {
        assert_eq!(known_shader_label(value).as_deref(), Some(expected));
    }
    assert_eq!(known_shader_label(0xDEAD_BEEF), None);
}

#[test]
fn known_semantic_labels_cover_audited_material_inputs() {
    for (value, expected) in [
        (CATEGORY_SPECULAR_TYPE, "CategorySpecularType"),
        (SPECULAR_TYPE_DEFAULT, "Default"),
        (SPECULAR_TYPE_MASK, "Mask"),
        (GET_VALUES_MULTI_MATERIAL, "GetValuesMultiMaterial"),
        (DRAW_DEPTH_MODE, "DrawDepthMode"),
        (ENABLE_LIGHTING, "EnableLighting"),
        (0x87D8_F48A, "ApplyVertexMovement"),
        (0xF8CA_223F, "ApplyVertexMovementOff"),
        (0xA657_DE89, "ApplyVertexMovementOn"),
        (0xDCFC_844E, "ApplyAlphaClip"),
        (0x7D50_81DF, "ApplyAlphaClipOff"),
        (0x59C4_E6DB, "ApplyAlphaClipOn"),
    ] {
        assert_eq!(known_shader_label(value).as_deref(), Some(expected));
    }
    for (value, expected) in [
        (G_TILE_MIP_BIAS_OFFSET, "g_TileMipBiasOffset"),
        (G_VERTEX_MOVEMENT_SCALE, "g_VertexMovementScale"),
        (G_VERTEX_MOVEMENT_MAX_LENGTH, "g_VertexMovementMaxLength"),
        (G_AMBIENT_OCCLUSION_MASK, "g_AmbientOcclusionMask"),
        (G_VERTEX_ALPHA_TO_ONE, "VertexAlphaToOne"),
    ] {
        assert_eq!(
            known_material_constant_name(value).as_deref(),
            Some(expected)
        );
    }
}

#[test]
fn parse_material_sampler_roles_uses_composed_resource_names() {
    let sampler_name = "G_SAMPLERINDEX";
    let texture_usage = icexiv_data::shpk::name_id((sampler_name).as_bytes());
    assert_eq!(classify_sampler_usage(texture_usage), None);

    let mut semantics = ComposedMaterialSemantics::default();
    semantics.register_resource_name(sampler_name.to_string());

    let mut bytes = vec![0; 16];
    bytes[12] = 1;
    bytes.extend_from_slice(&[0; 4]);
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&texture_usage.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.push(0);
    bytes.extend_from_slice(&[0; 3]);

    let roles = parse_material_sampler_roles(&bytes, &semantics);

    assert_eq!(roles.len(), 1);
    assert_eq!(roles[0].texture_index, 0);
    assert_eq!(roles[0].logical_role, MaterialSamplerLogicalRole::Index);
    assert_eq!(roles[0].kind, ModelTextureKind::Index);

    let records = parse_material_sampler_records(&bytes, &semantics);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].texture_usage_name.as_deref(), Some(sampler_name));
    assert_eq!(
        records[0].logical_role,
        Some(MaterialSamplerLogicalRole::Index)
    );
    assert_eq!(records[0].kind, Some(ModelTextureKind::Index));
    assert_eq!(records[0].kind_source, Some("shpkResourceName"));
}

#[test]
fn parse_material_sampler_records_preserves_sampler_flags() {
    let texture_usage = icexiv_data::shpk::name_id(("g_SamplerNormal").as_bytes());
    let mut bytes = vec![0; 16];
    bytes[12] = 1;
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0x10_u32.to_le_bytes());
    bytes.extend_from_slice(&texture_usage.to_le_bytes());
    bytes.extend_from_slice(&0x1234_5678_u32.to_le_bytes());
    bytes.push(0);
    bytes.extend_from_slice(&[0; 3]);

    let records = parse_material_sampler_records(&bytes, &ComposedMaterialSemantics::default());

    assert_eq!(records.len(), 1);
    assert_eq!(records[0].texture_usage, texture_usage);
    assert_eq!(
        records[0].texture_usage_name.as_deref(),
        Some("g_SamplerNormal")
    );
    assert_eq!(records[0].flags, 0x1234_5678);
    assert_eq!(records[0].texture_index, 0);
    assert_eq!(
        records[0].logical_role,
        Some(MaterialSamplerLogicalRole::Normal)
    );
    assert_eq!(records[0].kind, Some(ModelTextureKind::Normal));
    assert_eq!(records[0].kind_source, Some("knownCrc"));
}

#[test]
fn parse_material_sampler_records_marks_unknown_sampler_source() {
    let texture_usage = 0x1234_5678_u32;
    let mut bytes = vec![0; 16];
    bytes[12] = 1;
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&texture_usage.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.push(0);
    bytes.extend_from_slice(&[0; 3]);

    let records = parse_material_sampler_records(&bytes, &ComposedMaterialSemantics::default());

    assert_eq!(records.len(), 1);
    assert_eq!(records[0].texture_usage, texture_usage);
    assert_eq!(records[0].texture_usage_name, None);
    assert_eq!(records[0].logical_role, None);
    assert_eq!(records[0].kind, None);
    assert_eq!(records[0].kind_source, None);
}

#[test]
fn material_low_level_debug_preserves_meddle_mtrl_fields() {
    let bytes = test_mtrl_with_low_level_fields();
    let debug = material_low_level_debug(&bytes, &[]).expect("debug info");

    assert_eq!(debug.file_header.version, 0x0103_0000);
    assert_eq!(debug.file_header.version_hex, "0x01030000");
    assert_eq!(debug.file_header.file_size, bytes.len() as u16);
    assert_eq!(debug.file_header.data_set_size, 3);
    assert_eq!(debug.file_header.texture_count, 1);
    assert_eq!(debug.file_header.uv_set_count, 1);
    assert_eq!(debug.file_header.color_set_count, 1);
    assert_eq!(debug.file_header.additional_data_size, 2);

    assert_eq!(debug.texture_offsets.len(), 1);
    assert_eq!(debug.texture_offsets[0].offset, 0);
    assert_eq!(debug.texture_offsets[0].flags, 0x00f0);
    assert_eq!(debug.texture_offsets[0].flags_hex, "0x00f0");
    assert_eq!(
        debug.texture_offsets[0].path.as_deref(),
        Some("texture/base.tex")
    );

    assert_eq!(debug.uv_color_sets.len(), 1);
    assert_eq!(debug.uv_color_sets[0].name.as_deref(), Some("uv0"));
    assert_eq!(debug.uv_color_sets[0].set_index, 2);
    assert_eq!(debug.uv_color_sets[0].unknown1, 3);

    assert_eq!(debug.color_sets.len(), 1);
    assert_eq!(debug.color_sets[0].name.as_deref(), Some("color0"));
    assert_eq!(debug.color_sets[0].set_index, 4);
    assert_eq!(debug.color_sets[0].unknown1, 5);

    assert_eq!(debug.additional_data, vec![0x30, 0x05]);
    assert_eq!(debug.data_set_size, 3);

    let shader_header = debug.shader_header.expect("shader header");
    assert_eq!(shader_header.shader_value_list_size, 8);
    assert_eq!(shader_header.shader_key_count, 1);
    assert_eq!(shader_header.constant_count, 1);
    assert_eq!(shader_header.sampler_count, 1);
    assert_eq!(shader_header.flags, 0x11);
    assert_eq!(shader_header.flags_hex, "0x00000011");
    assert_eq!(debug.shader_value_list_size, 8);
    assert_eq!(debug.shader_value_count, 2);
}

#[test]
fn material_texture_paths_follow_duplicate_texture_offsets() {
        let bytes = test_mtrl_with_duplicate_texture_offsets();
    let material = ParsedMaterial::parse(&bytes)
        .expect("material");

    assert_eq!(
        material_texture_paths_from_offsets(&bytes, &material.texture_paths),
        vec![
            "dummy.tex".to_string(),
            "dummy.tex".to_string(),
            "chara/weapon/w2651/obj/body/b0059/texture/v01_w2651b0059_id.tex".to_string(),
        ]
    );
}

#[test]
fn material_semantic_summary_compacts_keys_constants_and_flags() {
    let bytes = test_mtrl_with_low_level_fields();
    let low_level = material_low_level_debug(&bytes, &[]).expect("debug info");
    let mut semantics = ComposedMaterialSemantics::default();
    semantics.apply_shader_package_key_default(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_OFF);
    semantics.apply_material_key(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_ON);
    semantics.apply_material_constants(&bytes);
    let samplers = parse_material_sampler_records(&bytes, &semantics)
        .into_iter()
        .map(|record| MaterialSamplerDebug {
            texture_index: record.texture_index,
            texture_path: Some("texture/base.tex".to_string()),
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
    let material_shader_keys = vec![MaterialShaderKeyDebug {
        category: APPLY_ALPHA_TEST,
        category_hex: hex_u32(APPLY_ALPHA_TEST),
        value: APPLY_ALPHA_TEST_ON,
        value_hex: hex_u32(APPLY_ALPHA_TEST_ON),
    }];

    let summary = material_semantic_summary(
        0x11,
        &material_shader_keys,
        &semantics,
        &low_level.texture_offsets,
        &samplers,
    );

    assert_eq!(summary.shader_flags, 0x11);
    assert_eq!(summary.shader_flags_hex, "0x00000011");
    assert_eq!(summary.shader_key_count, 1);
    assert_eq!(summary.resolved_shader_key_count, 1);
    assert_eq!(
        summary.shader_keys[0].category_name.as_deref(),
        Some("ApplyAlphaTest")
    );
    assert_eq!(
        summary.shader_keys[0].value_name.as_deref(),
        Some("ApplyAlphaTestOn")
    );
    assert_eq!(summary.shader_keys[0].source, "materialOverride");
    assert_eq!(summary.resolved_constant_count, 1);
    assert_eq!(
        summary.constants[0].name.as_deref(),
        Some("g_AlphaThreshold")
    );
    assert_eq!(summary.constants[0].values, vec![0.25]);
    assert_eq!(summary.constants[0].source, "materialOverride");
    assert_eq!(summary.texture_flags[0].flags, 0x00f0);
    assert_eq!(summary.sampler_flags[0].flags, 0x1234_5678);
    assert_eq!(
        summary.sampler_flags[0].kind,
        Some(ModelTextureKind::Normal)
    );
    assert_eq!(
        summary.sampler_flags[0].kind_source.as_deref(),
        Some("knownCrc")
    );
}

#[test]
fn material_constants_read_shader_constant_values() {
    let bytes = test_mtrl_with_constant(G_ALPHA_THRESHOLD, &[0.42], 0);

    assert_eq!(
        material_constants(&bytes),
        vec![(G_ALPHA_THRESHOLD, vec![0.42])]
    );
}

#[test]
fn material_constant_debug_preserves_raw_constant_entries() {
    let bytes = test_mtrl_with_constant(G_ALPHA_THRESHOLD, &[0.42], 0);

    let constants = material_constant_debug(&bytes);

    assert_eq!(constants.len(), 1);
    assert_eq!(constants[0].id, G_ALPHA_THRESHOLD);
    assert_eq!(constants[0].id_hex, hex_u32(G_ALPHA_THRESHOLD));
    assert_eq!(constants[0].value_offset, 0);
    assert_eq!(constants[0].value_size, 4);
    assert_eq!(constants[0].value_count, 1);
    assert_eq!(constants[0].raw_values, vec![0.42_f32.to_bits()]);
    assert_eq!(
        constants[0].raw_values_hex,
        vec![hex_u32(0.42_f32.to_bits())]
    );
    assert_eq!(constants[0].values, vec![0.42]);
}

#[test]
fn material_shader_table_layout_uses_header_dataset_size() {
    let bytes = test_mtrl_with_constant(G_ALPHA_THRESHOLD, &[0.25], 8);

    assert_eq!(
        material_constants(&bytes),
        vec![(G_ALPHA_THRESHOLD, vec![0.25])]
    );
}

#[test]
fn material_constants_reject_values_outside_shader_value_list() {
    let mut bytes = test_mtrl_with_constant(G_ALPHA_THRESHOLD, &[], 0);
    let constant_offset = material_shader_table_layout(&bytes)
        .expect("layout")
        .constant_offset;
    bytes[constant_offset + 4..constant_offset + 6].copy_from_slice(&4_u16.to_le_bytes());
    bytes[constant_offset + 6..constant_offset + 8].copy_from_slice(&4_u16.to_le_bytes());
    bytes.extend_from_slice(&0.75_f32.to_le_bytes());

    assert_eq!(material_constants(&bytes), Vec::<(u32, Vec<f32>)>::new());
    let constants = material_constant_debug(&bytes);
    assert_eq!(constants.len(), 1);
    assert_eq!(constants[0].value_offset, 4);
    assert_eq!(constants[0].value_size, 4);
    assert!(constants[0].values.is_empty());
    assert!(constants[0].raw_values.is_empty());
}

#[test]
fn dawntrail_color_table_rows_use_meddle_strength_names() {
    let row = test_dawntrail_color_table_row();
    let color_table =
        ParsedColorTable::DawntrailColorTable(DawntrailColorTableData {
            rows: vec![row],
        });

    let rows = model_color_table_rows(&color_table).expect("dawntrail rows");

    assert_eq!(rows[0].gloss_strength, row.unknown1);
    assert_eq!(rows[0].specular_strength, row.unknown2);
    assert_eq!(rows[0].anisotropy, row.anisotropy);
    assert_eq!(rows[0].tile_alpha, row.tile_alpha);
    assert_eq!(rows[0].tile_index, dawntrail_tile_index(row.tile_set));
    assert_eq!(rows[0].sheen_rate, row.sheen_rate);
    assert_eq!(rows[0].sheen_tint, row.sheen_tint);
    assert_eq!(rows[0].sheen_aperture, row.sheen_aperture);
    assert_eq!(rows[0].sphere_index, 2.0);
    assert_eq!(rows[0].sphere_mask, row.sphere_mask);
    assert_eq!(
        rows[0].tile_matrix,
        [
            row.material_repeat[0],
            row.material_repeat[1],
            row.material_skew[0],
            row.material_skew[1],
        ]
    );

    assert_eq!(rows[0].sphere_index, 2.);
}

#[test]
fn dawntrail_color_table_debug_exposes_tile_properties() {
    let row = test_dawntrail_color_table_row();
    let color_table =
        ParsedColorTable::DawntrailColorTable(DawntrailColorTableData {
            rows: vec![row],
        });

    let debug = material_color_table_debug(Some(&color_table)).expect("debug");

    assert_eq!(debug.kind, "Dawntrail");
    assert_eq!(debug.rows[0].tile_alpha, Some(row.tile_alpha));
    assert_eq!(
        debug.rows[0].tile_index,
        Some(dawntrail_tile_index(row.tile_set))
    );
    assert_eq!(debug.rows[0].sheen_rate, Some(row.sheen_rate));
    assert_eq!(debug.rows[0].sheen_tint, Some(row.sheen_tint));
    assert_eq!(debug.rows[0].sheen_aperture, Some(row.sheen_aperture));
    assert_eq!(debug.rows[0].sphere_mask, Some(row.sphere_mask));
    assert_eq!(debug.rows[0].sphere_index, Some(0x4000));
    assert_eq!(
        debug.rows[0].tile_matrix,
        Some([
            row.material_repeat[0],
            row.material_repeat[1],
            row.material_skew[0],
            row.material_skew[1],
        ])
    );
}

#[test]
fn legacy_color_table_rows_use_meddle_strength_names() {
    let row = test_legacy_color_table_row();
    let color_table =
        ParsedColorTable::LegacyColorTable(LegacyColorTableData {
            rows: vec![row],
        });

    let rows = model_color_table_rows(&color_table).expect("legacy rows");

    assert_eq!(rows[0].diffuse, row.diffuse_color);
    assert_eq!(rows[0].specular, row.specular_color);
    assert_eq!(rows[0].emissive, row.emissive_color);
    assert_eq!(rows[0].gloss_strength, row.gloss_strength);
    assert_eq!(rows[0].specular_strength, row.specular_strength);
    assert_eq!(rows[0].roughness, 0.5);
    assert_eq!(rows[0].metalness, 0.0);
    assert_eq!(rows[0].anisotropy, 0.0);
    assert_eq!(rows[0].tile_alpha, 1.0);
    assert_eq!(rows[0].tile_index, 16.0);
    assert_eq!(rows[0].sheen_rate, 0.0);
    assert_eq!(rows[0].sheen_tint, 0.0);
    assert_eq!(rows[0].sheen_aperture, 0.0);
    assert_eq!(rows[0].sphere_index, 0.0);
    assert_eq!(rows[0].sphere_mask, 0.0);
    assert_eq!(
        rows[0].tile_matrix,
        [
            row.material_repeat_x,
            row.material_skew[0],
            row.material_skew[1],
            row.material_repeat_y,
        ]
    );
}

#[test]
fn legacy_color_table_debug_uses_meddle_tile_matrix_order() {
    let row = test_legacy_color_table_row();
    let color_table =
        ParsedColorTable::LegacyColorTable(LegacyColorTableData {
            rows: vec![row],
        });

    let debug = material_color_table_debug(Some(&color_table)).expect("debug");

    assert_eq!(debug.kind, "Legacy");
    assert_eq!(debug.rows[0].tile_index, Some(16.0));
    assert_eq!(
        debug.rows[0].tile_matrix,
        Some([
            row.material_repeat_x,
            row.material_skew[0],
            row.material_skew[1],
            row.material_repeat_y,
        ])
    );
    assert_eq!(
        debug.rows[0].material_repeat,
        Some([row.material_repeat_x, row.material_repeat_y])
    );
    assert_eq!(debug.rows[0].material_skew, Some(row.material_skew));
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_45059_preserves_hdr_sheen_ramp() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 45059,
        item_name: "冬雪之幻梦".to_string(),
        model_main: 4_295_034_963,
        model_sub: 773_094_181_015,
        stain_ids: [0, 0],
    };
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model = load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");
    assert!(
        model
            .materials
            .iter()
            .filter_map(|m| m.active_color_table())
            .flatten()
            .any(|row| row.sheen_aperture == 4.0)
    );
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_45063_reuses_primary_index_for_missing_duplicate_offset_texture() {
    const PRIMARY_INDEX_PATH: &str =
        "chara/weapon/w2601/obj/body/b0059/texture/v01_w2601b0059_id.tex";
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let request = ModelLoadRequest {
        item_id: 45_063,
        item_name: "夏火之幻梦".to_string(),
        model_main: 4_298_836_521,
        model_sub: 4_298_836_571,
        stain_ids: [0, 0],
    };
    let model =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");
    let primary = model
        .materials
        .iter()
        .find(|material| {
            material
                .path
                .as_deref()
                .is_some_and(|path| path.contains("/w2601/"))
        })
        .expect("45063 primary material");
    let secondary = model
        .materials
        .iter()
        .find(|material| {
            material
                .path
                .as_deref()
                .is_some_and(|path| path.contains("/w2651/"))
        })
        .expect("45063 secondary material");
    let index_texture = secondary.index_texture.expect("secondary index binding");

    assert_eq!(secondary.index_texture, primary.index_texture);
    assert_eq!(model.textures[index_texture].path, PRIMARY_INDEX_PATH);
    assert_eq!(
        model.textures[index_texture].kind,
        ModelTextureKind::Index
    );
    assert!(secondary.base_color_texture.is_none());
    assert_eq!(secondary.active_color_table().unwrap().len(), 32);
    assert!(
        model
            .loaded_paths
            .iter()
            .any(|path| path == PRIMARY_INDEX_PATH)
    );
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_equipment_style_fist_loads_default_human_glove() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 49_100,
        item_name: "幻境指虎·半影（复制品）".to_string(),
        model_main: 0x0000_0000_0001_2276,
        model_sub: 0,
        stain_ids: [0, 0],
    };
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");

    assert!(!model.meshes.is_empty());
    assert!(
        model
            .loaded_paths
            .iter()
            .any(|path| { path == "chara/equipment/e8822/model/c0101e8822_glv.mdl" })
    );
    assert!(model.loaded_paths.iter().any(|path| {
        path == "chara/human/c0101/obj/body/b0001/material/v0001/mt_c0101b0001_a.mtrl"
    }));
    assert!(
        model.materials.iter().any(|material| {
            material.shader_package_name.as_deref() == Some("character.shpk")
        })
    );
    let skin_material = model
        .materials
        .iter()
        .find(|material| material.shader_package_name.as_deref() == Some("skin.shpk"))
        .expect("skin material");
    let prepared = crate::assets::model::prepare_material_for_draw_role(
        Some(skin_material),
        ModelMeshDrawRole::Normal,
    );
    assert_eq!(skin_material.skin_value_mode, MaterialSkinValueMode::Body);
    assert_eq!(prepared.skin_value_mode, MaterialSkinValueMode::Body);
    assert_eq!(
        prepared.texture_sampling.base_color.address_mode,
        crate::assets::model::PreparedTextureAddressMode::Repeat
    );
    assert_eq!(
        prepared.shader_family,
        crate::assets::model::MaterialShaderFamily::Skin
    );
    assert!(prepared.unsupported_inputs.runtime_skin_color);
    assert!(model.bounds.radius.is_finite() && model.bounds.radius > 0.0);
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_equipment_fist_preserves_shape_vertex_targets() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 42_697,
        item_name: "新生王国指虎".to_string(),
        model_main: 74_357,
        model_sub: 0,
        stain_ids: [0, 0],
    };
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");
    let mesh = model
        .meshes
        .iter()
        .find(|mesh| !mesh.shape_targets.is_empty())
        .expect("mesh with shape targets");

    assert!(mesh.shape_targets.iter().any(|target| {
        target.shape.name.as_deref() == Some("shp_arm") && !target.vertex_deltas.is_empty()
    }));
    assert!(mesh.shape_targets.iter().all(|target| {
        target
            .vertex_deltas
            .iter()
            .all(|delta| delta.vertex_index < mesh.vertices.len() as u32)
    }));
    let shaped = crate::assets::model::model_mesh_vertices_with_shape_mask(mesh, Some(1));
    assert!(
        shaped
            .iter()
            .zip(&mesh.vertices)
            .any(|(shaped, base)| shaped.position != base.position
                || shaped.normal != base.normal)
    );
}

#[test]
fn missing_material_reference_reuses_loaded_same_index() {
    let mut source =
        fallback_model_material(0, 0, "/mt_w3004b0001_a.mtrl".to_string(), [0.1, 0.2, 0.3]);
    source.path = Some(
        "chara/weapon/w3004/obj/body/b0001/material/v0001/mt_w3004b0001_a.mtrl".to_string(),
    );
    source.shader_package_name = Some("character.shpk".to_string());
    let missing =
        fallback_model_material(1, 0, "/mt_w3103b0001_a.mtrl".to_string(), [0.4, 0.5, 0.6]);

    let reused = reuse_loaded_material_for_missing_reference(missing, &[source]);

    assert_eq!(reused.slot, 1);
    assert_eq!(reused.material_index, 0);
    assert_eq!(reused.name, "/mt_w3103b0001_a.mtrl");
    assert_eq!(
        reused.shader_package_name.as_deref(),
        Some("character.shpk")
    );
    assert_eq!(
        reused.path.as_deref(),
        Some("chara/weapon/w3004/obj/body/b0001/material/v0001/mt_w3004b0001_a.mtrl")
    );
    assert_eq!(
        reused.reference_fallback,
        Some(ModelMaterialReferenceFallback {
            kind: ModelMaterialReferenceFallbackKind::SameIndexLoadedMaterial,
            requested_name: "/mt_w3103b0001_a.mtrl".to_string(),
            source_slot: 0,
            source_material_index: 0,
            source_name: "/mt_w3004b0001_a.mtrl".to_string(),
            source_path:
                "chara/weapon/w3004/obj/body/b0001/material/v0001/mt_w3004b0001_a.mtrl"
                    .to_string(),
        })
    );
}

#[test]
fn neutral_secondary_color_table_inherits_loaded_same_index_rows() {
    let colorful_row = ColorTableRowColors {
        diffuse: [0.2, 0.4, 0.6],
        specular: [0.7, 0.8, 0.9],
        ..ColorTableRowColors::default()
    };
    let neutral_row = ColorTableRowColors {
        diffuse: [1.0; 3],
        specular: [1.0; 3],
        emissive: [0.0; 3],
        ..ColorTableRowColors::default()
    };
    let mut sources = HashMap::new();
    let mut primary_rows = Some(vec![colorful_row]);
    let mut primary_dye = None;
    assert_eq!(
        resolve_loaded_color_table_reference(
            0,
            0,
            "/mt_primary.mtrl",
            "primary.mtrl",
            &mut primary_rows,
            &mut primary_dye,
            &mut sources,
        ),
        None
    );

    let mut secondary_rows = Some(vec![neutral_row]);
    let mut secondary_dye = None;
    let fallback = resolve_loaded_color_table_reference(
        1,
        0,
        "/mt_secondary.mtrl",
        "secondary.mtrl",
        &mut secondary_rows,
        &mut secondary_dye,
        &mut sources,
    );

    assert_eq!(secondary_rows, Some(vec![colorful_row]));
    assert_eq!(
        fallback.map(|fallback| fallback.kind),
        Some(ModelMaterialReferenceFallbackKind::SameIndexLoadedColorTable)
    );
}

#[test]
fn inherited_color_table_fills_only_the_missing_index_texture() {
    let mut source = fallback_model_material(0, 0, "/mt_primary.mtrl".to_string(), [1.0; 3]);
    source.path = Some("primary.mtrl".to_string());
    source.normal_texture = Some(0);
    source.index_texture = Some(1);
    let reference = ModelMaterialReferenceFallback {
        kind: ModelMaterialReferenceFallbackKind::SameIndexLoadedColorTable,
        requested_name: "/mt_secondary.mtrl".to_string(),
        source_slot: 0,
        source_material_index: 0,
        source_name: source.name.clone(),
        source_path: source.path.clone().expect("source path"),
    };
    let textures = vec![
        ModelTexture {
            path: "normal.tex".to_string(),
            kind: ModelTextureKind::Normal,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width: 1,
            height: 1,
            array_size: 1,
            array_layer_height: 1,
            rgba: vec![128, 128, 255, 255],
            rgba_f32: None,
            bc: None,
        },
        ModelTexture {
            path: "index.tex".to_string(),
            kind: ModelTextureKind::Index,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width: 1,
            height: 1,
            array_size: 1,
            array_layer_height: 1,
            rgba: vec![0, 0, 0, 255],
            rgba_f32: None,
            bc: None,
        },
    ];
    let fallback_index = loaded_color_table_reference_index_texture(
        Some(&reference),
        std::slice::from_ref(&source),
    );
    let mut set = ModelTextureSet::default();

    apply_color_table_index_fallback(&mut set, fallback_index, &textures);

    assert_eq!(set.index, Some(1));
    assert_eq!(set.indices, vec![1]);
    assert_eq!(set.normal, None);
    assert_eq!(set.mask, None);
}

#[test]
fn missing_material_reference_does_not_chain_reused_materials() {
    let mut reused_source =
        fallback_model_material(1, 0, "/mt_reused.mtrl".to_string(), [0.1, 0.2, 0.3]);
    reused_source.path = Some("source.mtrl".to_string());
    reused_source.reference_fallback = Some(ModelMaterialReferenceFallback {
        kind: ModelMaterialReferenceFallbackKind::SameIndexLoadedMaterial,
        requested_name: "/mt_reused.mtrl".to_string(),
        source_slot: 0,
        source_material_index: 0,
        source_name: "/mt_source.mtrl".to_string(),
        source_path: "source.mtrl".to_string(),
    });
    let missing =
        fallback_model_material(2, 0, "/mt_missing.mtrl".to_string(), [0.4, 0.5, 0.6]);

    let unresolved = reuse_loaded_material_for_missing_reference(missing, &[reused_source]);

    assert_eq!(unresolved.path, None);
    assert_eq!(unresolved.reference_fallback, None);
}

#[test]
#[ignore = "requires an installed FFXIV game directory"]
fn installed_43624_reuses_primary_material_for_stale_secondary_reference() {
    let game_dir =
        std::env::var("XIV_GAME_DIR").unwrap_or_else(|_| r"E:\_ff14\game".to_string());
    let request = ModelLoadRequest {
        item_id: 43_624,
        item_name: "帝国魔导双牙".to_string(),
        model_main: 0x0000_0002_0001_0BBC,
        model_sub: 0x0000_0002_0001_0BEE,
        stain_ids: [0, 0],
    };
    let mut resource = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model =
        load_weapon_model_from_resource_request(&mut resource, &request).expect("weapon");
    let secondary = model
        .materials
        .iter()
        .find(|material| material.name == "/mt_w3103b0001_a.mtrl")
        .expect("secondary material");

    assert_eq!(
        secondary.shader_package_name.as_deref(),
        Some("character.shpk")
    );
    assert_eq!(
        secondary.path.as_deref(),
        Some("chara/weapon/w3004/obj/body/b0001/material/v0002/mt_w3004b0001_a.mtrl")
    );
    assert_eq!(
        secondary.reference_fallback,
        Some(ModelMaterialReferenceFallback {
            kind: ModelMaterialReferenceFallbackKind::SameIndexLoadedMaterial,
            requested_name: "/mt_w3103b0001_a.mtrl".to_string(),
            source_slot: 0,
            source_material_index: 0,
            source_name: "/mt_w3004b0001_a.mtrl".to_string(),
            source_path:
                "chara/weapon/w3004/obj/body/b0001/material/v0002/mt_w3004b0001_a.mtrl"
                    .to_string(),
        })
    );
    assert!(!secondary.texture_indices.is_empty());
}

#[test]
fn color_dye_table_debug_preserves_legacy_rows() {
    let color_dye_table = ParsedColorDyeTable::LegacyColorDyeTable(
        LegacyColorDyeTableData {
            rows: vec![LegacyColorDyeTableRow {
                template: 42,
                diffuse: true,
                specular: false,
                emissive: true,
                gloss: true,
                specular_strength: false,
            }],
        },
    );

    let debug = material_color_dye_table_debug(Some(&color_dye_table)).expect("debug");
    assert_eq!(
        model_color_dye_table(Some(&color_dye_table)),
        Some(ModelColorDyeTable::Legacy(vec![
            ModelLegacyColorDyeTableRow {
                template: 42,
                diffuse: true,
                specular: false,
                emissive: true,
                gloss: true,
                specular_strength: false,
            }
        ]))
    );

    assert_eq!(debug.kind, "Legacy");
    assert_eq!(debug.row_count, 1);
    assert_eq!(debug.rows[0].index, 0);
    assert_eq!(debug.rows[0].template, 42);
    assert_eq!(debug.rows[0].channel, None);
    assert!(debug.rows[0].diffuse);
    assert!(!debug.rows[0].specular);
    assert!(debug.rows[0].emissive);
    assert_eq!(debug.rows[0].gloss, Some(true));
    assert_eq!(debug.rows[0].specular_strength, Some(false));
    assert_eq!(debug.rows[0].metalness, None);
    assert_eq!(debug.rows[0].sphere_map_mask, None);
}

#[test]
fn color_dye_table_debug_preserves_dawntrail_rows() {
    let color_dye_table = ParsedColorDyeTable::DawntrailColorDyeTable(
        DawntrailColorDyeTableData {
            rows: vec![DawntrailColorDyeTableRow {
                template: 77,
                channel: 2,
                diffuse: true,
                specular: true,
                emissive: false,
                scalar3: true,
                metalness: false,
                roughness: true,
                sheen_rate: true,
                sheen_tint_rate: false,
                sheen_aperture: true,
                anisotropy: false,
                sphere_map_index: true,
                sphere_map_mask: true,
            }],
        },
    );

    let debug = material_color_dye_table_debug(Some(&color_dye_table)).expect("debug");
    assert_eq!(
        model_color_dye_table(Some(&color_dye_table)),
        Some(ModelColorDyeTable::Dawntrail(vec![
            ModelDawntrailColorDyeTableRow {
                template: 77,
                channel: 2,
                diffuse: true,
                specular: true,
                emissive: false,
                scalar3: true,
                metalness: false,
                roughness: true,
                sheen_rate: true,
                sheen_tint_rate: false,
                sheen_aperture: true,
                anisotropy: false,
                sphere_map_index: true,
                sphere_map_mask: true,
            }
        ]))
    );

    assert_eq!(debug.kind, "Dawntrail");
    assert_eq!(debug.row_count, 1);
    assert_eq!(debug.rows[0].index, 0);
    assert_eq!(debug.rows[0].template, 77);
    assert_eq!(debug.rows[0].channel, Some(2));
    assert!(debug.rows[0].diffuse);
    assert!(debug.rows[0].specular);
    assert!(!debug.rows[0].emissive);
    assert_eq!(debug.rows[0].gloss, None);
    assert_eq!(debug.rows[0].specular_strength, None);
    assert_eq!(debug.rows[0].scalar3, Some(true));
    assert_eq!(debug.rows[0].metalness, Some(false));
    assert_eq!(debug.rows[0].roughness, Some(true));
    assert_eq!(debug.rows[0].sheen_rate, Some(true));
    assert_eq!(debug.rows[0].sheen_tint_rate, Some(false));
    assert_eq!(debug.rows[0].sheen_aperture, Some(true));
    assert_eq!(debug.rows[0].anisotropy, Some(false));
    assert_eq!(debug.rows[0].sphere_map_index, Some(true));
    assert_eq!(debug.rows[0].sphere_map_mask, Some(true));
}

#[test]
fn shader_package_material_defaults_read_default_constants() {
    let bytes = test_shpk_with_material_defaults(&[(G_ALPHA_THRESHOLD, &[0.35])]);

    assert_eq!(
        shader_package_material_defaults(&bytes),
        vec![(G_ALPHA_THRESHOLD, vec![0.35])]
    );
}

#[test]
fn shader_package_semantic_debug_preserves_zero_width_material_parameters() {
    let bytes = test_shpk_with_material_defaults(&[
        (G_ALPHA_THRESHOLD, &[0.35]),
        (G_AMBIENT_OCCLUSION_MASK, &[]),
    ]);

    let debug =
        shader_package_semantic_debug_from_shpk_bytes("shader/sm5/shpk/character.shpk", &bytes)
            .expect("shader package debug");

    assert_eq!(debug.material_constants.len(), 2);
    assert_eq!(debug.material_constants[1].id, G_AMBIENT_OCCLUSION_MASK);
    assert_eq!(debug.material_constants[1].byte_size, 0);
    assert_eq!(debug.material_constants[1].default_values, Some(Vec::new()));
}

#[test]
fn shader_package_semantic_debug_preserves_parameters_without_defaults() {
    let bytes = test_shpk_without_material_defaults(&[(G_AMBIENT_OCCLUSION_MASK, 4)]);

    let debug =
        shader_package_semantic_debug_from_shpk_bytes("shader/sm5/shpk/character.shpk", &bytes)
            .expect("shader package debug");

    assert_eq!(debug.material_constants.len(), 1);
    assert_eq!(debug.material_constants[0].id, G_AMBIENT_OCCLUSION_MASK);
    assert_eq!(debug.material_constants[0].byte_size, 4);
    assert_eq!(debug.material_constants[0].default_values, None);
    assert!(shader_package_material_defaults(&bytes).is_empty());
}

#[test]
fn shader_package_semantic_debug_reads_ps3_material_defaults_as_big_endian() {
    let bytes = test_shpk_with_semantics_for_platform(
        &[(G_ALPHA_THRESHOLD, &[0.35])],
        &[],
        &[],
        &[],
        crate::assets::resource::Platform::PS3,
    );

    let params =
        shader_package_material_parameters_for_platform(&bytes, crate::assets::resource::Platform::PS3);
    assert_eq!(params.len(), 1);
    assert_eq!(params[0].id, G_ALPHA_THRESHOLD);
    assert_eq!(params[0].default_values, Some(vec![0.35]));
}

#[test]
fn shader_package_semantic_debug_preserves_key_scopes_and_constant_defaults() {
    let bytes = test_shpk_with_semantics(
        &[(G_ALPHA_THRESHOLD, &[0.35, 0.75])],
        &[(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_ON)],
        &[(GET_VALUES, GET_VALUES_COMPATIBILITY)],
        &[(GET_DECAL_COLOR, GET_DECAL_COLOR_RGBA)],
    );

    let debug = shader_package_semantic_debug_from_shpk_bytes(
        r"Shader\SM5\ShPk\Character.ShPk",
        &bytes,
    )
    .expect("shader package debug");

    assert_eq!(debug.path, "shader/sm5/shpk/character.shpk");
    assert_eq!(debug.name, "character.shpk");
    assert_eq!(
        debug.material_keys,
        vec![ShaderPackageKeyDefaultDebug {
            id: APPLY_ALPHA_TEST,
            id_hex: hex_u32(APPLY_ALPHA_TEST),
            name: Some("ApplyAlphaTest".to_string()),
            default_value: APPLY_ALPHA_TEST_ON,
            default_value_hex: hex_u32(APPLY_ALPHA_TEST_ON),
            default_value_name: Some("ApplyAlphaTestOn".to_string()),
        }]
    );
    assert_eq!(debug.system_keys[0].id, GET_VALUES);
    assert_eq!(
        debug.system_keys[0].default_value_name.as_deref(),
        Some("GetValuesCompatibility")
    );
    assert_eq!(debug.scene_keys[0].id, GET_DECAL_COLOR);
    assert_eq!(
        debug.scene_keys[0].default_value_name.as_deref(),
        Some("GetDecalColorRGBA")
    );
    assert_eq!(
        debug.material_constants,
        vec![ShaderPackageMaterialConstantDebug {
            id: G_ALPHA_THRESHOLD,
            id_hex: hex_u32(G_ALPHA_THRESHOLD),
            name: Some("g_AlphaThreshold".to_string()),
            byte_offset: 0,
            byte_size: 8,
            default_values: Some(vec![0.35, 0.75]),
        }]
    );
}

#[test]
fn shader_package_semantic_debug_from_resource_resolves_package_name() {
    let bytes =
        test_shpk_with_semantics(&[], &[(APPLY_ALPHA_TEST, APPLY_ALPHA_TEST_ON)], &[], &[]);
    let path = "shader/sm5/shpk/character.shpk";
    let expected = shader_package_semantic_debug_from_shpk_bytes(path, &bytes)
        .expect("expected shader package debug");
    let mut resource = TestShaderPackageResource {
        path: path.to_string(),
        bytes,
    };

    let actual = shader_package_semantic_debug_from_resource(&mut resource, "character.shpk")
        .expect("resource shader package debug");

    assert_eq!(actual, expected);
}

#[test]
fn composed_material_semantics_material_constant_overrides_shader_package_default() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[(G_ALPHA_THRESHOLD, &[0.2])]);
    let material = test_mtrl_with_constant(G_ALPHA_THRESHOLD, &[0.7], 0);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(composed_material_alpha_threshold(&semantics), Some(0.2));

    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_alpha_threshold(&semantics), Some(0.7));
}

#[test]
fn composed_material_transparency_uses_resolved_material_constant() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[(G_TRANSPARENCY, &[0.35])]);

    assert_eq!(
        composed_material_transparency(&semantics, "character.shpk"),
        0.0
    );
    assert_eq!(
        composed_material_transparency(&semantics, "water.shpk"),
        1.0
    );

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(
        composed_material_transparency(&semantics, "water.shpk"),
        0.35
    );

    let material = test_mtrl_with_constant(G_TRANSPARENCY, &[0.72], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_transparency(&semantics, "water.shpk"),
        0.72
    );

    let material = test_mtrl_with_constant(G_TRANSPARENCY, &[8.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_transparency(&semantics, "water.shpk"),
        1.0
    );
}

#[test]
fn composed_material_water_colors_use_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_water_deep_color(&semantics),
        [0.3529, 0.372_549, 0.3921, 1.0]
    );
    assert_eq!(
        composed_material_water_refraction_color(&semantics),
        [0.4117, 0.4313, 0.4509, 1.0]
    );
    assert_eq!(
        composed_material_water_whitecap_color(&semantics),
        [0.4509, 0.4705, 0.4901, 0.3]
    );

    let shader_package = test_shpk_with_material_defaults(&[
        (G_WATER_DEEP_COLOR, &[0.1, 0.2, 0.3]),
        (G_WATER_REFRACTION_COLOR, &[0.4, 0.5, 0.6]),
        (G_WATER_WHITECAP_COLOR, &[0.7, 0.8, 0.9, 0.25]),
    ]);
    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(
        composed_material_water_deep_color(&semantics),
        [0.1, 0.2, 0.3, 1.0]
    );
    assert_eq!(
        composed_material_water_refraction_color(&semantics),
        [0.4, 0.5, 0.6, 1.0]
    );
    assert_eq!(
        composed_material_water_whitecap_color(&semantics),
        [0.7, 0.8, 0.9, 0.25]
    );

    let material = test_mtrl_with_constant(G_WATER_DEEP_COLOR, &[0.9, f32::NAN], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_water_deep_color(&semantics),
        [0.9, 0.372_549, 0.3921, 1.0]
    );
}

#[test]
fn composed_character_transparency_keys_preserve_depth_and_lighting_policy() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_draw_depth_mode(&semantics),
        MaterialDrawDepthMode::None
    );
    assert_eq!(
        composed_material_lighting_mode(&semantics),
        MaterialLightingMode::Default
    );

    semantics.apply_shader_package_key_default(DRAW_DEPTH_MODE, DRAW_DEPTH_MODE_DITHER);
    semantics.apply_shader_package_key_default(ENABLE_LIGHTING, ENABLE_LIGHTING_ON);
    assert_eq!(
        composed_material_draw_depth_mode(&semantics),
        MaterialDrawDepthMode::Dither
    );
    assert_eq!(
        composed_material_lighting_mode(&semantics),
        MaterialLightingMode::Enabled
    );

    semantics.apply_material_key(ENABLE_LIGHTING, ENABLE_LIGHTING_OFF);
    assert_eq!(
        composed_material_lighting_mode(&semantics),
        MaterialLightingMode::Disabled
    );

    semantics.apply_material_key(DRAW_DEPTH_MODE, 0xDEAD_BEEF);
    semantics.apply_material_key(ENABLE_LIGHTING, 0xCAFE_BABE);
    assert_eq!(
        composed_material_draw_depth_mode(&semantics),
        MaterialDrawDepthMode::Unknown
    );
    assert_eq!(
        composed_material_lighting_mode(&semantics),
        MaterialLightingMode::Unknown
    );
}

#[test]
fn composed_character_flow_mode_preserves_default_override_and_unknown() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_flow_mode(&semantics),
        MaterialFlowMode::Standard
    );

    semantics.apply_shader_package_key_default(CATEGORY_FLOW_MAP_TYPE, FLOW_MAP_STANDARD);
    assert_eq!(
        composed_material_flow_mode(&semantics),
        MaterialFlowMode::Standard
    );

    semantics.apply_material_key(CATEGORY_FLOW_MAP_TYPE, FLOW_MAP_FLOW);
    assert_eq!(
        composed_material_flow_mode(&semantics),
        MaterialFlowMode::Flow
    );

    semantics.apply_material_key(CATEGORY_FLOW_MAP_TYPE, 0xDEAD_BEEF);
    assert_eq!(
        composed_material_flow_mode(&semantics),
        MaterialFlowMode::Unknown
    );
}

#[test]
fn composed_specular_type_preserves_default_mask_and_unknown_raw_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_specular_type(&semantics),
        (MaterialSpecularType::Default, None)
    );

    semantics.apply_shader_package_key_default(CATEGORY_SPECULAR_TYPE, SPECULAR_TYPE_DEFAULT);
    assert_eq!(
        composed_material_specular_type(&semantics),
        (MaterialSpecularType::Default, Some(SPECULAR_TYPE_DEFAULT))
    );

    semantics.apply_material_key(CATEGORY_SPECULAR_TYPE, SPECULAR_TYPE_MASK);
    assert_eq!(
        composed_material_specular_type(&semantics),
        (MaterialSpecularType::Mask, Some(SPECULAR_TYPE_MASK))
    );

    semantics.apply_material_key(CATEGORY_SPECULAR_TYPE, 0xDEAD_BEEF);
    assert_eq!(
        composed_material_specular_type(&semantics),
        (MaterialSpecularType::Unknown, Some(0xDEAD_BEEF))
    );
}

#[test]
fn composed_get_values_mode_preserves_known_and_unknown_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_value_mode(&semantics),
        (MaterialValueMode::Single, None)
    );

    semantics.apply_shader_package_key_default(GET_VALUES, GET_ALPHA_MULTI_VALUES);
    assert_eq!(
        composed_material_value_mode(&semantics),
        (MaterialValueMode::AlphaMulti, Some(GET_ALPHA_MULTI_VALUES))
    );

    for (value, expected) in [
        (GET_VALUES_SINGLE, MaterialValueMode::Single),
        (GET_VALUES_MULTI, MaterialValueMode::Multi),
        (GET_ALPHA_MULTI_VALUES, MaterialValueMode::AlphaMulti),
        (GET_ALPHA_MULTI_VALUES2, MaterialValueMode::AlphaMulti2),
        (GET_ALPHA_MULTI_VALUES3, MaterialValueMode::AlphaMulti3),
        (GET_VALUES_MULTI_MATERIAL, MaterialValueMode::MultiMaterial),
        (GET_VALUES_COMPATIBILITY, MaterialValueMode::Compatibility),
        (0xDEAD_BEEF, MaterialValueMode::Unknown),
    ] {
        semantics.apply_material_key(GET_VALUES, value);
        assert_eq!(
            composed_material_value_mode(&semantics),
            (expected, Some(value))
        );
    }
}

#[test]
fn composed_character_compatibility_gate_accepts_current_and_legacy_keys() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert!(!composed_material_uses_compatibility_values(&semantics));

    semantics.apply_material_key(GET_VALUES, GET_VALUES_COMPATIBILITY);
    assert!(composed_material_uses_compatibility_values(&semantics));

    semantics.apply_material_key(GET_VALUES, GET_VALUES_MULTI_MATERIAL);
    assert!(!composed_material_uses_compatibility_values(&semantics));

    semantics.apply_material_key(
        GET_VALUES_TEXTURE_TYPE,
        GET_VALUES_TEXTURE_TYPE_COMPATIBILITY,
    );
    assert!(composed_material_uses_compatibility_values(&semantics));
}

#[test]
fn composed_sub_color_mode_preserves_known_and_unknown_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_sub_color_mode(&semantics),
        MaterialSubColorMode::None
    );

    semantics.apply_shader_package_key_default(GET_SUB_COLOR, GET_SUB_COLOR_FACE);
    assert_eq!(
        composed_material_sub_color_mode(&semantics),
        MaterialSubColorMode::Face
    );

    semantics.apply_material_key(GET_SUB_COLOR, GET_SUB_COLOR_HAIR);
    assert_eq!(
        composed_material_sub_color_mode(&semantics),
        MaterialSubColorMode::Hair
    );

    semantics.apply_material_key(GET_SUB_COLOR, 0xDEAD_BEEF);
    assert_eq!(
        composed_material_sub_color_mode(&semantics),
        MaterialSubColorMode::Unknown
    );
}

#[test]
fn composed_decal_color_mode_preserves_default_override_and_unknown_raw_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_decal_color_mode(&semantics),
        (MaterialDecalColorMode::Off, None)
    );

    semantics.apply_shader_package_key_default(GET_DECAL_COLOR, GET_DECAL_COLOR_OFF);
    assert_eq!(
        composed_material_decal_color_mode(&semantics),
        (MaterialDecalColorMode::Off, Some(GET_DECAL_COLOR_OFF))
    );

    semantics.apply_shader_package_key_default(GET_DECAL_COLOR, GET_DECAL_COLOR_ALPHA);
    assert_eq!(
        composed_material_decal_color_mode(&semantics),
        (MaterialDecalColorMode::Off, Some(GET_DECAL_COLOR_OFF))
    );

    semantics.apply_material_key(GET_DECAL_COLOR, GET_DECAL_COLOR_RGBA);
    assert_eq!(
        composed_material_decal_color_mode(&semantics),
        (MaterialDecalColorMode::Rgba, Some(GET_DECAL_COLOR_RGBA))
    );

    semantics.apply_material_key(GET_DECAL_COLOR, 0xDEAD_BEEF);
    assert_eq!(
        composed_material_decal_color_mode(&semantics),
        (MaterialDecalColorMode::Unknown, Some(0xDEAD_BEEF))
    );

    let mut alpha_semantics = ComposedMaterialSemantics::default();
    alpha_semantics.apply_shader_package_key_default(GET_DECAL_COLOR, GET_DECAL_COLOR_ALPHA);
    assert_eq!(
        composed_material_decal_color_mode(&alpha_semantics),
        (MaterialDecalColorMode::Alpha, Some(GET_DECAL_COLOR_ALPHA))
    );
}

#[test]
fn composed_skin_value_mode_preserves_known_and_unknown_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_skin_value_mode(&semantics),
        MaterialSkinValueMode::None
    );

    for (value, expected) in [
        (GET_MATERIAL_VALUE_FACE, MaterialSkinValueMode::Face),
        (GET_MATERIAL_VALUE_BODY, MaterialSkinValueMode::Body),
        (GET_MATERIAL_VALUE_BODY_JJM, MaterialSkinValueMode::BodyJjm),
        (
            GET_MATERIAL_VALUE_FACE_EMISSIVE,
            MaterialSkinValueMode::FaceEmissive,
        ),
        (0xDEAD_BEEF, MaterialSkinValueMode::Unknown),
    ] {
        semantics.apply_material_key(GET_MATERIAL_VALUE, value);
        assert_eq!(composed_material_skin_value_mode(&semantics), expected);
    }
}

#[test]
fn composed_character_scroll_variant_preserves_default_override_and_unknown_raw_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_character_scroll_variant(&semantics),
        (MaterialCharacterScrollVariant::None, None)
    );

    semantics.apply_shader_package_key_default(
        CHARACTER_SCROLL_VARIANT,
        CHARACTER_SCROLL_VARIANT_69EB4AE0,
    );
    assert_eq!(
        composed_material_character_scroll_variant(&semantics),
        (
            MaterialCharacterScrollVariant::Value69eb4ae0,
            Some(CHARACTER_SCROLL_VARIANT_69EB4AE0)
        )
    );

    semantics.apply_material_key(CHARACTER_SCROLL_VARIANT, CHARACTER_SCROLL_VARIANT_9A8A46F5);
    assert_eq!(
        composed_material_character_scroll_variant(&semantics),
        (
            MaterialCharacterScrollVariant::Value9a8a46f5,
            Some(CHARACTER_SCROLL_VARIANT_9A8A46F5)
        )
    );

    semantics.apply_material_key(CHARACTER_SCROLL_VARIANT, 0xDEAD_BEEF);
    assert_eq!(
        composed_material_character_scroll_variant(&semantics),
        (MaterialCharacterScrollVariant::Unknown, Some(0xDEAD_BEEF))
    );
}

#[test]
fn composed_lightshaft_type_preserves_default_override_and_unknown_raw_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_lightshaft_type(&semantics),
        (MaterialLightShaftType::None, None)
    );

    semantics.apply_shader_package_key_default(LIGHTSHAFT_TYPE, LIGHTSHAFT_TYPE_0);
    assert_eq!(
        composed_material_lightshaft_type(&semantics),
        (MaterialLightShaftType::Type0, Some(LIGHTSHAFT_TYPE_0))
    );

    semantics.apply_material_key(LIGHTSHAFT_TYPE, LIGHTSHAFT_TYPE_1);
    assert_eq!(
        composed_material_lightshaft_type(&semantics),
        (MaterialLightShaftType::Type1, Some(LIGHTSHAFT_TYPE_1))
    );

    semantics.apply_material_key(LIGHTSHAFT_TYPE, 0xDEAD_BEEF);
    assert_eq!(
        composed_material_lightshaft_type(&semantics),
        (MaterialLightShaftType::Unknown, Some(0xDEAD_BEEF))
    );
}

#[test]
fn composed_material_alpha_params_use_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_ALPHA_APERTURE, &[2.5]),
        (G_ALPHA_OFFSET, &[-0.25]),
        (G_VERTEX_ALPHA_TO_ONE, &[0.01]),
        (G_SHADOW_ALPHA_THRESHOLD, &[0.35]),
    ]);

    assert_eq!(composed_material_alpha_aperture(&semantics), 2.0);
    assert_eq!(composed_material_alpha_offset(&semantics), 0.0);
    assert_eq!(composed_material_vertex_alpha_to_one(&semantics), 0.0);
    assert_eq!(composed_material_shadow_alpha_threshold(&semantics), 0.5);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(composed_material_alpha_aperture(&semantics), 2.5);
    assert_eq!(composed_material_alpha_offset(&semantics), -0.25);
    assert_eq!(composed_material_vertex_alpha_to_one(&semantics), 0.01);
    assert_eq!(composed_material_shadow_alpha_threshold(&semantics), 0.35);

    let material = test_mtrl_with_constant(G_ALPHA_APERTURE, &[4.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_alpha_aperture(&semantics), 4.0);

    let material = test_mtrl_with_constant(G_ALPHA_OFFSET, &[0.2], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_alpha_offset(&semantics), 0.2);

    let material = test_mtrl_with_constant(G_VERTEX_ALPHA_TO_ONE, &[1.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_vertex_alpha_to_one(&semantics), 1.0);

    let material = test_mtrl_with_constant(G_SHADOW_ALPHA_THRESHOLD, &[1.5], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_shadow_alpha_threshold(&semantics), 1.0);

    let material = test_mtrl_with_constant(G_ALPHA_APERTURE, &[f32::NAN], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_alpha_aperture(&semantics), 2.0);

    let material = test_mtrl_with_constant(G_ALPHA_OFFSET, &[f32::INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_alpha_offset(&semantics), 0.0);

    let material = test_mtrl_with_constant(G_VERTEX_ALPHA_TO_ONE, &[f32::NAN], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_vertex_alpha_to_one(&semantics), 0.0);

    let material = test_mtrl_with_constant(G_SHADOW_ALPHA_THRESHOLD, &[f32::NEG_INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_shadow_alpha_threshold(&semantics), 0.5);
}

#[test]
fn composed_material_glass_params_use_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_GLASS_IOR, &[1.33]),
        (G_GLASS_THICKNESS_MAX, &[0.08]),
    ]);

    assert_eq!(composed_material_glass_ior(&semantics), 1.0);
    assert_eq!(composed_material_glass_thickness_max(&semantics), 0.01);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(composed_material_glass_ior(&semantics), 1.33);
    assert_eq!(composed_material_glass_thickness_max(&semantics), 0.08);

    let material = test_mtrl_with_constant(G_GLASS_IOR, &[1.52], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_glass_ior(&semantics), 1.52);

    let material = test_mtrl_with_constant(G_GLASS_THICKNESS_MAX, &[0.125], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_glass_thickness_max(&semantics), 0.125);

    let material = test_mtrl_with_constant(G_GLASS_IOR, &[f32::NAN], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_glass_ior(&semantics), 1.0);

    let material = test_mtrl_with_constant(G_GLASS_THICKNESS_MAX, &[f32::INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_glass_thickness_max(&semantics), 0.01);
}

#[test]
fn composed_material_normal_scales_use_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_NORMAL_SCALE, &[0.65]),
        (G_MULTI_NORMAL_SCALE, &[0.75]),
        (G_DETAIL_NORMAL_SCALE, &[0.85]),
        (G_MULTI_DETAIL_NORMAL_SCALE, &[0.95]),
    ]);

    assert_eq!(composed_material_normal_scale(&semantics), 1.0);
    assert_eq!(composed_material_multi_normal_scale(&semantics), 1.0);
    assert_eq!(composed_material_detail_normal_scale(&semantics), 1.0);
    assert_eq!(composed_material_multi_detail_normal_scale(&semantics), 1.0);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(composed_material_normal_scale(&semantics), 0.65);
    assert_eq!(composed_material_multi_normal_scale(&semantics), 0.75);
    assert_eq!(composed_material_detail_normal_scale(&semantics), 0.85);
    assert_eq!(
        composed_material_multi_detail_normal_scale(&semantics),
        0.95
    );

    let material = test_mtrl_with_constant(G_NORMAL_SCALE, &[1.75], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_normal_scale(&semantics), 1.75);

    let material = test_mtrl_with_constant(G_MULTI_NORMAL_SCALE, &[2.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_multi_normal_scale(&semantics), 2.25);

    let material = test_mtrl_with_constant(G_DETAIL_NORMAL_SCALE, &[3.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_detail_normal_scale(&semantics), 3.25);

    let material = test_mtrl_with_constant(G_MULTI_DETAIL_NORMAL_SCALE, &[8.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_multi_detail_normal_scale(&semantics), 4.0);
}

#[test]
fn composed_material_latent_motion_and_tile_bias_use_resolved_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_TILE_MIP_BIAS_OFFSET, &[0.25]),
        (G_VERTEX_MOVEMENT_SCALE, &[0.75]),
        (G_VERTEX_MOVEMENT_MAX_LENGTH, &[3.0]),
    ]);

    assert_eq!(composed_material_tile_mip_bias_offset(&semantics), 0.0);
    assert_eq!(composed_material_vertex_movement_scale(&semantics), 1.0);
    assert_eq!(
        composed_material_vertex_movement_max_length(&semantics),
        1.0
    );

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(composed_material_tile_mip_bias_offset(&semantics), 0.25);
    assert_eq!(composed_material_vertex_movement_scale(&semantics), 0.75);
    assert_eq!(
        composed_material_vertex_movement_max_length(&semantics),
        3.0
    );

    let material = test_mtrl_with_constant(G_TILE_MIP_BIAS_OFFSET, &[-1.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_tile_mip_bias_offset(&semantics), -1.0);

    let material = test_mtrl_with_constant(G_VERTEX_MOVEMENT_SCALE, &[1.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_vertex_movement_scale(&semantics), 1.25);

    let material = test_mtrl_with_constant(G_VERTEX_MOVEMENT_MAX_LENGTH, &[10.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_vertex_movement_max_length(&semantics),
        10.0
    );

    let material = test_mtrl_with_constant(G_TILE_MIP_BIAS_OFFSET, &[f32::NAN], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_tile_mip_bias_offset(&semantics), 0.0);
    let material = test_mtrl_with_constant(G_VERTEX_MOVEMENT_SCALE, &[f32::INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_vertex_movement_scale(&semantics), 1.0);
    let material =
        test_mtrl_with_constant(G_VERTEX_MOVEMENT_MAX_LENGTH, &[f32::NEG_INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_vertex_movement_max_length(&semantics),
        1.0
    );
}

#[test]
fn composed_material_tile_select_uses_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_TILE_INDEX, &[3.0]),
        (G_TILE_ALPHA, &[0.75]),
        (G_TILE_SCALE, &[16.0, 8.0]),
    ]);

    assert_eq!(composed_material_tile_index(&semantics), 0.0);
    assert_eq!(composed_material_tile_alpha(&semantics), 1.0);
    assert_eq!(composed_material_tile_scale(&semantics), [16.0, 16.0]);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(composed_material_tile_index(&semantics), 3.0);
    assert_eq!(composed_material_tile_alpha(&semantics), 0.75);
    assert_eq!(composed_material_tile_scale(&semantics), [16.0, 8.0]);

    let material = test_mtrl_with_constant(G_TILE_INDEX, &[9.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_tile_index(&semantics), 9.0);

    let material = test_mtrl_with_constant(G_TILE_ALPHA, &[0.35], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_tile_alpha(&semantics), 0.35);

    let material = test_mtrl_with_constant(G_TILE_SCALE, &[4.0, 2.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_tile_scale(&semantics), [4.0, 2.0]);
}

#[test]
fn composed_material_toon_sheen_sphere_params_use_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_TOON_INDEX, &[3.0]),
        (G_TOON_LIGHT_SCALE, &[1.5]),
        (G_TOON_LIGHT_SPEC_APERTURE, &[42.0]),
        (G_TOON_REFLECTION_SCALE, &[3.25]),
        (G_TOON_SPEC_INDEX, &[2.0]),
        (G_SHEEN_RATE, &[0.25]),
        (G_SHEEN_TINT_RATE, &[0.35]),
        (G_SHEEN_APERTURE, &[0.8]),
        (G_SPHERE_MAP_INDEX, &[2.0]),
    ]);

    assert_eq!(composed_material_toon_index(&semantics), 0.0);
    assert_eq!(composed_material_toon_light_scale(&semantics), 2.0);
    assert_eq!(composed_material_toon_light_spec_aperture(&semantics), 50.0);
    assert_eq!(composed_material_toon_reflection_scale(&semantics), 2.5);
    assert_eq!(composed_material_toon_spec_index(&semantics), 4.0e-45);
    assert_eq!(composed_material_sheen_rate(&semantics), 0.0);
    assert_eq!(composed_material_sheen_tint_rate(&semantics), 0.0);
    assert_eq!(composed_material_sheen_aperture(&semantics), 1.0);
    assert_eq!(composed_material_sphere_map_index(&semantics), 0.0);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(composed_material_toon_index(&semantics), 3.0);
    assert_eq!(composed_material_toon_light_scale(&semantics), 1.5);
    assert_eq!(composed_material_toon_light_spec_aperture(&semantics), 42.0);
    assert_eq!(composed_material_toon_reflection_scale(&semantics), 3.25);
    assert_eq!(composed_material_toon_spec_index(&semantics), 2.0);
    assert_eq!(composed_material_sheen_rate(&semantics), 0.25);
    assert_eq!(composed_material_sheen_tint_rate(&semantics), 0.35);
    assert_eq!(composed_material_sheen_aperture(&semantics), 0.8);
    assert_eq!(composed_material_sphere_map_index(&semantics), 2.0);

    let material = test_mtrl_with_constant(G_TOON_INDEX, &[5.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_index(&semantics), 5.0);

    let material = test_mtrl_with_constant(G_TOON_LIGHT_SCALE, &[2.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_light_scale(&semantics), 2.25);

    let material = test_mtrl_with_constant(G_TOON_LIGHT_SPEC_APERTURE, &[64.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_light_spec_aperture(&semantics), 64.0);

    let material = test_mtrl_with_constant(G_TOON_REFLECTION_SCALE, &[4.5], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_reflection_scale(&semantics), 4.5);

    let material = test_mtrl_with_constant(G_TOON_SPEC_INDEX, &[6.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_spec_index(&semantics), 6.0);

    let material = test_mtrl_with_constant(G_SHEEN_RATE, &[0.45], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_sheen_rate(&semantics), 0.45);

    let material = test_mtrl_with_constant(G_SHEEN_TINT_RATE, &[0.55], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_sheen_tint_rate(&semantics), 0.55);

    let material = test_mtrl_with_constant(G_SHEEN_APERTURE, &[1.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_sheen_aperture(&semantics), 1.25);

    let material = test_mtrl_with_constant(G_SPHERE_MAP_INDEX, &[4.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_sphere_map_index(&semantics), 4.0);

    let material = test_mtrl_with_constant(G_TOON_INDEX, &[f32::NAN], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_index(&semantics), 0.0);

    let material = test_mtrl_with_constant(G_TOON_LIGHT_SCALE, &[f32::INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_light_scale(&semantics), 2.0);

    let material = test_mtrl_with_constant(G_TOON_LIGHT_SPEC_APERTURE, &[f32::NAN], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_light_spec_aperture(&semantics), 50.0);

    let material = test_mtrl_with_constant(G_TOON_REFLECTION_SCALE, &[f32::INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_reflection_scale(&semantics), 2.5);

    let material = test_mtrl_with_constant(G_TOON_SPEC_INDEX, &[f32::NEG_INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_toon_spec_index(&semantics), 4.0e-45);

    let material = test_mtrl_with_constant(G_SHEEN_APERTURE, &[f32::NEG_INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_sheen_aperture(&semantics), 1.0);
}

#[test]
fn composed_material_detail_uv_uses_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_DETAIL_ID, &[2.0]),
        (G_MULTI_DETAIL_ID, &[4.0]),
        (G_DETAIL_COLOR_UV_SCALE, &[8.0, 6.0, 4.0, 2.0]),
        (G_DETAIL_NORMAL_UV_SCALE, &[7.0, 5.0, 3.0, 1.0]),
    ]);

    assert_eq!(composed_material_detail_id(&semantics), 0.0);
    assert_eq!(composed_material_multi_detail_id(&semantics), 0.0);
    assert_eq!(
        composed_material_detail_color_uv_scale(&semantics),
        [4.0; 4]
    );
    assert_eq!(
        composed_material_detail_normal_uv_scale(&semantics),
        [4.0; 4]
    );

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(composed_material_detail_id(&semantics), 2.0);
    assert_eq!(composed_material_multi_detail_id(&semantics), 4.0);
    assert_eq!(
        composed_material_detail_color_uv_scale(&semantics),
        [8.0, 6.0, 4.0, 2.0]
    );
    assert_eq!(
        composed_material_detail_normal_uv_scale(&semantics),
        [7.0, 5.0, 3.0, 1.0]
    );

    let material = test_mtrl_with_constant(G_DETAIL_ID, &[9.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_detail_id(&semantics), 9.0);

    let material = test_mtrl_with_constant(G_MULTI_DETAIL_ID, &[11.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_multi_detail_id(&semantics), 11.0);

    let material = test_mtrl_with_constant(G_DETAIL_COLOR_UV_SCALE, &[1.0, 2.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_detail_color_uv_scale(&semantics),
        [1.0, 2.0, 4.0, 4.0]
    );

    let material = test_mtrl_with_constant(G_DETAIL_NORMAL_UV_SCALE, &[3.0, 4.0, 5.0, 6.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_detail_normal_uv_scale(&semantics),
        [3.0, 4.0, 5.0, 6.0]
    );
}

#[test]
fn composed_material_detail_colors_use_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_DETAIL_COLOR, &[0.2, 0.4, 0.6, 0.8]),
        (G_MULTI_DETAIL_COLOR, &[0.1, 0.3, 0.5, 0.7]),
    ]);

    assert_eq!(
        composed_material_detail_color(&semantics),
        [0.5, 0.5, 0.5, 1.0]
    );
    assert_eq!(
        composed_material_multi_detail_color(&semantics),
        [0.5, 0.5, 0.5, 1.0]
    );

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(
        composed_material_detail_color(&semantics),
        [0.2, 0.4, 0.6, 0.8]
    );
    assert_eq!(
        composed_material_multi_detail_color(&semantics),
        [0.1, 0.3, 0.5, 0.7]
    );

    let material = test_mtrl_with_constant(G_DETAIL_COLOR, &[0.9, 0.8, 0.7, 0.6], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_detail_color(&semantics),
        [0.9, 0.8, 0.7, 0.6]
    );

    let material = test_mtrl_with_constant(G_MULTI_DETAIL_COLOR, &[0.25, 0.5], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_multi_detail_color(&semantics),
        [0.25, 0.5, 0.5, 1.0]
    );

    let material =
        test_mtrl_with_constant(G_DETAIL_COLOR, &[0.3, f32::NAN, f32::INFINITY, 0.4], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_detail_color(&semantics),
        [0.3, 0.5, 0.5, 0.4]
    );
}

#[test]
fn composed_material_shader_colors_use_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_DIFFUSE_COLOR, &[0.8, 0.7, 0.6, 0.5]),
        (G_MULTI_DIFFUSE_COLOR, &[0.6, 0.7, 0.8, 0.9]),
        (G_EMISSIVE_COLOR, &[0.1, 0.2, 0.3, 1.0]),
        (G_MULTI_EMISSIVE_COLOR, &[0.4, 0.5, 0.6, 1.0]),
    ]);

    assert_eq!(composed_material_shader_diffuse_color(&semantics), [1.0; 4]);
    assert_eq!(
        composed_material_shader_multi_diffuse_color(&semantics),
        [1.0; 4]
    );
    assert_eq!(
        composed_material_shader_emissive_color(&semantics),
        [0.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        composed_material_shader_multi_emissive_color(&semantics),
        [0.0, 0.0, 0.0, 1.0]
    );

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(
        composed_material_shader_diffuse_color(&semantics),
        [0.8, 0.7, 0.6, 0.5]
    );
    assert_eq!(
        composed_material_shader_multi_diffuse_color(&semantics),
        [0.6, 0.7, 0.8, 0.9]
    );
    assert_eq!(
        composed_material_shader_emissive_color(&semantics),
        [0.1, 0.2, 0.3, 1.0]
    );
    assert_eq!(
        composed_material_shader_multi_emissive_color(&semantics),
        [0.4, 0.5, 0.6, 1.0]
    );

    let material = test_mtrl_with_constant(G_DIFFUSE_COLOR, &[0.25, 0.5], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_shader_diffuse_color(&semantics),
        [0.25, 0.5, 1.0, 1.0]
    );

    let material =
        test_mtrl_with_constant(G_EMISSIVE_COLOR, &[0.75, f32::NAN, f32::INFINITY, 0.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_shader_emissive_color(&semantics),
        [0.75, 0.0, 0.0, 0.25]
    );
}

#[test]
fn composed_material_outline_specular_occlusion_params_use_resolved_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_OUTLINE_COLOR, &[0.1, 0.2, 0.3, 0.4]),
        (G_OUTLINE_WIDTH, &[0.05]),
        (G_SPECULAR_COLOR_MASK, &[0.7, 0.8, 0.9, 1.0]),
        (G_SSAO_MASK, &[0.6]),
        (G_TEXTURE_MIP_BIAS, &[-0.75]),
        (G_SHADOW_POS_OFFSET, &[0.125]),
    ]);

    assert_eq!(
        composed_material_outline_color(&semantics),
        [0.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(composed_material_outline_width(&semantics), 0.0);
    assert_eq!(composed_material_specular_color_mask(&semantics), [1.0; 4]);
    assert_eq!(composed_material_ssao_mask(&semantics), 1.0);
    assert_eq!(composed_material_ambient_occlusion_mask(&semantics), None);
    assert_eq!(composed_material_texture_mip_bias(&semantics), 0.0);
    assert_eq!(composed_material_shadow_pos_offset(&semantics), 0.0);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(
        composed_material_outline_color(&semantics),
        [0.1, 0.2, 0.3, 0.4]
    );
    assert_eq!(composed_material_outline_width(&semantics), 0.05);
    assert_eq!(
        composed_material_specular_color_mask(&semantics),
        [0.7, 0.8, 0.9, 1.0]
    );
    assert_eq!(composed_material_ssao_mask(&semantics), 0.6);
    assert_eq!(composed_material_texture_mip_bias(&semantics), -0.75);
    assert_eq!(composed_material_shadow_pos_offset(&semantics), 0.125);

    let material = test_mtrl_with_constant(G_OUTLINE_COLOR, &[0.9, 0.8], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_outline_color(&semantics),
        [0.9, 0.8, 0.0, 1.0]
    );

    let material = test_mtrl_with_constant(G_OUTLINE_WIDTH, &[0.2], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_outline_width(&semantics), 0.2);

    let material = test_mtrl_with_constant(G_SPECULAR_COLOR_MASK, &[0.25, 0.5], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_specular_color_mask(&semantics),
        [0.25, 0.5, 1.0, 1.0]
    );

    let material = test_mtrl_with_constant(G_SSAO_MASK, &[0.35], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_ssao_mask(&semantics), 0.35);

    let material = test_mtrl_with_constant(G_TEXTURE_MIP_BIAS, &[1.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_texture_mip_bias(&semantics), 1.25);

    let material = test_mtrl_with_constant(G_SHADOW_POS_OFFSET, &[-0.2], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_shadow_pos_offset(&semantics), -0.2);

    let material =
        test_mtrl_with_constant(G_OUTLINE_COLOR, &[0.3, f32::NAN, f32::INFINITY, 0.4], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_outline_color(&semantics),
        [0.3, 0.0, 0.0, 0.4]
    );

    let material = test_mtrl_with_constant(G_SSAO_MASK, &[f32::NEG_INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_ssao_mask(&semantics), 1.0);
}

#[test]
fn composed_material_ambient_occlusion_mask_preserves_optional_finite_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(composed_material_ambient_occlusion_mask(&semantics), None);

    let shader_package =
        test_shpk_with_material_defaults(&[(G_AMBIENT_OCCLUSION_MASK, &[0.65])]);
    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(
        composed_material_ambient_occlusion_mask(&semantics),
        Some(0.65)
    );

    let material = test_mtrl_with_constant(G_AMBIENT_OCCLUSION_MASK, &[0.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_ambient_occlusion_mask(&semantics),
        Some(0.25)
    );

    let material = test_mtrl_with_constant(G_AMBIENT_OCCLUSION_MASK, &[f32::INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_ambient_occlusion_mask(&semantics), None);
}

#[test]
fn composed_material_uv_scroll_uses_meddletools_multiplier_mapping() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package =
        test_shpk_with_material_defaults(&[(G_UV_SCROLL_TIME, &[10.0, 20.0, 30.0, 40.0])]);

    assert_eq!(composed_material_uv_scroll(&semantics), [0.0; 4]);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(
        composed_material_uv_scroll(&semantics),
        [-10.0, 20.0, -30.0, 40.0]
    );

    let material = test_mtrl_with_constant(G_UV_SCROLL_TIME, &[1.0, 2.0, 3.0, 4.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_uv_scroll(&semantics),
        [-1.0, 2.0, -3.0, 4.0]
    );

    let material = test_mtrl_with_constant(G_UV_SCROLL_TIME, &[5.0, 6.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_uv_scroll(&semantics),
        [-5.0, 6.0, 0.0, 0.0]
    );
}

#[test]
fn composed_material_lightshaft_params_use_resolved_material_constants() {
    let mut semantics = ComposedMaterialSemantics::default();
    let shader_package = test_shpk_with_material_defaults(&[
        (G_LIGHTSHAFT_COLOR, &[0.2, 0.4, 0.6, 0.8]),
        (G_LIGHTSHAFT_TEX_ANIM, &[0.1, 0.2, 0.3, 0.4]),
        (G_LIGHTSHAFT_TEX_U, &[1.5, 0.5, 0.25]),
        (G_LIGHTSHAFT_TEX_V, &[0.25, 1.75, 0.5]),
        (G_LIGHTSHAFT_RAY, &[2.0, 3.0, 4.0, 5.0]),
        (G_LIGHTSHAFT_ANGLE_CLIP, &[0.4]),
        (G_LIGHTSHAFT_NEAR_CLIP, &[1.25]),
    ]);

    assert_eq!(composed_material_lightshaft_color(&semantics), [1.0; 4]);
    assert_eq!(composed_material_lightshaft_tex_anim(&semantics), [0.0; 4]);
    assert_eq!(
        composed_material_lightshaft_tex_u(&semantics),
        [1.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(
        composed_material_lightshaft_tex_v(&semantics),
        [0.0, 1.0, 0.0, 0.0]
    );
    assert_eq!(composed_material_lightshaft_ray(&semantics), [0.0; 4]);
    assert_eq!(composed_material_lightshaft_angle_clip(&semantics), 0.0);
    assert_eq!(composed_material_lightshaft_near_clip(&semantics), 0.25);

    semantics.apply_shader_package_material_constants(&shader_package);
    assert_eq!(
        composed_material_lightshaft_color(&semantics),
        [0.2, 0.4, 0.6, 0.8]
    );
    assert_eq!(
        composed_material_lightshaft_tex_anim(&semantics),
        [0.1, 0.2, 0.3, 0.4]
    );
    assert_eq!(
        composed_material_lightshaft_tex_u(&semantics),
        [1.5, 0.5, 0.25, 0.0]
    );
    assert_eq!(
        composed_material_lightshaft_tex_v(&semantics),
        [0.25, 1.75, 0.5, 0.0]
    );
    assert_eq!(
        composed_material_lightshaft_ray(&semantics),
        [2.0, 3.0, 4.0, 5.0]
    );
    assert_eq!(composed_material_lightshaft_angle_clip(&semantics), 0.4);
    assert_eq!(composed_material_lightshaft_near_clip(&semantics), 1.25);

    let material = test_mtrl_with_constant(G_LIGHTSHAFT_COLOR, &[1.0, 0.5, 0.25], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_lightshaft_color(&semantics),
        [1.0, 0.5, 0.25, 1.0]
    );

    let material = test_mtrl_with_constant(G_LIGHTSHAFT_TEX_U, &[2.0, 3.0], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(
        composed_material_lightshaft_tex_u(&semantics),
        [2.0, 3.0, 0.0, 0.0]
    );

    let material = test_mtrl_with_constant(G_LIGHTSHAFT_NEAR_CLIP, &[f32::INFINITY], 0);
    semantics.apply_material_constants(&material);
    assert_eq!(composed_material_lightshaft_near_clip(&semantics), 0.25);
}

#[test]
fn classify_model_texture_recognizes_ffxiv_albedo_suffix() {
    assert_eq!(
        classify_model_texture(
            "chara/weapon/w1758/obj/body/b0001/texture/w1758b0001_a.tex",
            None
        ),
        ModelTextureKind::BaseColor
    );
}

#[test]
fn classify_model_texture_recognizes_colorset_index_map() {
    assert_eq!(
        classify_model_texture(
            "chara/weapon/w0525/obj/body/b0001/texture/v01_w0525b0001_id.tex",
            None
        ),
        ModelTextureKind::Index
    );
}

#[test]
fn explicit_sampler_kind_overrides_index_like_filename() {
    assert_eq!(
        classify_model_texture(
            "chara/weapon/w0001/obj/body/b0001/texture/w0001_index.tex",
            Some(ModelTextureKind::Normal),
        ),
        ModelTextureKind::Normal
    );
    assert_eq!(
        classify_model_texture(
            "chara/weapon/w0001/obj/body/b0001/texture/w0001_id.tex",
            Some(ModelTextureKind::MaterialMap),
        ),
        ModelTextureKind::MaterialMap
    );
}

#[test]
fn explicit_sampler_kind_reclassifies_cached_filename_guess() {
    assert_eq!(
        merge_texture_kind(
            ModelTextureKind::Index,
            ModelTextureKind::Normal,
            true,
        ),
        ModelTextureKind::Normal
    );
    assert_eq!(
        merge_texture_kind(
            ModelTextureKind::Normal,
            ModelTextureKind::Index,
            false,
        ),
        ModelTextureKind::Normal
    );
}

#[test]
fn sampler_classification_preserves_material_and_multi_roles() {
    assert_eq!(
        classify_sampler_name("g_SamplerMaterial"),
        Some(ModelTextureKind::MaterialMap)
    );
    assert_eq!(
        classify_sampler_name("g_MaterialSampler"),
        Some(ModelTextureKind::MaterialMap)
    );
    assert_eq!(
        classify_sampler_usage(icexiv_data::shpk::name_id(("g_SamplerMulti").as_bytes())),
        Some(ModelTextureKind::MultiMap)
    );
    assert_eq!(
        classify_sampler_name("g_MultiSampler"),
        Some(ModelTextureKind::MultiMap)
    );
    assert_eq!(
        classify_model_texture(
            "chara/weapon/w0001/obj/body/b0001/texture/unknown.tex",
            Some(ModelTextureKind::MaterialMap),
        ),
        ModelTextureKind::MaterialMap
    );
    assert_eq!(
        classify_model_texture(
            "chara/weapon/w0001/obj/body/b0001/texture/unknown.tex",
            Some(ModelTextureKind::MultiMap),
        ),
        ModelTextureKind::MultiMap
    );
}

#[test]
fn sampler_classification_covers_meddletools_texture_roles() {
    assert_eq!(
        classify_sampler_name("g_Sampler1"),
        Some(ModelTextureKind::SecondaryBaseColor)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerColorMap1"),
        Some(ModelTextureKind::SecondaryBaseColor)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerNormalMap1"),
        Some(ModelTextureKind::SecondaryNormal)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerSpecularMap1"),
        Some(ModelTextureKind::SecondarySpecular)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerSkinDiffuse"),
        Some(ModelTextureKind::BaseColor)
    );
    assert_eq!(
        classify_sampler_logical_role_name("g_SamplerSkinDiffuse"),
        Some(MaterialSamplerLogicalRole::SkinDiffuse)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerSkinNormal"),
        Some(ModelTextureKind::Normal)
    );
    assert_eq!(
        classify_sampler_logical_role_name("g_SamplerSkinNormal"),
        Some(MaterialSamplerLogicalRole::SkinNormal)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerSkinMask"),
        Some(ModelTextureKind::Mask)
    );
    assert_eq!(
        classify_sampler_logical_role_name("g_SamplerSkinMask"),
        Some(MaterialSamplerLogicalRole::SkinMask)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerEnvMap"),
        Some(ModelTextureKind::Environment)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerWaveMap"),
        Some(ModelTextureKind::WaterWave)
    );
    assert_eq!(
        classify_sampler_name("g_SamplerWaveMap1"),
        Some(ModelTextureKind::WaterWaveSecondary)
    );
    assert_eq!(
        classify_sampler_usage(icexiv_data::shpk::name_id(("g_SamplerWhitecapMap").as_bytes())),
        Some(ModelTextureKind::WaterWhitecap)
    );
}

#[test]
fn skin_sampler_slots_do_not_collapse_into_primary_texture_slots() {
    let textures = vec![
        test_texture("skin-diffuse.tex", ModelTextureKind::BaseColor),
        test_texture("primary-diffuse.tex", ModelTextureKind::BaseColor),
        test_texture("skin-normal.tex", ModelTextureKind::Normal),
        test_texture("primary-normal.tex", ModelTextureKind::Normal),
        test_texture("skin-mask.tex", ModelTextureKind::Mask),
        test_texture("primary-mask.tex", ModelTextureKind::Mask),
    ];
    let mut set = ModelTextureSet::default();

    for (index, role) in [
        MaterialSamplerLogicalRole::SkinDiffuse,
        MaterialSamplerLogicalRole::BaseColor,
        MaterialSamplerLogicalRole::SkinNormal,
        MaterialSamplerLogicalRole::Normal,
        MaterialSamplerLogicalRole::SkinMask,
        MaterialSamplerLogicalRole::Mask,
    ]
    .into_iter()
    .enumerate()
    {
        assign_model_texture_slot(&mut set, index, &textures[index], Some(role));
    }

    assert_eq!(set.skin_diffuse, Some(0));
    assert_eq!(set.base_color, Some(1));
    assert_eq!(set.skin_normal, Some(2));
    assert_eq!(set.normal, Some(3));
    assert_eq!(set.skin_mask, Some(4));
    assert_eq!(set.mask, Some(5));
}

#[test]
fn fallback_base_texture_ignores_specialized_maps() {
    let textures = vec![
        test_texture("emissive.tex", ModelTextureKind::Emissive),
        test_texture("normal.tex", ModelTextureKind::Normal),
        test_texture("mask.tex", ModelTextureKind::Mask),
        test_texture("material.tex", ModelTextureKind::MaterialMap),
        test_texture("multi.tex", ModelTextureKind::MultiMap),
        test_texture("specular.tex", ModelTextureKind::Specular),
        test_texture("color1.tex", ModelTextureKind::SecondaryBaseColor),
        test_texture("normal1.tex", ModelTextureKind::SecondaryNormal),
        test_texture("specular1.tex", ModelTextureKind::SecondarySpecular),
        test_texture("id.tex", ModelTextureKind::Index),
        test_texture("wave.tex", ModelTextureKind::WaterWave),
        test_texture("wave1.tex", ModelTextureKind::WaterWaveSecondary),
        test_texture("whitecap.tex", ModelTextureKind::WaterWhitecap),
        test_texture("environment.tex", ModelTextureKind::Environment),
    ];
    assert_eq!(
        choose_fallback_base_texture(&(0..textures.len()).collect::<Vec<_>>(), &textures),
        None
    );
}

#[test]
fn fallback_base_texture_allows_unknown_maps() {
    let textures = vec![
        test_texture("normal.tex", ModelTextureKind::Normal),
        test_texture("unknown.tex", ModelTextureKind::Other),
    ];
    assert_eq!(choose_fallback_base_texture(&[0, 1], &textures), Some(1));
}

#[test]
fn base_texture_alpha_drives_generic_alpha_classification() {
    for kind in [
        ModelTextureKind::Normal,
        ModelTextureKind::Mask,
        ModelTextureKind::MaterialMap,
        ModelTextureKind::MultiMap,
        ModelTextureKind::Specular,
        ModelTextureKind::Emissive,
        ModelTextureKind::Index,
        ModelTextureKind::WaterWave,
        ModelTextureKind::WaterWaveSecondary,
        ModelTextureKind::WaterWhitecap,
        ModelTextureKind::Environment,
        ModelTextureKind::Other,
    ] {
        let texture = test_texture_with_alpha("non-base-alpha.tex", kind, 0);
        assert!(!texture_alpha_affects_material_transparency(&texture));
    }

    let opaque_base =
        test_texture_with_alpha("base-opaque.tex", ModelTextureKind::BaseColor, 255);
    assert!(!texture_alpha_affects_material_transparency(&opaque_base));

    let alpha_base =
        test_texture_with_alpha("base-alpha.tex", ModelTextureKind::BaseColor, 128);
    assert!(texture_alpha_affects_material_transparency(&alpha_base));

    let alpha_secondary = test_texture_with_alpha(
        "base1-alpha.tex",
        ModelTextureKind::SecondaryBaseColor,
        128,
    );
    assert!(texture_alpha_affects_material_transparency(
        &alpha_secondary
    ));
}

#[test]
fn refresh_texture_set_alpha_uses_final_base_texture() {
    let textures = vec![
        test_texture_with_alpha("opaque-base.tex", ModelTextureKind::BaseColor, 255),
        test_texture_with_alpha("baked-base.tex", ModelTextureKind::BaseColor, 128),
    ];
    let mut set = ModelTextureSet {
        base_color: Some(0),
        has_alpha: true,
        ..Default::default()
    };

    refresh_texture_set_alpha(&mut set, &textures);
    assert!(!set.has_alpha);

    set.base_color = Some(1);
    refresh_texture_set_alpha(&mut set, &textures);
    assert!(set.has_alpha);

    let secondary_index = textures.len();
    let mut textures = textures;
    textures.push(test_texture_with_alpha(
        "secondary-base.tex",
        ModelTextureKind::SecondaryBaseColor,
        64,
    ));
    set.base_color = Some(0);
    set.secondary_base_color = Some(secondary_index);
    refresh_texture_set_alpha(&mut set, &textures);
    assert!(set.has_alpha);
}

#[test]
fn final_base_alpha_uses_blend_without_alpha_test() {
    let texture_set = ModelTextureSet {
        has_alpha: true,
        ..Default::default()
    };

    assert_eq!(
        model_material_alpha_mode("character.shpk", 0, &texture_set, false, None),
        MaterialAlphaMode::Blend
    );
}

#[test]
fn character_transparency_and_glass_packages_force_transparent_passes() {
    let texture_set = ModelTextureSet::default();
    assert_eq!(
        model_material_alpha_mode("charactertransparency.shpk", 0, &texture_set, false, None),
        MaterialAlphaMode::Blend
    );
    assert_eq!(
        model_material_alpha_mode("characterglass.shpk", 0, &texture_set, false, None),
        MaterialAlphaMode::Glass
    );
    assert_eq!(
        model_material_opacity(MaterialRenderMode::Glass),
        1.0
    );
}

#[test]
fn alpha_test_only_masks_supported_shader_packages() {
    let texture_set = ModelTextureSet {
        has_alpha: true,
        ..Default::default()
    };

    assert_eq!(
        model_material_alpha_mode("bg.shpk", 0, &texture_set, true, None),
        MaterialAlphaMode::Mask
    );
    assert_eq!(
        model_material_alpha_mode("lightshaft.shpk", 0, &texture_set, true, None),
        MaterialAlphaMode::Mask
    );
    assert_eq!(
        model_material_alpha_mode("character.shpk", 0, &texture_set, true, None),
        MaterialAlphaMode::Blend
    );
    assert_eq!(
        model_material_alpha_mode(
            "chara/weapon/material/character.shpk",
            0,
            &texture_set,
            true,
            None,
        ),
        MaterialAlphaMode::Blend
    );
}

#[test]
fn skin_clip_is_derived_from_threshold_independently_of_mtrl_flags() {
    for flags in [1, 0x0d] {
        for has_alpha in [false, true] {
            let textures = ModelTextureSet { has_alpha, ..Default::default() };
            let mode = |t| model_material_alpha_mode("skin.shpk", flags, &textures, false, t);
            assert_eq!(mode(None), MaterialAlphaMode::Opaque);
            assert_eq!(mode(Some(0.)), MaterialAlphaMode::Opaque);
            assert_eq!(mode(Some(0.5)), MaterialAlphaMode::Mask);
        }
    }
}

#[test]
fn character_nonzero_alpha_threshold_enables_cutout_without_translucency_flag() {
    let texture_set = ModelTextureSet::default();
    for package in ["character.shpk", "characterlegacy.shpk", "characterinc.shpk"] {
        assert_eq!(
            model_material_alpha_mode(package, 0x0d, &texture_set, false, Some(0.0)),
            MaterialAlphaMode::Opaque
        );
        assert_eq!(
            model_material_alpha_mode(package, 0x0d, &texture_set, false, Some(0.5)),
            MaterialAlphaMode::Mask
        );
        // ENABLE_TRANSLUCENCY (0x10) still takes precedence over cutout.
        assert_eq!(
            model_material_alpha_mode(package, 0x1d, &texture_set, false, Some(0.5)),
            MaterialAlphaMode::Blend
        );
    }
    assert_eq!(
        model_material_alpha_mode("hair.shpk", 0x0d, &texture_set, false, Some(0.5)),
        MaterialAlphaMode::Mask
    );
    assert_eq!(
        model_material_alpha_mode("characterstockings.shpk", 0, &texture_set, false, Some(0.5)),
        MaterialAlphaMode::Opaque
    );
}

#[test]
fn bg_color_change_texture_alpha_is_dye_mask_not_transparency() {
    let texture_set = ModelTextureSet {
        has_alpha: true,
        ..Default::default()
    };

    assert_eq!(
        model_material_alpha_mode("bgcolorchange.shpk", 0, &texture_set, false, None),
        MaterialAlphaMode::Opaque
    );
    assert_eq!(
        model_material_alpha_mode("bgcrestchange.shpk", 0, &texture_set, false, None),
        MaterialAlphaMode::Opaque
    );
    assert_eq!(
        model_material_alpha_mode(
            "bgcommon/hou/material/bgcolorchange.shpk",
            0,
            &texture_set,
            false,
            None,
        ),
        MaterialAlphaMode::Opaque
    );
    // 显式 alpha test 仍按 MTRL 数据走 cutout；其它 bg 包的 alpha 行为不变。
    assert_eq!(
        model_material_alpha_mode("bgcolorchange.shpk", 0, &texture_set, true, None),
        MaterialAlphaMode::Mask
    );
    assert_eq!(
        model_material_alpha_mode("bg.shpk", 0, &texture_set, false, None),
        MaterialAlphaMode::Blend
    );
}

#[test]
fn character_colorset_diffuse_multiply_is_compatibility_gated() {
    for family in [
        MaterialShaderFamily::Character,
        MaterialShaderFamily::CharacterStockings,
        MaterialShaderFamily::CharacterGlass,
        MaterialShaderFamily::CharacterTransparency,
        MaterialShaderFamily::CharacterScroll,
    ] {
        assert_eq!(
            color_table_diffuse_composition(family, true),
            ColorTableDiffuseComposition::Multiply
        );
        assert_eq!(
            color_table_diffuse_composition(family, false),
            ColorTableDiffuseComposition::Replace
        );
    }

    for family in [
        MaterialShaderFamily::Skin,
        MaterialShaderFamily::CharacterReflection,
        MaterialShaderFamily::CharacterTattoo,
        MaterialShaderFamily::CharacterOcclusion,
        MaterialShaderFamily::Bg,
    ] {
        assert_eq!(
            color_table_diffuse_composition(family, false),
            ColorTableDiffuseComposition::Multiply
        );
    }
}

#[test]
fn submesh_index_ranges_are_made_part_local() {
    let ranges = normalize_submesh_index_ranges(
        12,
        [
            test_submesh_range(0, 100, 6),
            test_submesh_range(1, 106, 6),
            test_submesh_range(2, 112, 3),
        ],
    );

    assert_eq!(
        ranges,
        vec![
            MeshIndexRange {
                submesh_index: Some(0),
                submesh: Some(test_submesh_info(0)),
                start: 0,
                end: 6,
            },
            MeshIndexRange {
                submesh_index: Some(1),
                submesh: Some(test_submesh_info(1)),
                start: 6,
                end: 12,
            },
        ]
    );
}

#[test]
fn submesh_index_ranges_accept_already_local_offsets() {
    let ranges = normalize_submesh_index_ranges(
        12,
        [test_submesh_range(0, 0, 3), test_submesh_range(1, 3, 9)],
    );

    assert_eq!(
        ranges,
        vec![
            MeshIndexRange {
                submesh_index: Some(0),
                submesh: Some(test_submesh_info(0)),
                start: 0,
                end: 3,
            },
            MeshIndexRange {
                submesh_index: Some(1),
                submesh: Some(test_submesh_info(1)),
                start: 3,
                end: 12,
            },
        ]
    );
}

#[test]
fn submesh_index_ranges_keep_nonzero_local_offsets() {
    let ranges = normalize_submesh_index_ranges(
        12,
        [test_submesh_range(0, 3, 3), test_submesh_range(1, 6, 6)],
    );

    assert_eq!(
        ranges,
        vec![
            MeshIndexRange {
                submesh_index: Some(0),
                submesh: Some(test_submesh_info(0)),
                start: 3,
                end: 6,
            },
            MeshIndexRange {
                submesh_index: Some(1),
                submesh: Some(test_submesh_info(1)),
                start: 6,
                end: 12,
            },
        ]
    );
}

#[test]
fn submesh_index_ranges_keep_attribute_info_for_full_mesh_range() {
    let ranges = normalize_submesh_index_ranges(12, [test_submesh_range(2, 0, 12)]);

    assert_eq!(
        ranges,
        vec![MeshIndexRange {
            submesh_index: None,
            submesh: Some(test_submesh_info(2)),
            start: 0,
            end: 12,
        }]
    );
}

#[test]
fn remap_mesh_vertices_keeps_submesh_vertex_order() {
    let vertices = vec![
        test_vertex(0.0),
        test_vertex(1.0),
        test_vertex(2.0),
        test_vertex(3.0),
    ];

    let (remapped_vertices, remapped_indices) =
        remap_mesh_vertices(&vertices, &[2, 0, 3, 2, 3, 1]).expect("valid remap");

    assert_eq!(remapped_indices, vec![0, 1, 2, 0, 2, 3]);
    assert_eq!(
        remapped_vertices
            .iter()
            .map(|vertex| vertex.position[0])
            .collect::<Vec<_>>(),
        vec![2.0, 0.0, 3.0, 1.0]
    );
}

#[test]
fn shape_remap_splits_only_the_targeted_index_occurrence() {
    let vertices = vec![
        test_vertex(0.0),
        test_vertex(1.0),
        test_vertex(2.0),
        test_vertex(3.0),
        test_vertex(10.0),
    ];
    let target = crate::assets::mdl_geometry::MdlGeometryShapeTarget {
        info: crate::assets::model::ModelShapeInfo {
            index: 0,
            name: Some("shape_a".to_string()),
            shape_index_mask: 1,
            shape_index_mask_hex: "0x00000001".to_string(),
            shape_mesh_index: 0,
            shape_value_count: 1,
        },
        replacements: vec![crate::assets::mdl_geometry::MdlGeometryShapeReplacement {
            base_indices_index: 3,
            replacing_vertex_index: 4,
        }],
    };

    let (remapped_vertices, remapped_indices, shape_targets) =
        remap_mesh_vertices_with_shapes(&vertices, &[0, 1, 2, 0, 2, 3], 0, &[target])
            .expect("valid shape remap");

    assert_ne!(remapped_indices[0], remapped_indices[3]);
    assert_eq!(
        remapped_vertices[remapped_indices[0] as usize].position[0],
        0.0
    );
    assert_eq!(
        remapped_vertices[remapped_indices[3] as usize].position[0],
        0.0
    );
    assert_eq!(shape_targets.len(), 1);
    assert_eq!(shape_targets[0].vertex_deltas.len(), 1);
    assert_eq!(
        shape_targets[0].vertex_deltas[0].vertex_index,
        remapped_indices[3]
    );
    assert_eq!(shape_targets[0].vertex_deltas[0].position, [10.0, 0.0, 0.0]);
}

#[test]
fn remap_mesh_vertices_keeps_winding_when_normals_match() {
    let vertices = vec![
        test_vertex_at([0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        test_vertex_at([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
        test_vertex_at([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
    ];

    let (_, remapped_indices) =
        remap_mesh_vertices(&vertices, &[0, 1, 2]).expect("valid remap");

    assert_eq!(remapped_indices, vec![0, 1, 2]);
}

#[test]
fn remap_mesh_vertices_preserves_winding_when_normals_are_opposed() {
    let vertices = vec![
        test_vertex_at([0.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        test_vertex_at([1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
        test_vertex_at([0.0, 1.0, 0.0], [0.0, 0.0, -1.0]),
    ];

    let (_, remapped_indices) =
        remap_mesh_vertices(&vertices, &[0, 1, 2]).expect("valid remap");

    assert_eq!(remapped_indices, vec![0, 1, 2]);
}

#[test]
fn remap_mesh_vertices_rejects_partial_triangles() {
    let vertices = vec![test_vertex(0.0), test_vertex(1.0), test_vertex(2.0)];

    assert!(remap_mesh_vertices(&vertices, &[0, 1]).is_none());
}

fn test_texture(path: &str, kind: ModelTextureKind) -> ModelTexture {
    test_texture_with_alpha(path, kind, 255)
}

fn test_texture_with_alpha(
    path: &str,
    kind: ModelTextureKind,
    alpha: u8,
) -> ModelTexture {
    ModelTexture {
        path: path.to_string(),
        kind,
        cube_mips: Vec::new(),
        texel_layout: ModelTextureTexelLayout::Standard,
        width: 1,
        height: 1,
        array_size: 1,
        array_layer_height: 1,
        rgba: vec![255, 255, 255, alpha],
        rgba_f32: None,
        bc: None,
    }
}

fn test_submesh_range(
    index: usize,
    index_offset: usize,
    index_count: usize,
) -> (usize, ModelSubmeshInfo, usize, usize) {
    (index, test_submesh_info(index), index_offset, index_count)
}

fn test_submesh_info(index: usize) -> ModelSubmeshInfo {
    let mask = 1_u32 << index;
    ModelSubmeshInfo {
        index,
        table_index: index + 10,
        imc_attribute_mask: None,
        attribute_index_mask: mask,
        attribute_index_mask_hex: format!("0x{mask:08x}"),
        attribute_names: vec![format!("attr_{index}")],
        bone_start_index: index as u16,
        bone_count: 1,
    }
}

fn test_dawntrail_color_table_row() -> DawntrailColorTableRow {
    DawntrailColorTableRow {
        diffuse_color: [0.1, 0.2, 0.3],
        unknown1: 0.31,
        specular_color: [0.4, 0.5, 0.6],
        unknown2: 0.62,
        emissive_color: [0.7, 0.8, 0.9],
        unknown3: 0.0,
        sheen_rate: 0.11,
        sheen_tint: 0.22,
        sheen_aperture: 0.33,
        unknown4: 0.0,
        roughness: 0.44,
        unknown5: 0.0,
        metalness: 0.55,
        anisotropy: 0.66,
        unknown6: 0.0,
        sphere_mask: 0.77,
        unknown7: 0.0,
        unknown8: 0.0,
        shader_index: 3,
        tile_set: 0x3400,
        tile_alpha: 0.88,
        sphere_index: 0x4000,
        material_repeat: [1.25, 1.5],
        material_skew: [0.25, 0.5],
    }
}

fn test_legacy_color_table_row() -> LegacyColorTableRow {
    LegacyColorTableRow {
        diffuse_color: [0.1, 0.2, 0.3],
        specular_strength: 0.62,
        specular_color: [0.4, 0.5, 0.6],
        gloss_strength: 0.31,
        emissive_color: [0.7, 0.8, 0.9],
        tile_set: 0x3400, // binary16 0.25 -> tile index 16.0 (* 64)
        material_repeat_x: 1.25,
        material_skew: [0.25, 0.5],
        material_repeat_y: 1.5,
    }
}

fn test_vertex(x: f32) -> ModelVertex {
    ModelVertex {
        position: [x, 0.0, 0.0],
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

fn test_vertex_at(position: [f32; 3], normal: [f32; 3]) -> ModelVertex {
    let mut vertex = test_vertex(position[0]);
    vertex.position = position;
    vertex.normal = normal;
    vertex
}

fn test_mtrl_with_constant(id: u32, values: &[f32], data_set_size: u16) -> Vec<u8> {
    let value_size = (values.len() * 4) as u16;
    let mut bytes = vec![0; 16];
    bytes[6..8].copy_from_slice(&data_set_size.to_le_bytes());
    bytes.extend(std::iter::repeat_n(0xAA, data_set_size as usize));
    bytes.extend_from_slice(&value_size.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&value_size.to_le_bytes());
    for value in values {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes
}

fn test_mtrl_with_low_level_fields() -> Vec<u8> {
    let mut strings = Vec::new();
    let texture_offset = strings.len() as u16;
    strings.extend_from_slice(b"texture/base.tex\0");
    let shader_package_name_offset = strings.len() as u16;
    strings.extend_from_slice(b"character.shpk\0");
    let uv_name_offset = strings.len() as u16;
    strings.extend_from_slice(b"uv0\0");
    let color_name_offset = strings.len() as u16;
    strings.extend_from_slice(b"color0\0");

    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x0103_0000_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&3_u16.to_le_bytes());
    bytes.extend_from_slice(&(strings.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&shader_package_name_offset.to_le_bytes());
    bytes.push(1);
    bytes.push(1);
    bytes.push(1);
    bytes.push(2);

    let packed_texture_offset = u32::from(texture_offset) | (0x00f0_u32 << 16);
    bytes.extend_from_slice(&packed_texture_offset.to_le_bytes());
    bytes.extend_from_slice(&uv_name_offset.to_le_bytes());
    bytes.push(2);
    bytes.push(3);
    bytes.extend_from_slice(&color_name_offset.to_le_bytes());
    bytes.push(4);
    bytes.push(5);
    bytes.extend_from_slice(&strings);
    bytes.extend_from_slice(&[0x30, 0x05]);
    bytes.extend_from_slice(&[0xAA, 0xBB, 0xCC]);

    bytes.extend_from_slice(&8_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&0x11_u32.to_le_bytes());
    bytes.extend_from_slice(&0xAAAA_0001_u32.to_le_bytes());
    bytes.extend_from_slice(&0xBBBB_0002_u32.to_le_bytes());
    bytes.extend_from_slice(&G_ALPHA_THRESHOLD.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&4_u16.to_le_bytes());
    bytes.extend_from_slice(&icexiv_data::shpk::name_id(("g_SamplerNormal").as_bytes()).to_le_bytes());
    bytes.extend_from_slice(&0x1234_5678_u32.to_le_bytes());
    bytes.push(0);
    bytes.extend_from_slice(&[0; 3]);
    bytes.extend_from_slice(&0.25_f32.to_le_bytes());
    bytes.extend_from_slice(&0.5_f32.to_le_bytes());

    let file_size = bytes.len() as u16;
    bytes[4..6].copy_from_slice(&file_size.to_le_bytes());
    bytes
}

fn test_mtrl_with_duplicate_texture_offsets() -> Vec<u8> {
    let mut strings = Vec::new();
    let dummy_offset = strings.len() as u16;
    strings.extend_from_slice(b"dummy.tex\0");
    let index_offset = strings.len() as u16;
    strings.extend_from_slice(
        b"chara/weapon/w2651/obj/body/b0059/texture/v01_w2651b0059_id.tex\0",
    );
    let uv_name_offset = strings.len() as u16;
    strings.extend_from_slice(b"map1\0");
    let color_name_offset = strings.len() as u16;
    strings.extend_from_slice(b"colorSet1\0");
    let shader_package_name_offset = strings.len() as u16;
    strings.extend_from_slice(b"characterlegacy.shpk\0");

    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x0103_0000_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&(strings.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&shader_package_name_offset.to_le_bytes());
    bytes.push(3);
    bytes.push(1);
    bytes.push(1);
    bytes.push(0);

    for texture_offset in [dummy_offset, dummy_offset, index_offset] {
        bytes.extend_from_slice(&u32::from(texture_offset).to_le_bytes());
    }
    bytes.extend_from_slice(&uv_name_offset.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&color_name_offset.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&strings);

    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&3_u16.to_le_bytes());
    bytes.extend_from_slice(&0x0d_u32.to_le_bytes());
    for (sampler, texture_index) in [
        ("g_SamplerNormal", 0_u8),
        ("g_SamplerMask", 1_u8),
        ("g_SamplerIndex", 2_u8),
    ] {
        bytes.extend_from_slice(&icexiv_data::shpk::name_id((sampler).as_bytes()).to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.push(texture_index);
        bytes.extend_from_slice(&[0; 3]);
    }

    let file_size = bytes.len() as u16;
    bytes[4..6].copy_from_slice(&file_size.to_le_bytes());
    bytes
}

#[derive(Clone)]
struct TestShaderPackageResource {
    path: String,
    bytes: Vec<u8>,
}

impl crate::assets::resource::Resource for TestShaderPackageResource {
    fn read(&mut self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
        (path == self.path)
            .then(|| self.bytes.clone())
            .ok_or_else(|| crate::assets::resource::ResourceError::FileNotFound {
                path: path.to_owned(),
            })
    }

    fn exists(&mut self, path: &str) -> bool {
        path == self.path
    }
}

fn test_shpk_with_material_defaults(parameters: &[(u32, &[f32])]) -> Vec<u8> {
    test_shpk_with_semantics(parameters, &[], &[], &[])
}

fn test_shpk_with_semantics(
    parameters: &[(u32, &[f32])],
    material_keys: &[(u32, u32)],
    system_keys: &[(u32, u32)],
    scene_keys: &[(u32, u32)],
) -> Vec<u8> {
    test_shpk_with_semantics_for_platform(
        parameters,
        material_keys,
        system_keys,
        scene_keys,
        crate::assets::resource::Platform::Win32,
    )
}

fn test_shpk_with_semantics_for_platform(
    parameters: &[(u32, &[f32])],
    material_keys: &[(u32, u32)],
    system_keys: &[(u32, u32)],
    scene_keys: &[(u32, u32)],
    platform: crate::assets::resource::Platform,
) -> Vec<u8> {
    let defaults_size = parameters
        .iter()
        .map(|(_, values)| values.len() * 4)
        .sum::<usize>() as u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"ShPk");
    bytes.extend_from_slice(&test_shpk_u32(0x0D01, platform));
    bytes.extend_from_slice(b"DX11");
    for value in [0, 0, 0, 0, 0, defaults_size] {
        bytes.extend_from_slice(&test_shpk_u32(value, platform));
    }
    bytes.extend_from_slice(&test_shpk_u16(parameters.len() as u16, platform));
    bytes.extend_from_slice(&test_shpk_u16(1, platform));
    bytes.extend_from_slice(&test_shpk_u32(0, platform));
    bytes.extend_from_slice(&test_shpk_u16(0, platform));
    bytes.extend_from_slice(&test_shpk_u16(0, platform));
    bytes.extend_from_slice(&test_shpk_u32(0, platform));
    bytes.extend_from_slice(&test_shpk_u32(system_keys.len() as u32, platform));
    bytes.extend_from_slice(&test_shpk_u32(scene_keys.len() as u32, platform));
    bytes.extend_from_slice(&test_shpk_u32(material_keys.len() as u32, platform));
    bytes.extend_from_slice(&test_shpk_u32(0, platform));
    bytes.extend_from_slice(&test_shpk_u32(0, platform));
    // 0x0D01 adds hull/domain/geometry shader counts (12 bytes -> 84-byte header).
    bytes.extend_from_slice(&test_shpk_u32(0, platform));
    bytes.extend_from_slice(&test_shpk_u32(0, platform));
    bytes.extend_from_slice(&test_shpk_u32(0, platform));

    let mut byte_offset = 0_u16;
    for (id, values) in parameters {
        let byte_size = (values.len() * 4) as u16;
        bytes.extend_from_slice(&test_shpk_u32(*id, platform));
        bytes.extend_from_slice(&test_shpk_u16(byte_offset, platform));
        bytes.extend_from_slice(&test_shpk_u16(byte_size, platform));
        byte_offset += byte_size;
    }

    for (_, values) in parameters {
        for value in *values {
            bytes.extend_from_slice(&test_shpk_u32(value.to_bits(), platform));
        }
    }

    for (id, default_value) in system_keys.iter().chain(scene_keys).chain(material_keys) {
        bytes.extend_from_slice(&test_shpk_u32(*id, platform));
        bytes.extend_from_slice(&test_shpk_u32(*default_value, platform));
    }
    bytes.extend_from_slice(&test_shpk_u32(0, platform));
    bytes.extend_from_slice(&test_shpk_u32(0, platform));

    let total_len = bytes.len() as u32;
    bytes[12..16].copy_from_slice(&test_shpk_u32(total_len, platform));
    bytes[16..20].copy_from_slice(&test_shpk_u32(total_len, platform));
    bytes[20..24].copy_from_slice(&test_shpk_u32(total_len, platform));
    bytes
}

fn test_shpk_without_material_defaults(parameters: &[(u32, u16)]) -> Vec<u8> {
    let defaults = parameters
        .iter()
        .map(|(_, byte_size)| vec![0.0; usize::from(*byte_size) / 4])
        .collect::<Vec<_>>();
    let parameter_values = parameters
        .iter()
        .zip(&defaults)
        .map(|((id, _), values)| (*id, values.as_slice()))
        .collect::<Vec<_>>();
    let mut bytes = test_shpk_with_semantics(&parameter_values, &[], &[], &[]);
    let defaults_offset = 84 + parameters.len() * 8;
    let defaults_size = parameters
        .iter()
        .map(|(_, byte_size)| usize::from(*byte_size))
        .sum::<usize>();
    bytes.drain(defaults_offset..defaults_offset + defaults_size);
    bytes[38..40].copy_from_slice(&0_u16.to_le_bytes());
    let total_len = bytes.len() as u32;
    bytes[12..16].copy_from_slice(&total_len.to_le_bytes());
    bytes[16..20].copy_from_slice(&total_len.to_le_bytes());
    bytes[20..24].copy_from_slice(&total_len.to_le_bytes());
    bytes
}

fn test_shpk_u16(value: u16, platform: crate::assets::resource::Platform) -> [u8; 2] {
    match platform {
        crate::assets::resource::Platform::PS3 => value.to_be_bytes(),
        _ => value.to_le_bytes(),
    }
}

fn test_shpk_u32(value: u32, platform: crate::assets::resource::Platform) -> [u8; 4] {
    match platform {
        crate::assets::resource::Platform::PS3 => value.to_be_bytes(),
        _ => value.to_le_bytes(),
    }
}

#[test]
fn exact_model_batches_material_slots_and_their_texture_and_shader_dependencies() {
    use crate::assets::resource::{AssetRequest, AssetResponse, ResourceError, Result};
    use std::cell::RefCell;
    struct Backend {
        files: HashMap<String, Vec<u8>>,
        batches: RefCell<Vec<Vec<String>>>,
    }
    impl AsyncResource for Backend {
        async fn read(&self, path: &str) -> Result<Vec<u8>> {
            self.files
                .get(path)
                .cloned()
                .ok_or_else(|| ResourceError::FileNotFound { path: path.into() })
        }
        async fn read_batch(&self, requests: &[AssetRequest]) -> Vec<Result<AssetResponse>> {
            self.batches
                .borrow_mut()
                .push(requests.iter().map(|r| r.path.clone()).collect());
            requests
                .iter()
                .map(|r| {
                    Ok(match self.files.get(&r.path) {
                        Some(bytes) => AssetResponse::Found(bytes.clone()),
                        None => AssetResponse::NotFound,
                    })
                })
                .collect()
        }
    }
    let path = "chara/test/model/test.mdl";
    let mdl = crate::assets::mdl_geometry::tests::fixture_mdl_with_normal_and_glass_mesh();
    let slots: HashMap<_, _> = meshes_from_mdl_bytes(path, &mdl)
        .unwrap()
        .into_iter()
        .map(|m| {
            (
                m.material_name,
                format!("chara/test/material/slot{}.mtrl", m.material_index),
            )
        })
        .collect();
    assert_eq!(slots.len(), 2);
    let mut files = HashMap::from([(path.into(), mdl)]);
    let mut material_paths = slots.values().collect::<Vec<_>>();
    material_paths.sort();
    for (path, name) in material_paths.into_iter().zip([b"body.tex", b"gear.tex"]) {
        let mut bytes = test_mtrl_with_low_level_fields();
        let offset = bytes.windows(8).position(|s| s == b"base.tex").unwrap();
        bytes[offset..offset + 8].copy_from_slice(name);
        files.insert(path.clone(), bytes);
    }
    let backend = Backend {
        files,
        batches: Default::default(),
    };
    let model = futures_executor::block_on(load_exact_model_from_async_resource(
        &backend,
        path.into(),
        slots.clone(),
        1,
    ))
    .unwrap();
    assert_eq!(model.materials.len(), 2);
    let batches = backend.batches.borrow();
    assert!(
        batches
            .iter()
            .any(|batch| batch.len() == 2 && slots.values().all(|s| batch.contains(s)))
    );
    assert!(
        batches.iter().any(|batch| {
            ["body.tex", "gear.tex", "shader/sm5/shpk/character.shpk"]
                .iter()
                .all(|name| batch.iter().any(|path| path.ends_with(name)))
        }),
        "per-MDL texture and shader batch missing: {batches:?}"
    );
}

/// Provide both v0001 and the selected material so a guessed directory
/// produces a valid but observably wrong load.
fn add_imc_model(files: &mut HashMap<String, Vec<u8>>, path: &str, material: u8) {
    let root = path.split_once("/model/").unwrap().0;
    files.insert(
        path.to_owned(),
        crate::assets::mdl_geometry::tests::fixture_mdl_with_normal_and_glass_mesh(),
    );
    for version in [1, material] {
        for name in ["mt_normal.mtrl", "mt_glass.mtrl"] {
            files.insert(
                format!("{root}/material/v{version:04}/{name}"),
                test_mtrl_with_low_level_fields(),
            );
        }
    }
}

#[test]
fn weapon_components_use_their_own_subset_of_the_shared_imc() {
    let mut files = HashMap::new();
    add_imc_model(
        &mut files,
        "chara/weapon/w0337/obj/body/b0001/model/w0337b0001.mdl",
        3,
    );
    add_imc_model(
        &mut files,
        "chara/weapon/w0387/obj/body/b0001/model/w0387b0001.mdl",
        7,
    );
    files.insert(
        crate::assets::weapon_body_imc_path(337, 1),
        vec![
            2, 0, 1, 0, 1, 0, 0, 0, 0, 0, 3, 0, 1, 252, 0, 0, 7, 0, 0, 252, 0, 0,
        ],
    );
    let loaded = load_weapon_model_from_resource_request(
        &mut crate::assets::MemoryResource::new(files),
        &ModelLoadRequest {
            item_id: 1,
            item_name: String::new(),
            model_main: 337 | (1 << 16) | (1 << 32),
            model_sub: 387 | (1 << 16) | (2 << 32),
            stain_ids: [0; 2],
        },
    )
    .unwrap();
    let prepared = crate::assets::model::prepare_model_for_render(&loaded);
    assert_eq!(loaded.meshes.len(), 4);
    for (mesh, draw) in loaded.meshes.iter().zip(prepared.meshes) {
        let main = mesh.path.contains("/w0337/");
        let dir = if main { "/v0003/" } else { "/v0007/" };
        assert!(
            loaded.materials[mesh.material_slot]
                .path
                .as_ref()
                .unwrap()
                .contains(dir)
        );
        assert_eq!(draw.visibility.submesh_attributes_visible, main);
    }
}

#[test]
fn mount_uses_default_subset_and_equipment_uses_the_requested_slot() {
    use super::chara::{CharaModelLoadRequest, load_chara_model_from_resource};
    use crate::assets::chara::models::{CharaModelKind, CharaModelType, PackedCharaModelId};
    let mut files = HashMap::new();
    add_imc_model(
        &mut files,
        "chara/monster/m0168/obj/body/b0001/model/m0168b0001.mdl",
        7,
    );
    files.insert(
        "chara/monster/m0168/obj/body/b0001/b0001.imc".into(),
        vec![1, 0, 1, 0, 7, 0, 1, 252, 0, 0, 5, 0, 0, 252, 0, 0],
    );
    add_imc_model(
        &mut files,
        "chara/equipment/e0160/model/c0101e0160_top.mdl",
        3,
    );
    let mut equipment = vec![1, 0, 31, 0];
    equipment.extend([0; 30]);
    for slot in 0..5 {
        equipment.extend(if slot == 1 {
            [3, 0, 1, 252, 0, 0]
        } else {
            [1, 0, 0, 0, 0, 0]
        });
    }
    files.insert("chara/equipment/e0160/e0160.imc".into(), equipment);
    let mut resource = crate::assets::MemoryResource::new(files);
    let mount = load_chara_model_from_resource(
        &mut resource,
        &CharaModelLoadRequest {
            item_id: 2,
            item_name: String::new(),
            kind: CharaModelKind::Mount,
            model: PackedCharaModelId {
                model_id: 168,
                base_id: 1,
                variant_id: 0,
                chara_type: CharaModelType::Monster,
            },
        },
    )
    .unwrap();
    let gear = super::equipment::load_equipment_model_from_resource(
        &mut resource,
        &EquipmentModelLoadRequest {
            item_id: 3,
            item_name: String::new(),
            model_main: 160 | (1 << 16),
            model_sub: 0,
            equip_slot_category: 4,
            race_id: 101,
            stain_ids: [0; 2],
        },
    )
    .unwrap();
    for (model, version) in [(mount, "/v0007/"), (gear, "/v0003/")] {
        assert_eq!(model.meshes.len(), 2);
        for mesh in model.meshes {
            assert!(
                model.materials[mesh.material_slot]
                    .path
                    .as_ref()
                    .unwrap()
                    .contains(version)
            );
            assert_eq!(mesh.submesh.unwrap().imc_attribute_mask, Some(1));
        }
    }
}

#[test]
fn character_scroll_variant_and_slot_constants_parse_all_dxbc_values() {
    let mut semantics = ComposedMaterialSemantics::default();
    assert_eq!(
        composed_material_character_scroll_slot0(&semantics),
        [1.0, 1.0, 0.0, 0.0]
    );
    assert_eq!(
        composed_material_character_scroll_slot1(&semantics),
        [1.0, 1.0, 0.0, 0.0]
    );

    for (raw, expected) in [
        (
            CHARACTER_SCROLL_VARIANT_69EB4AE0,
            MaterialCharacterScrollVariant::Value69eb4ae0,
        ),
        (
            CHARACTER_SCROLL_VARIANT_D21B9BED,
            MaterialCharacterScrollVariant::ValueD21b9bed,
        ),
        (
            CHARACTER_SCROLL_VARIANT_9A8A46F5,
            MaterialCharacterScrollVariant::Value9a8a46f5,
        ),
    ] {
        semantics.material_keys.insert(
            CHARACTER_SCROLL_VARIANT,
            ResolvedMaterialValue {
                value: raw,
                source: "material",
            },
        );
        assert_eq!(
            composed_material_character_scroll_variant(&semantics),
            (expected, Some(raw))
        );
    }

    for (id, value) in [
        (G_CHARACTER_SCROLL_SCALE_U0, 2.5_f32),
        (G_CHARACTER_SCROLL_SCALE_V0, 1.5),
        (G_CHARACTER_SCROLL_SPEED_U0, 0.25),
        (G_CHARACTER_SCROLL_SPEED_V0, -0.5),
        (G_CHARACTER_SCROLL_SCALE_U1, 3.0),
        (G_CHARACTER_SCROLL_SCALE_V1, 4.0),
        (G_CHARACTER_SCROLL_SPEED_U1, -0.1),
        (G_CHARACTER_SCROLL_SPEED_V1, 0.2),
    ] {
        semantics.material_constants.insert(
            id,
            ResolvedMaterialValue {
                value: vec![value],
                source: "material",
            },
        );
    }
    assert_eq!(
        composed_material_character_scroll_slot0(&semantics),
        [2.5, 1.5, 0.25, -0.5]
    );
    assert_eq!(
        composed_material_character_scroll_slot1(&semantics),
        [3.0, 4.0, -0.1, 0.2]
    );
    assert_eq!(
        classify_sampler_logical_role_name("g_SamplerCatchlight"),
        Some(MaterialSamplerLogicalRole::Catchlight)
    );
    assert_eq!(
        icexiv_data::shpk::name_id(b"g_SamplerCatchlight"),
        0xFEA0_F3D2
    );
}

#[test]
fn character_reflection_does_not_apply_spurious_alpha_threshold_cutout() {
    let textures = ModelTextureSet::default();
    assert_eq!(
        model_material_alpha_mode("characterreflection.shpk", 0, &textures, false, Some(0.5)),
        MaterialAlphaMode::Opaque
    );
    assert_eq!(
        model_material_alpha_mode("character.shpk", 0, &textures, false, Some(0.5)),
        MaterialAlphaMode::Mask
    );
}

#[test]
fn dawntrail_color_table_rows_preserve_scroll_slot_and_signed_mask() {
    let row_a = DawntrailColorTableRow {
        diffuse_color: [1.0, 1.0, 1.0],
        unknown1: 1.0,
        specular_color: [1.0, 1.0, 1.0],
        unknown2: 1.0,
        emissive_color: [0.5, 0.25, 1.0],
        unknown3: 0.0,
        sheen_rate: 0.0,
        sheen_tint: 0.0,
        sheen_aperture: 0.0,
        unknown4: 0.0,
        roughness: 0.5,
        unknown5: 0.0,
        metalness: 0.0,
        anisotropy: 0.0,
        unknown6: 0.0,
        sphere_mask: 0.8,
        unknown7: 0.0,
        unknown8: 1.0,
        shader_index: 0,
        tile_set: 0,
        tile_alpha: 1.0,
        sphere_index: half::f16::from_f32(29.0).to_bits(),
        material_repeat: [1.0, 0.0],
        material_skew: [0.0, 1.0],
    };
    let mut row_b = row_a.clone();
    row_b.sphere_mask = -0.6;
    row_b.unknown8 = 2.0;
    let rows = model_color_table_rows(&ParsedColorTable::DawntrailColorTable(
        DawntrailColorTableData {
            rows: vec![row_a.clone(), row_b],
        },
    ))
    .expect("dawntrail rows");
    assert_eq!(rows[0].scroll_slot, 1.0);
    assert_eq!(rows[1].scroll_slot, 2.0);
    assert_eq!(rows[0].scroll_slot, 1.);
    assert_eq!(rows[1].scroll_slot, 2.);
    assert!((rows[1].sphere_mask + 0.6).abs() < 1e-6);
}

fn test_rgba_tex_2d(pixels_rgba: &[[u8; 4]]) -> Vec<u8> {
    let width = pixels_rgba.len() as u16;
    let mut bytes = vec![0u8; 80];
    bytes[..4].copy_from_slice(&0x0080_0000_u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&0x1450_u32.to_le_bytes());
    bytes[8..10].copy_from_slice(&width.to_le_bytes());
    bytes[10..12].copy_from_slice(&1_u16.to_le_bytes());
    bytes[12..14].copy_from_slice(&1_u16.to_le_bytes());
    bytes[14] = 1;
    bytes[28..32].copy_from_slice(&80_u32.to_le_bytes());
    for &[r, g, b, a] in pixels_rgba {
        bytes.extend_from_slice(&[b, g, r, a]);
    }
    bytes
}

fn test_dawntrail_color_table_mtrl(row6_emissive: [f32; 3], include_index: bool) -> Vec<u8> {
    let mut strings = Vec::new();
    let mut push_str = |s: &str| -> u16 {
        let off = strings.len() as u16;
        strings.extend_from_slice(s.as_bytes());
        strings.push(0);
        off
    };
    let mask_off = push_str("chara/weapon/w1703/obj/body/b0001/texture/v01_w1703b0001_mask.tex");
    let index_off = include_index
        .then(|| push_str("chara/weapon/w1703/obj/body/b0001/texture/v01_w1703b0001_id.tex"));
    let uv_off = push_str("map1");
    let color_off = push_str("colorSet1");
    let shader_off = push_str("character.shpk");

    let mut dataset = Vec::with_capacity(32 * 64 + 32 * 4);
    for row in 0..32usize {
        let mut lanes = [0.0_f32; 32];
        lanes[0..3].copy_from_slice(&[1.0, 1.0, 1.0]);
        lanes[4..7].copy_from_slice(&[1.0, 1.0, 1.0]);
        lanes[16] = 0.5;
        lanes[28] = 1.0;
        lanes[31] = 1.0;
        if row == 6 {
            lanes[0..3].copy_from_slice(&[0.288, 1.0, 0.081]);
            lanes[8..11].copy_from_slice(&row6_emissive);
        }
        for lane in lanes {
            dataset.extend_from_slice(&half::f16::from_f32(lane).to_bits().to_le_bytes());
        }
    }
    for row in 0..32usize {
        let raw: u32 = if row == 20 {
            // Enable diffuse dye flag (bit 0) with template 42 on channel 0.
            0x0001 | (42_u32 << 16)
        } else {
            0
        };
        dataset.extend_from_slice(&raw.to_le_bytes());
    }

    let texture_offsets: Vec<u16> = match index_off {
        Some(idx) => vec![mask_off, idx],
        None => vec![mask_off],
    };
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&0x0103_0000_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes()); // file_size patched below
    bytes.extend_from_slice(&(dataset.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&(strings.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&shader_off.to_le_bytes());
    bytes.push(texture_offsets.len() as u8);
    bytes.push(1); // uv_set_count
    bytes.push(1); // color_set_count
    bytes.push(4); // additional_data_size

    for off in &texture_offsets {
        bytes.extend_from_slice(&u32::from(*off).to_le_bytes());
    }
    bytes.extend_from_slice(&uv_off.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&color_off.to_le_bytes());
    bytes.extend_from_slice(&[0, 0]);
    bytes.extend_from_slice(&strings);

    // Additional data: bit 2 = color table, bit 3 = dye table, width=3 (32 lanes), rows=5 (32 rows).
    let flags: u32 = 0x04 | 0x08 | (3 << 4) | (5 << 8);
    bytes.extend_from_slice(&flags.to_le_bytes());
    bytes.extend_from_slice(&dataset);

    let samplers: Vec<(u32, u8)> = if include_index {
        vec![
            (icexiv_data::shpk::name_id(b"g_SamplerMask"), 0),
            (icexiv_data::shpk::name_id(b"g_SamplerIndex"), 1),
        ]
    } else {
        vec![(icexiv_data::shpk::name_id(b"g_SamplerMask"), 0)]
    };
    bytes.extend_from_slice(&0_u16.to_le_bytes()); // constant buffer value size
    bytes.extend_from_slice(&0_u16.to_le_bytes()); // key_count
    bytes.extend_from_slice(&0_u16.to_le_bytes()); // constant_count
    bytes.extend_from_slice(&(samplers.len() as u16).to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes()); // shader_flags
    for (usage, tex_index) in samplers {
        bytes.extend_from_slice(&usage.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.push(tex_index);
        bytes.extend_from_slice(&[0; 3]);
    }

    let file_size = bytes.len() as u16;
    bytes[4..6].copy_from_slice(&file_size.to_le_bytes());
    bytes
}

#[test]
fn unused_color_table_emissive_row_does_not_leak_into_flat_fallback_on_load_or_restain() {
    let mtrl_path = "chara/weapon/w1703/obj/body/b0001/material/v0001/mt_w1703b0001_a.mtrl";
    let mask_path = "chara/weapon/w1703/obj/body/b0001/texture/v01_w1703b0001_mask.tex";
    let index_path = "chara/weapon/w1703/obj/body/b0001/texture/v01_w1703b0001_id.tex";
    let mdl_path = "chara/weapon/w1703/obj/body/b0001/model/w1703b0001.mdl";

    let mdl = crate::assets::mdl_geometry::tests::fixture_mdl_with_normal_and_glass_mesh();
    let slots: HashMap<_, _> = meshes_from_mdl_bytes(mdl_path, &mdl)
        .unwrap()
        .into_iter()
        .map(|m| (m.material_name, mtrl_path.to_string()))
        .collect();
    let row6_green = [0.167, 0.893, 0.014];
    let mask_tex = test_rgba_tex_2d(&[[128, 128, 0, 255]]);
    // Only pairs 10-15 (R in {170, 187, 204, 221, 238, 255}), all with emissive = 0.
    let unused_id_tex = test_rgba_tex_2d(&[
        [170, 255, 0, 255],
        [187, 255, 0, 255],
        [204, 255, 0, 255],
        [221, 255, 0, 255],
        [238, 255, 0, 255],
        [255, 255, 0, 255],
    ]);
    let files = HashMap::from([
        (mdl_path.to_string(), mdl.clone()),
        (
            mtrl_path.to_string(),
            test_dawntrail_color_table_mtrl(row6_green, true),
        ),
        (mask_path.to_string(), mask_tex.clone()),
        (index_path.to_string(), unused_id_tex),
    ]);
    let resource = crate::assets::resource::SyncResource::new(
        crate::assets::MemoryResource::new(files),
    );
    let loaded = futures_executor::block_on(load_exact_model_from_async_resource(
        &resource,
        mdl_path.to_string(),
        slots.clone(),
        1,
    ))
    .expect("load synthetic color table model");

    let material = &loaded.materials[0];
    let rows = material.active_color_table().expect("active 32-row table");
    assert_eq!(rows.len(), 32);
    assert!(material.mask_texture.is_some());
    assert!(material.emissive_texture.is_none());
    assert!(
        !material
            .color_table_coverage
            .expect("coverage")
            .emits(rows),
        "unused Row 6 must not be marked as referenced by _id.tex"
    );
    assert_eq!(
        material.emissive_color,
        [0.0, 0.0, 0.0],
        "indexed ColorTable material must not synthesize a flat fallback emissive"
    );
    assert!(
        material.has_emission_map(),
        "indexed ColorTable material must sample per-pixel ColorTable emissive and disable fallback"
    );

    // Dynamic restaining (both neutral and stained) must keep flat fallback emissive at zero.
    let templates = StainingTemplates::from_load_results(
        Err("not needed".to_string()),
        Ok(legacy_staining_fixture(42, [0.2, 0.4, 0.8])),
    );
    for stain_ids in [[0, 0], [1, 0]] {
        let restained = apply_model_stains(&loaded, stain_ids, &templates);
        let mat = &restained.materials[0];
        assert_eq!(
            mat.emissive_color,
            [0.0, 0.0, 0.0],
            "restain_materials_with_templates({stain_ids:?}) must not leak unused Row 6 emissive"
        );
        assert!(mat.has_emission_map());
    }

    // When _id.tex genuinely references pair 3 (Row 6, R = 51, G = 255), per-pixel emission stays intact.
    let emitting_id_tex = test_rgba_tex_2d(&[[51, 255, 0, 255], [255, 255, 0, 255]]);
    let emitting_files = HashMap::from([
        (mdl_path.to_string(), mdl.clone()),
        (
            mtrl_path.to_string(),
            test_dawntrail_color_table_mtrl(row6_green, true),
        ),
        (mask_path.to_string(), mask_tex.clone()),
        (index_path.to_string(), emitting_id_tex),
    ]);
    let emitting_res = crate::assets::resource::SyncResource::new(
        crate::assets::MemoryResource::new(emitting_files),
    );
    let emitting_loaded = futures_executor::block_on(load_exact_model_from_async_resource(
        &emitting_res,
        mdl_path.to_string(),
        slots.clone(),
        1,
    ))
    .expect("load emitting color table model");
    let emitting_mat = &emitting_loaded.materials[0];
    let emitting_rows = emitting_mat.active_color_table().expect("active 32-row table");
    assert!(
        emitting_mat
            .color_table_coverage
            .expect("coverage")
            .emits(emitting_rows)
    );
    assert!(emitting_mat.has_emission_map());
    assert!(emitting_rows[6].emissive[1] > 0.85);

    // Without an index texture, non-indexed fallback behavior remains unchanged.
    let unindexed_files = HashMap::from([
        (mdl_path.to_string(), mdl),
        (
            mtrl_path.to_string(),
            test_dawntrail_color_table_mtrl(row6_green, false),
        ),
        (mask_path.to_string(), mask_tex),
    ]);
    let unindexed_res = crate::assets::resource::SyncResource::new(
        crate::assets::MemoryResource::new(unindexed_files),
    );
    let unindexed_loaded = futures_executor::block_on(load_exact_model_from_async_resource(
        &unindexed_res,
        mdl_path.to_string(),
        slots,
        1,
    ))
    .expect("load unindexed model");
    let unindexed_mat = &unindexed_loaded.materials[0];
    assert!(unindexed_mat.active_color_table().is_none());
    assert!(!unindexed_mat.has_emission_map());
    assert!(unindexed_mat.emissive_color[1] > 0.2);
}

#[test]
#[ignore = "requires XIV_GAME_DIR with retail FFXIV SqPack"]
fn installed_w1703b0001_has_no_flat_emissive_fallback() {
    let game_dir = std::env::var("XIV_GAME_DIR")
        .unwrap_or_else(|_| "/home/azurice/LinuxGames/ffxiv/game".to_string());
    let mut game = crate::assets::resource::SqPackResource::from_existing(&game_dir);
    let model = load_weapon_model_from_resource_request(
        &mut game,
        &ModelLoadRequest {
            item_id: 0,
            item_name: "w1703b0001".to_string(),
            model_main: 1703 | (1 << 16) | (1 << 32),
            model_sub: 0,
            stain_ids: [0, 0],
        },
    )
    .expect("load retail w1703b0001");
    let mat = model
        .materials
        .iter()
        .find(|m| m.path.as_deref().is_some_and(|p| p.ends_with("mt_w1703b0001_a.mtrl")))
        .expect("mt_w1703b0001_a.mtrl");
    let rows = mat.active_color_table().expect("32-row active color table");
    assert_eq!(rows.len(), 32);
    assert!(rows[6].emissive[1] > 0.85, "Row 6 bright green emissive");
    assert!(
        !mat.color_table_coverage.expect("coverage").emits(rows),
        "no _id.tex pixel references Row 6"
    );
    assert_eq!(mat.emissive_color, [0.0, 0.0, 0.0]);
    assert!(mat.has_emission_map());

    let mut template_paths = Vec::new();
    let templates = load_staining_templates_from_resource(&mut game, [1, 0], &mut template_paths);
    let restained = apply_model_stains(&model, [1, 0], &templates);
    let restained_mat = &restained.materials[0];
    assert_eq!(restained_mat.emissive_color, [0.0, 0.0, 0.0]);
    assert!(restained_mat.has_emission_map());

    // Genuinely emitting indexed ColorTable weapon (w5004b0008 v4) keeps per-pixel emission active.
    let glowing = load_weapon_model_from_resource_request(
        &mut game,
        &ModelLoadRequest {
            item_id: 0,
            item_name: "w5004b0008".to_string(),
            model_main: 5004 | (8 << 16) | (4 << 32),
            model_sub: 0,
            stain_ids: [0, 0],
        },
    )
    .expect("load retail w5004b0008 v4");
    assert!(
        glowing.materials.iter().any(|m| {
            m.emissive_texture.is_none()
                && m.has_emission_map()
                && m.active_color_table()
                    .zip(m.color_table_coverage)
                    .is_some_and(|(rows, cov)| cov.emits(rows))
        }),
        "w5004b0008 v4 must retain active indexed ColorTable emission"
    );
}
