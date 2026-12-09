use super::*;
use crate::assets::model::{
    ColorTableRowColors, MaterialAlphaMode, MaterialCharacterScrollVariant,
    MaterialDecalColorMode, MaterialLightingMode, ModelBounds, ModelData,
    ModelMaterialCharacterColors, ModelMesh, ModelTexture, ModelTextureKind,
    ModelTextureTexelLayout, ModelVertex, bake_color_table_maps,
};
use crate::render::test_support::{ModelSnapshotOptions, render_model_snapshot_with_options};

fn test_output_dir() -> std::path::PathBuf {
    std::env::temp_dir().join("icexiv-chara-subshader-gpu-tests")
}

fn quad_mesh(
    material_slot: usize,
    z: f32,
    normal: [f32; 3],
    color: [f32; 4],
) -> ModelMesh {
    let make_vertex = |pos: [f32; 3], uv: [f32; 2]| ModelVertex {
        position: pos,
        normal,
        uv0: uv,
        uv1: uv,
        uv2: [0.0, 0.0],
        uv3: [0.0, 0.0],
        texcoord2: None,
        texcoord5: None,
        bitangent: [0.0, 1.0, 0.0, 1.0],
        color,
        color1: None,
        normal1: None,
        bitangent1: None,
        flow0: None,
        flow1: None,
        blend_weights: None,
        blend_indices: None,
    };
    ModelMesh {
        lod: Default::default(),
        path: format!("synthetic_quad_{material_slot}.mdl"),
        part_index: 0,
        mesh_category: Some("normal".to_string()),
        submesh: None,
        shape_influences: Vec::new(),
        shape_targets: Vec::new(),
        material_index: material_slot as u16,
        material_slot,
        material_name: format!("mat_{material_slot}"),
        color: [1.0, 1.0, 1.0],
        bone_table: None,
        vertices: vec![
            make_vertex([-0.8, -0.8, z], [0.0, 1.0]),
            make_vertex([0.8, -0.8, z], [1.0, 1.0]),
            make_vertex([0.8, 0.8, z], [1.0, 0.0]),
            make_vertex([-0.8, 0.8, z], [0.0, 0.0]),
        ],
        indices: vec![0, 1, 2, 0, 2, 3],
    }
}

fn solid_texture(kind: ModelTextureKind, rgba: [u8; 4]) -> ModelTexture {
    ModelTexture {
        path: format!("synthetic://{kind:?}"),
        kind,
        cube_mips: Vec::new(),
        texel_layout: ModelTextureTexelLayout::Standard,
        width: 4,
        height: 4,
        array_size: 1,
        array_layer_height: 4,
        rgba: rgba.repeat(16),
        rgba_f32: None,
        bc: None,
    }
}

fn center_hdr_pixel(pixels: &[[f32; 4]], side: u32) -> [f32; 4] {
    let idx = ((side / 2) * side + (side / 2)) as usize;
    pixels[idx]
}

fn render_hdr(name: &str, model: &ModelData, yaw: f32, uv_scroll_time: f32) -> Vec<[f32; 4]> {
    let mut render_options = ModelRenderOptions::default();
    render_options.uv_scroll_time = uv_scroll_time;
    render_options.bloom = false;
    let options = ModelSnapshotOptions::new(name)
        .with_output_dir(test_output_dir())
        .with_viewport(64, 64)
        .with_camera(yaw, 0.0, 2.0, [0.0, 0.0])
        .with_render_options(render_options)
        .with_hdr_scene_capture();
    render_model_snapshot_with_options(options, model)
        .expect("render synthetic character subshader test")
        .hdr_scene_rgba
        .expect("HDR scene capture")
}

