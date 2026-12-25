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
    material.color_table_rows = Some(vec![Default::default(); 32]);
    material.index_texture = Some(8);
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
    material.index_texture = Some(4);
    material.color_table_rows = Some(vec![Default::default(); 32]);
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
fn prepared_specular_map_is_non_color() {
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

    let packed = prepare(specular_texture(
        "chara/weapon/w0101/obj/body/b0001/texture/w01b0001b_s.tex",
    ));
    assert_eq!(
        packed.texture_sampling.specular.color_space,
        PreparedTextureColorSpace::NonColor,
        "packed g_SamplerSpecularMap0 data is Non-Color"
    );
}

#[test]
fn prepared_model_reports_missing_sphere_array_for_active_mask() {
    let extra_texture = |kind| ModelTexture {
        path: "test-index.tex".to_string(),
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
    material.index_texture = Some(0);
    material.color_table_rows = Some(vec![Default::default(); 32]);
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
    let neutral = vec![extra_texture(ModelTextureKind::Index)];
    let unsupported = prepare(material.clone(), neutral.clone());
    assert!(!unsupported.sheen_lighting);
    assert!(!unsupported.sphere_lighting);
    material.color_table_rows.as_mut().unwrap()[0].sheen_rate = 1.;
    assert!(!prepare(material.clone(), neutral.clone()).sheen_lighting);
    material.color_table_rows.as_mut().unwrap()[0].sphere_mask = -0.5;
    let mut signed = neutral.clone();
    assert!(prepare(material.clone(), signed.clone()).sphere_lighting);
    let mut array = extra_texture(ModelTextureKind::SphereMapArray);
    array.array_size = 2;
    array.array_layer_height = 1;
    array.height = 2;
    array.rgba = vec![255; 8];
    signed.push(array);
    material.texture_arrays.sphere_map = Some(1);
    assert!(!prepare(material.clone(), signed).sphere_lighting);

    material.color_table_rows = None;
    material.sheen_rate = 0.25;
    material.sphere_map_index = 2.0;
    let unsupported = prepare(material, neutral);
    assert!(!unsupported.sheen_lighting);
    assert!(!unsupported.sphere_lighting);
}

#[test]
fn table_emission_requires_an_indexed_row_and_nonzero_weight() {
    for count in [16, 32] {
        let mut rows = vec![ColorTableRowColors::default(); count];
        rows[1].emissive = [1.; 3];
        rows[count - 1].emissive = [2.; 3];
        let coverage = ColorTableCoverage::from_index(count, &[0, 255, 0, 0]);
        assert!(!coverage.emits(&rows));
        let coverage = ColorTableCoverage::from_index(count, &[255, 127, 0, 0, 255, 255, 0, 0]);
        assert!(coverage.emits(&rows));
        rows[count - 1].emissive = [0.; 3];
        assert!(!coverage.emits(&rows));
    }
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
        prepared_texture_sampling_for_kind(ModelTextureKind::Index),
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

#[test]
fn flat_material_json_roundtrips_with_one_active_kind() {
    let mut material = test_material();
    material.shader_package_name = Some("crystal.shpk".into());
    material.crystal_env_blend = 0.75;
    let json = serde_json::to_value(&material).unwrap();
    assert_eq!(json["crystalEnvBlend"], 0.75);
    assert!(json.get("package").is_none());
    let mut loaded: ModelMaterial = serde_json::from_value(json).unwrap();
    assert_eq!(loaded, material);
    assert!(matches!(
        loaded.kind(),
        MaterialKind::Optical(OpticalParams::Crystal { blend: 0.75, .. })
    ));
    loaded.shader_package_name = Some("characterstockings.shpk".into());
    assert!(matches!(
        loaded.kind(),
        MaterialKind::CharacterPbr(CharacterPbrParams {
            shader: CharacterShader::Stockings,
            ..
        })
    ));
}

fn test_material() -> ModelMaterial {
    ModelMaterial {
        dynamic_material_selector: 0,
        package: crate::assets::model::MaterialPackageFields {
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
            water_deep_color: [0.3529, 0.372_549, 0.3921, 1.0],
            water_refraction_color: [0.4117, 0.4313, 0.4509, 1.0],
            water_whitecap_color: [0.4509, 0.4705, 0.4901, 0.3],
            river_whitecap: None,
            water_optics: None,
            lip_roughness_scale: 0.7,
            glass_ior: 1.0,
            glass_thickness_max: 0.01,
            toon_bands: 0,
            toon_ramp_texture: None,
            crest_texture: None,
            vertical_fog: None,
            vertex_color_emissive: false,
            bg_surface: None,
            terrain_splat: None,
            crystal_env_blend: 0.0,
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
            shader_multi_diffuse_color: [1.0, 1.0, 1.0, 1.0],
            shader_multi_emissive_color: [0.0, 0.0, 0.0, 1.0],
            outline_color: [0.0, 0.0, 0.0, 1.0],
            outline_width: 0.0,
            specular_color_mask: [1.0, 1.0, 1.0, 1.0],
            tile_mip_bias_offset: 0.0,
            vertex_movement_scale: 1.0,
            vertex_movement_max_length: 1.0,
            detail_color_uv_scale: [4.0, 4.0, 4.0, 4.0],
            detail_normal_uv_scale: [4.0, 4.0, 4.0, 4.0],
            color_uv_scale: [1.0; 4],
            normal_uv_scale: [1.0; 4],
            specular_uv_scale: [1.0; 4],
            white_eye_color: [1.0, 1.0, 1.0, 0.0],
            iris_ring_color: [0.0, 0.0, 0.0, 0.0],
            iris_ring_emissive_intensity: 0.25,
            iris_ring_uv_radius: [0.158, 0.174],
            iris_ring_uv_fade_width: [0.04, 0.02],
            iris_white_eye_skin_mod: [0.0, 0.0],
            iris_option_color_mix: 0.0,
            lightshaft_color: [1.0, 1.0, 1.0, 1.0],
            lightshaft_tex_anim: [0.0, 0.0, 0.0, 0.0],
            lightshaft_tex_u: [1.0, 0.0, 0.0, 0.0],
            lightshaft_tex_v: [0.0, 1.0, 0.0, 0.0],
            lightshaft_ray: [0.0, 0.0, 0.0, 0.0],
            lightshaft_angle_clip: 0.0,
            lightshaft_near_clip: 0.25,
            has_color_dye_table: false,
            color_dye_table: None,
            color_table_rows: None,
            staining_application: None,
            character_colors: None,
            texture_arrays: ModelMaterialTextureArrays::default(),
            color_table_coverage: None,
            stained_color_table_rows: None,
            secondary_base_color_texture: None,
            secondary_normal_texture: None,
            skin_diffuse_texture: None,
            skin_normal_texture: None,
            skin_mask_texture: None,
            material_map_texture: None,
            multi_map_texture: None,
            secondary_specular_texture: None,
            environment_texture: None,
            catchlight_texture: None,
            index_texture: None,
            water_wave_texture: None,
            water_wave1_texture: None,
            water_whitecap_texture: None,
            water_caustics_texture: None,
            wrinkle_mask_texture: None,
        },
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
        transparency: 0.0,
        alpha_aperture: 2.0,
        alpha_offset: 0.0,
        vertex_alpha_to_one: 0.0,
        shadow_alpha_threshold: 0.5,
        normal_scale: 1.0,
        shader_types: None,
        shader_type: None,
        shader_diffuse_color: [1.0, 1.0, 1.0, 1.0],
        shader_emissive_color: [0.0, 0.0, 0.0, 1.0],
        ssao_mask: 1.0,
        ambient_occlusion_mask: None,
        texture_mip_bias: 0.0,
        shadow_pos_offset: 0.0,
        uv_scroll: [0.0, 0.0, 0.0, 0.0],
        opacity: 1.0,
        render_backfaces: true,
        apply_vertex_color: false,
        fallback_color: [1.0, 1.0, 1.0],
        diffuse_color: [1.0, 1.0, 1.0],
        specular_color: [1.0, 1.0, 1.0],
        emissive_color: [0.0, 0.0, 0.0],
        roughness: 0.5,
        metalness: 0.0,
        texture_indices: Vec::new(),
        base_color_texture: None,
        normal_texture: None,
        mask_texture: None,
        specular_texture: None,
        emissive_texture: None,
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
    assert_eq!(equipment_model_race_candidates(104), [104, 101]);
    for race in [204, 504, 604, 804, 1304, 1404] {
        assert_eq!(equipment_model_race_candidates(race), [race, 104, 101]);
    }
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
    assert_eq!(
        equipment_slot_info(EQUIP_SLOT_CATEGORY_RING_LEFT),
        Some(EquipmentSlotInfo {
            abbreviation: "ril",
            is_accessory: true,
        })
    );
    assert_eq!(
        equipment_slot_info(EQUIP_SLOT_CATEGORY_FACEWEAR),
        Some(EquipmentSlotInfo {
            abbreviation: "met",
            is_accessory: false,
        })
    );
    assert!(is_facewear_equip_slot_category(EQUIP_SLOT_CATEGORY_FACEWEAR));
    assert!(!is_facewear_equip_slot_category(3));
    assert_eq!(equipment_slot_category_from_name("facewear"), Some(100));
    assert_eq!(equipment_slot_category_from_name("glasses"), Some(100));
    assert_eq!(equipment_slot_category_from_name("ril"), Some(24));
    assert_eq!(equipment_slot_category_from_name("leftRing"), Some(24));
    assert_eq!(equipment_slot_category_from_name("rir"), Some(12));
    assert_eq!(equipment_slot_category_from_name("ring"), Some(12));
    assert_eq!(equipment_slot_name(24), Some("ril"));
    assert_eq!(equipment_slot_name(100), Some("facewear"));
    // 腰带没有模型，武器槽与组合槽位不走装备路径。
    assert_eq!(equipment_slot_info(6), None);
    assert_eq!(equipment_slot_info(1), None);
    assert_eq!(equipment_slot_info(16), None);
}

#[test]
fn dual_ring_and_facewear_model_candidates_use_expected_paths() {
    let ring = PackedEquipmentModelId::from_raw(55);
    assert_eq!(
        equipment_model_candidate_paths(
            ring,
            equipment_slot_info(EQUIP_SLOT_CATEGORY_RING_RIGHT).unwrap(),
            101,
        ),
        vec!["chara/accessory/a0055/model/c0101a0055_rir.mdl".to_string()]
    );
    assert_eq!(
        equipment_model_candidate_paths(
            ring,
            equipment_slot_info(EQUIP_SLOT_CATEGORY_RING_LEFT).unwrap(),
            101,
        ),
        vec!["chara/accessory/a0055/model/c0101a0055_ril.mdl".to_string()]
    );
    let glasses = PackedEquipmentModelId::from_raw(6014);
    assert_eq!(
        equipment_model_candidate_paths(
            glasses,
            equipment_slot_info(EQUIP_SLOT_CATEGORY_FACEWEAR).unwrap(),
            101,
        ),
        vec!["chara/equipment/e6014/model/c0101e6014_met.mdl".to_string()]
    );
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