#[test]
fn gpu_character_transparency_fresnel_grazing_and_unlit_branch() {
    let mut bg_mat = fallback_material();
    bg_mat.shader_package_name = Some("character.shpk".to_string());
    bg_mat.diffuse_color = [0.95, 0.08, 0.05];

    let mut trans_mat = fallback_material();
    trans_mat.shader_package_name = Some("charactertransparency.shpk".to_string());
    trans_mat.alpha_mode = MaterialAlphaMode::Blend;
    trans_mat.diffuse_color = [0.08, 0.45, 0.95];
    trans_mat.alpha_aperture = 2.0;
    trans_mat.alpha_offset = 1.0;
    trans_mat.normal_texture = Some(0);

    // Flat normal with Blue = 64/255 (~0.25 sheer alpha).
    let normal_tex = solid_texture(ModelTextureKind::Normal, [128, 128, 64, 255]);
    let mut model = ModelData {
        bounds: ModelBounds::default(),
        materials: vec![bg_mat, trans_mat],
        textures: vec![normal_tex],
        meshes: vec![
            quad_mesh(0, -0.05, [0.0, 0.0, 1.0], [1.0; 4]),
            quad_mesh(1, 0.05, [0.0, 0.0, 1.0], [1.0; 4]),
        ],
    };

    let head_on = center_hdr_pixel(&render_hdr("trans-head-on", &model, 0.0, 0.0), 64);
    let grazing = center_hdr_pixel(&render_hdr("trans-grazing", &model, 1.15, 0.0), 64);
    assert!(
        grazing[2] / grazing[0].max(1e-4) > head_on[2] / head_on[0].max(1e-4) * 1.4,
        "grazing Fresnel must thicken sheer blue cloth over red background: head_on={head_on:?}, grazing={grazing:?}"
    );

    // Unlit transparency (ENABLE_LIGHTING=Off) uses soft ambient/fill shading, not flat raw albedo.
    model.materials[1].lighting_mode = MaterialLightingMode::Disabled;
    model.materials[1].diffuse_color = [0.9, 0.9, 0.9];
    model.materials[1].alpha_offset = 0.0;
    model.textures[0] = solid_texture(ModelTextureKind::Normal, [128, 128, 255, 255]);
    model.meshes.remove(0);
    model.meshes[0].material_slot = 1;
    let unlit_front = center_hdr_pixel(&render_hdr("trans-unlit-front", &model, 0.0, 0.0), 64);
    let unlit_grazing = center_hdr_pixel(&render_hdr("trans-unlit-grazing", &model, 1.1, 0.0), 64);
    assert!(
        unlit_front[0] > 0.15 && unlit_front[0] < 0.89,
        "unlit transparency must apply soft ambient/fill shading instead of raw flat 0.9 albedo: {unlit_front:?}"
    );
    assert!(
        unlit_front[0] > unlit_grazing[0] + 0.03,
        "unlit transparency camera-fill shading should respond to view angle: front={unlit_front:?}, grazing={unlit_grazing:?}"
    );
}

#[test]
fn gpu_character_stockings_skin_transmission_and_tile_orb_alpha() {
    let mut stock_mat = fallback_material();
    stock_mat.shader_package_name = Some("characterstockings.shpk".to_string());
    stock_mat.diffuse_color = [0.03, 0.03, 0.04];
    stock_mat.alpha_aperture = 1.5;
    stock_mat.alpha_offset = 0.75;
    stock_mat.normal_texture = Some(0);
    stock_mat.tile_index = 0.0;
    stock_mat.tile_alpha = 1.0;
    stock_mat.texture_arrays.tile_normal = Some(1);
    stock_mat.texture_arrays.tile_orb = Some(2);

    let normal_tex = solid_texture(ModelTextureKind::Normal, [128, 128, 200, 255]);
    // 2-layer TileNormalArray and TileOrbArray where layer 0 has alpha = 102/255 (~0.40 sheer weave).
    let tile_normal = ModelTexture {
        path: "synthetic://tile_normal_array".to_string(),
        kind: ModelTextureKind::TileNormalArray,
        cube_mips: Vec::new(),
        texel_layout: ModelTextureTexelLayout::Standard,
        width: 4,
        height: 8,
        array_size: 2,
        array_layer_height: 4,
        rgba: [128, 128, 255, 255].repeat(32),
        rgba_f32: None,
        bc: None,
    };
    let tile_orb = ModelTexture {
        path: "synthetic://tile_orb_array".to_string(),
        kind: ModelTextureKind::TileOrbArray,
        cube_mips: Vec::new(),
        texel_layout: ModelTextureTexelLayout::Standard,
        width: 4,
        height: 8,
        array_size: 2,
        array_layer_height: 4,
        rgba: [255, 128, 255, 102].repeat(32),
        rgba_f32: None,
        bc: None,
    };

    let mut model = ModelData {
        bounds: ModelBounds::default(),
        materials: vec![stock_mat],
        textures: vec![normal_tex, tile_normal, tile_orb],
        meshes: vec![quad_mesh(0, 0.0, [0.0, 0.0, 1.0], [1.0; 4])],
    };

    // Standalone preview uses warm-neutral fallback skin color.
    let fallback_px = center_hdr_pixel(&render_hdr("stock-fallback", &model, 0.0, 0.0), 64);

    // Wearer light skin vs dark skin must visibly change transmitted skin color.
    model.materials[0].character_colors = Some(ModelMaterialCharacterColors {
        colors: crate::render::CharacterAppearanceColors {
            skin: [0.95, 0.72, 0.58, 1.0],
            ..Default::default()
        },
        decal_texture: None,
    });
    let light_front = center_hdr_pixel(&render_hdr("stock-light-front", &model, 0.0, 0.0), 64);
    let light_grazing = center_hdr_pixel(&render_hdr("stock-light-grazing", &model, 1.2, 0.0), 64);

    model.materials[0].character_colors = Some(ModelMaterialCharacterColors {
        colors: crate::render::CharacterAppearanceColors {
            skin: [0.12, 0.06, 0.04, 1.0],
            ..Default::default()
        },
        decal_texture: None,
    });
    let dark_front = center_hdr_pixel(&render_hdr("stock-dark-front", &model, 0.0, 0.0), 64);

    assert!(
        fallback_px[0] > dark_front[0] + 0.04,
        "standalone fallback skin must transmit through TileOrb sheer stocking: fallback={fallback_px:?}, dark={dark_front:?}"
    );
    assert!(
        light_front[0] > dark_front[0] + 0.08,
        "wearer light skin must transmit significantly brighter than dark skin: light={light_front:?}, dark={dark_front:?}"
    );
    assert!(
        light_front[0] > light_grazing[0] + 0.05,
        "grazing angle must thicken stocking opacity and attenuate skin transmission: front={light_front:?}, grazing={light_grazing:?}"
    );
}

#[test]
fn gpu_character_scroll_dual_layer_uv1_animation_and_blend_modes() {
    let make_scroll_model = |mask1: f32| {
        let rows = vec![
            ColorTableRowColors {
                diffuse: [0.02, 0.02, 0.02],
                emissive: [0.8, 0.2, 1.0],
                sphere_index: 0.0,
                sphere_mask: 1.0,
                scroll_slot: 1.0,
                ..Default::default()
            },
            ColorTableRowColors {
                diffuse: [0.02, 0.02, 0.02],
                emissive: [0.8, 0.2, 1.0],
                sphere_index: 0.0,
                sphere_mask: mask1,
                scroll_slot: 2.0,
                ..Default::default()
            },
        ];
        let baked = bake_color_table_maps(&rows, &[0, 255, 0, 255]).expect("bake scroll rows");
        let ab_tex = |kind, rgba: Vec<u8>, rgba_f32: Vec<[f32; 4]>| ModelTexture {
            path: format!("synthetic://{kind:?}"),
            kind,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::ColorTableRampAb,
            width: 2,
            height: 1,
            array_size: 1,
            array_layer_height: 1,
            rgba,
            rgba_f32: Some(rgba_f32),
            bc: None,
        };
        // Catchlight texture: left half dark (0), right half bright (255).
        let mut catch_rgba = vec![0u8; 4 * 4 * 4];
        for y in 0..4 {
            for x in 0..4 {
                let c = if x < 2 { 0u8 } else { 255u8 };
                let o = (y * 4 + x) * 4;
                catch_rgba[o..o + 4].copy_from_slice(&[c, c, c, 255]);
            }
        }
        let catchlight = ModelTexture {
            path: "synthetic://catchlight".to_string(),
            kind: ModelTextureKind::Other,
            cube_mips: Vec::new(),
            texel_layout: ModelTextureTexelLayout::Standard,
            width: 4,
            height: 4,
            array_size: 1,
            array_layer_height: 4,
            rgba: catch_rgba,
            rgba_f32: None,
            bc: None,
        };
        let index_tex = solid_texture(ModelTextureKind::Index, [0, 255, 0, 255]);

        let mut mat = fallback_material();
        mat.shader_package_name = Some("characterscroll.shpk".to_string());
        mat.character_scroll_variant = MaterialCharacterScrollVariant::Value9a8a46f5;
        mat.character_scroll_slot0 = [1.0, 1.0, 0.5, 0.0];
        mat.character_scroll_slot1 = [1.0, 1.0, 0.0, 0.0];
        mat.color_table_rows = Some(rows);
        mat.base_color_texture = Some(0);
        mat.specular_texture = Some(1);
        mat.material_properties_texture = Some(2);
        mat.sheen_properties_texture = Some(3);
        mat.sphere_properties_texture = Some(4);
        mat.emissive_texture = Some(5);
        mat.index_texture = Some(6);
        mat.catchlight_texture = Some(7);
        mat.diffuse_color = [1.0; 3];

        ModelData {
            bounds: ModelBounds::default(),
            materials: vec![mat],
            textures: vec![
                ab_tex(ModelTextureKind::BaseColor, baked.diffuse_ab_rgba, baked.diffuse_ab_rgba_f32),
                ab_tex(ModelTextureKind::Specular, baked.specular_ab_rgba, baked.specular_ab_rgba_f32),
                ab_tex(ModelTextureKind::MaterialProperties, baked.material_ab_rgba, baked.material_ab_rgba_f32),
                ab_tex(ModelTextureKind::SheenProperties, baked.sheen_properties_ab_rgba, baked.sheen_properties_ab_rgba_f32),
                ab_tex(ModelTextureKind::SphereProperties, baked.sphere_properties_ab_rgba, baked.sphere_properties_ab_rgba_f32),
                ab_tex(
                    ModelTextureKind::Emissive,
                    baked.emissive_ab_rgba.unwrap(),
                    baked.emissive_ab_rgba_f32.unwrap(),
                ),
                index_tex,
                catchlight,
            ],
            meshes: vec![quad_mesh(0, 0.0, [0.0, 0.0, 1.0], [1.0; 4])],
        }
    };

    let additive = make_scroll_model(1.0);
    let t0 = render_hdr("scroll-add-t0", &additive, 0.0, 0.0);
    let t1 = render_hdr("scroll-add-t1", &additive, 0.0, 1.0);
    let anim_changed = t0
        .iter()
        .zip(&t1)
        .filter(|(a, b)| (a[2] - b[2]).abs() > 0.15)
        .count();
    assert!(
        anim_changed > 200,
        "characterscroll UV1 animation must shift emissive pattern across clock ticks: changed={anim_changed}"
    );

    let multiplicative = make_scroll_model(-0.95);
    let mult_t0 = render_hdr("scroll-mul-t0", &multiplicative, 0.0, 0.0);
    let sum_add: f32 = t0.iter().map(|p| p[2]).sum();
    let sum_mul: f32 = mult_t0.iter().map(|p| p[2]).sum();
    assert!(
        sum_add > sum_mul * 1.4,
        "additive Layer 1 scroll must emit substantially more energy than multiplicative Layer 1: add={sum_add:.2}, mul={sum_mul:.2}"
    );
}

#[test]
fn gpu_character_reflection_matcap_and_metallic_specular() {
    // MatCap gradient: left = vivid red, right = vivid blue.
    let mut matcap_rgba = vec![0u8; 8 * 8 * 4];
    for y in 0..8 {
        for x in 0..8 {
            let t = x as f32 / 7.0;
            let o = (y * 8 + x) * 4;
            matcap_rgba[o..o + 4].copy_from_slice(&[
                ((1.0 - t) * 255.0) as u8,
                20,
                (t * 255.0) as u8,
                255,
            ]);
        }
    }
    let matcap = ModelTexture {
        path: "synthetic://matcap".to_string(),
        kind: ModelTextureKind::Other,
        cube_mips: Vec::new(),
        texel_layout: ModelTextureTexelLayout::Standard,
        width: 8,
        height: 8,
        array_size: 1,
        array_layer_height: 8,
        rgba: matcap_rgba,
        rgba_f32: None,
        bc: None,
    };
    let mask = solid_texture(ModelTextureKind::Mask, [255, 38, 255, 255]);

    let mut mat = fallback_material();
    mat.shader_package_name = Some("characterreflection.shpk".to_string());
    mat.alpha_mode = MaterialAlphaMode::Opaque;
    mat.alpha_threshold = 0.5; // Must NOT trigger spurious cutout!
    mat.catchlight_texture = Some(0);
    mat.mask_texture = Some(1);
    mat.sheen_rate = 0.4;
    mat.sheen_tint_rate = 1.0;
    mat.sheen_aperture = 4.0;

    let left_normal_model = ModelData {
        bounds: ModelBounds::default(),
        materials: vec![mat.clone()],
        textures: vec![matcap.clone(), mask.clone()],
        meshes: vec![quad_mesh(0, 0.0, [-0.85, 0.0, 0.5268], [1.0; 4])],
    };
    let right_normal_model = ModelData {
        bounds: ModelBounds::default(),
        materials: vec![mat],
        textures: vec![matcap, mask],
        meshes: vec![quad_mesh(0, 0.0, [0.85, 0.0, 0.5268], [1.0; 4])],
    };

    let left_px = center_hdr_pixel(&render_hdr("refl-left", &left_normal_model, 0.0, 0.0), 64);
    let right_px = center_hdr_pixel(&render_hdr("refl-right", &right_normal_model, 0.0, 0.0), 64);
    assert!(
        left_px[0] > left_px[2] + 0.15,
        "left-facing reflection normal must sample left (red) side of MatCap: {left_px:?}"
    );
    assert!(
        right_px[2] > right_px[0] + 0.15,
        "right-facing reflection normal must sample right (blue) side of MatCap: {right_px:?}"
    );
}

#[test]
fn gpu_character_tattoo_option_color_diffuse_square_and_decal_modes() {
    let normal_tex = solid_texture(ModelTextureKind::Normal, [128, 128, 255, 255]);
    // Green-tinted RGBA decal for Rgba mode; white mask for Alpha mode.
    let decal_alpha = solid_texture(ModelTextureKind::BaseColor, [255, 255, 255, 255]);
    let decal_rgba = solid_texture(ModelTextureKind::BaseColor, [40, 255, 40, 255]);

    let make_model = |mode: MaterialDecalColorMode, decal_tex: ModelTexture| {
        let mut mat = fallback_material();
        mat.shader_package_name = Some("charactertattoo.shpk".to_string());
        mat.alpha_mode = MaterialAlphaMode::Blend;
        mat.decal_color_mode = mode;
        mat.shader_diffuse_color = [1.4, 1.4, 1.4, 1.0];
        mat.normal_texture = Some(0);
        mat.character_colors = Some(ModelMaterialCharacterColors {
            colors: crate::render::CharacterAppearanceColors {
                option: [0.05, 0.20, 0.85, 1.0],
                decal: [0.95, 0.90, 0.10, 1.0],
                ..Default::default()
            },
            decal_texture: Some(1),
        });
        ModelData {
            bounds: ModelBounds::default(),
            materials: vec![mat],
            textures: vec![normal_tex.clone(), decal_tex],
            meshes: vec![quad_mesh(0, 0.0, [0.0, 0.0, 1.0], [1.0; 4])],
        }
    };

    let off_px = center_hdr_pixel(
        &render_hdr("tattoo-off", &make_model(MaterialDecalColorMode::Off, decal_alpha.clone()), 0.0, 0.0),
        64,
    );
    let alpha_px = center_hdr_pixel(
        &render_hdr("tattoo-alpha", &make_model(MaterialDecalColorMode::Alpha, decal_alpha), 0.0, 0.0),
        64,
    );
    let rgba_px = center_hdr_pixel(
        &render_hdr("tattoo-rgba", &make_model(MaterialDecalColorMode::Rgba, decal_rgba), 0.0, 0.0),
        64,
    );

    assert!(
        off_px[2] > off_px[0] + 0.25,
        "DecalColorMode::Off must display blue OptionColor via normal.b * g_DiffuseColor^2: {off_px:?}"
    );
    assert!(
        alpha_px[0] > off_px[0] + 0.25 && alpha_px[1] > off_px[1] + 0.25,
        "DecalColorMode::Alpha must blend yellow-red DecalColor over OptionColor: off={off_px:?}, alpha={alpha_px:?}"
    );
    assert!(
        rgba_px[1] > rgba_px[0] + 0.15,
        "DecalColorMode::Rgba must multiply decal texture RGB by DecalColor: rgba={rgba_px:?}"
    );
}

#[test]
fn gpu_character_occlusion_multiply_darkens_background_preserving_alpha() {
    let mut bg_mat = fallback_material();
    bg_mat.shader_package_name = Some("character.shpk".to_string());
    bg_mat.diffuse_color = [0.9, 0.9, 0.9];

    let mut occ_mat = fallback_material();
    occ_mat.shader_package_name = Some("characterocclusion.shpk".to_string());
    occ_mat.alpha_mode = MaterialAlphaMode::Blend;
    occ_mat.normal_texture = Some(0);

    let normal_tex = solid_texture(ModelTextureKind::Normal, [128, 128, 255, 255]);

    let bg_only = ModelData {
        bounds: ModelBounds::default(),
        materials: vec![bg_mat.clone()],
        textures: vec![normal_tex.clone()],
        meshes: vec![quad_mesh(0, -0.05, [0.0, 0.0, 1.0], [1.0; 4])],
    };
    let with_occlusion = ModelData {
        bounds: ModelBounds::default(),
        materials: vec![bg_mat, occ_mat],
        textures: vec![normal_tex],
        meshes: vec![
            quad_mesh(0, -0.05, [0.0, 0.0, 1.0], [1.0; 4]),
            // COLOR0.g = 0.5 -> v1.g = 0.25 -> albedo multiplier ~ 0.0625!
            quad_mesh(1, 0.05, [0.0, 0.0, 1.0], [1.0, 0.5, 0.5, 1.0]),
        ],
    };

    let before_px = center_hdr_pixel(&render_hdr("occ-bg-only", &bg_only, 0.0, 0.0), 64);
    let after_px = center_hdr_pixel(&render_hdr("occ-multiply", &with_occlusion, 0.0, 0.0), 64);
    assert!(
        before_px[0] > 0.35 && after_px[0] < before_px[0] * 0.25,
        "characterocclusion multiply pass must darken background RGB cleanly: before={before_px:?}, after={after_px:?}"
    );
    assert!(
        (after_px[3] - before_px[3]).abs() < 0.02,
        "characterocclusion multiply pass must preserve destination alpha: before={before_px:?}, after={after_px:?}"
    );
}
