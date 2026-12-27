use super::*;

use crate::render::{
    MaterialShaderFamily, ModelMeshDrawRole, PreparedMaterialFeatureFlags,
    PreparedMaterialResourceAvailability, PreparedMaterialRuntimeFallbacks,
    PreparedMaterialRuntimeInputRequirements, PreparedMaterialUnsupportedInputs,
    PreparedMaterialUvSources, PreparedTextureAddressMode, PreparedTextureBindings,
    PreparedTextureColorSpace, PreparedTextureFilter, PreparedTextureSampling,
    PreparedTextureSamplingSet, PreparedTextureScrollSet, PreparedTextureUvSources,
    PreparedUvSource, prepare_material_for_draw_role,
};

/// Extract a single function's text (from its `fn` marker to the next
/// top-level `fn`) from the linked WGSL. Robust against declaration
/// reordering introduced by WESL linking.
fn shader_fn_body<'a>(shader: &'a str, name: &str) -> &'a str {
    shader
        .split_once(&format!("fn {name}"))
        .map(|(_, rest)| rest.split_once("\nfn ").map_or(rest, |(body, _)| body))
        .unwrap_or_else(|| panic!("shader is missing fn {name}"))
}

struct ComponentTestModel {
    data: crate::render::ModelData,
    components: Vec<u16>,
}

impl ModelRenderData for ComponentTestModel {
    fn bounds(&self) -> &crate::render::ModelBounds {
        &self.data.bounds
    }

    fn materials(&self) -> &[crate::render::ModelMaterial] {
        &self.data.materials
    }

    fn textures(&self) -> &[crate::render::ModelTexture] {
        &self.data.textures
    }

    fn meshes(&self) -> &[crate::render::ModelMesh] {
        &self.data.meshes
    }

    fn mesh_component_index(&self, mesh_index: usize) -> u16 {
        self.components.get(mesh_index).copied().unwrap_or_default()
    }
}

#[test]
fn model_shader_keeps_surface_pipeline_stages_separate() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let layers = shader_fn_body(shader, "shade_layers");
    assert!(shader_fn_body(shader, "shade_material").contains("shade_layers("));
    assert!(shader_fn_body(shader, "fs_main").contains("shade_material("));

    for stage in [
        "resolve_surface_samples(input, color_table_blend)",
        "resolve_surface_state(",
        "resolve_surface_output(",
    ] {
        assert!(layers.contains(stage), "shade_layers must dispatch {stage}");
    }
    for implementation_detail in ["textureSample(", "smoothstep"] {
        assert!(
            !layers.contains(implementation_detail),
            "shade_layers must not inline {implementation_detail}"
        );
    }
    assert!(
        layers.lines().count() < 70,
        "shade_layers grew back into a monolith"
    );
    let shader = MaterialLayoutKind::OpticalGlass.source(false);
    assert!(shader.contains("refract(-view, normal"));
    assert!(shader.contains("material.glass_optics.y / max(abs(dot(ray, normal))"));
}

#[test]
fn model_shader_keeps_modern_colortable_shaping_explicit() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    assert!(
        shader_fn_body(shader, "decode_index").contains("1.0 - index.g"),
        "ColorTable blend must retain the installed inverted index weight"
    );
    assert!(
        shader.contains("let view_term = clamp(1.0 - abs(dot(primary_world, view)), 0.0, 1.0);"),
        "modern shaping must use the primary world-normal/view term"
    );
    assert!(
        shader.contains("(1.0 - pow(view_term, 1.0 / shaping_anisotropy)) * base_weight"),
        "modern shaping must preserve the installed anisotropy exponent"
    );
    assert!(
        shader.contains("let shaping_anisotropy = max(color_table[out.a].specular.a, 0.0);",)
            && shader.contains("1.0 / shaping_anisotropy"),
        "modern shaping exponent must come from installed A-row specular alpha"
    );
    assert!(
        shader.contains("material.tile_lod_params.z <= 0.5"),
        "modern shaping must remain an explicit material/package capability"
    );
}

#[test]
fn model_shader_routes_character_vertex_color_independently_from_bg_apply_vertex_color() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr_debug.wgsl"));
    let surface_state = shader
        .split_once("fn resolve_surface_state")
        .and_then(|(_, rest)| rest.split_once("fn fresnel_schlick"))
        .map(|(section, _)| section)
        .expect("surface-state section");

    assert!(
        surface_state.contains("if material.multi_specular_vertex_mode.w > 0.5")
            && surface_state.contains("out.base *= input.color.g;")
            && surface_state.contains("out.material_specular *= input.color.b;")
            && surface_state.contains("else if material.multi_specular_vertex_mode.w < 0.0")
            && surface_state.contains("out.base *= input.color.rgb;")
            && !surface_state.contains("material.properties.z"),
        "only the character mode selects these RGB paths"
    );
    assert!(
        shader.contains("color = input.color.rgb;"),
        "direct VertexColor debug must remain available"
    );
}

#[test]
fn model_shader_keeps_unverified_specular_color_mask_out_of_final() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    assert!(
        shader.contains("specular_color_mask: vec4<f32>"),
        "the parsed constant must remain available in the material uniform"
    );
    assert!(
        !shader.contains("material.specular_color_mask"),
        "neither RGB multiplication nor a fabricated Alpha scalar has verified composition evidence"
    );
}

#[test]
fn model_shader_limits_texture_mip_bias_to_verified_character_samplers() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let samples = shader
        .split_once("fn resolve_surface_samples")
        .and_then(|(_, rest)| rest.split_once("struct SurfaceState"))
        .map(|(section, _)| section)
        .expect("surface sample section");
    let dither = shader
        .split_once("fn fs_dither_depth")
        .and_then(|(_, rest)| rest.split_once("@fragment\nfn fs_main"))
        .map(|(section, _)| section)
        .expect("dither depth section");
    let lightshaft = shader_fn_body(
        MaterialLayoutKind::SpecialLightShaft.source(false),
        "fs_lightshaft",
    );
    let properties = shader
        .split_once("fn resolve_material_properties")
        .and_then(|(_, rest)| rest.split_once("fn resolve_specular_mask_factor"))
        .map(|(section, _)| section)
        .expect("material properties section");

    for required in [
        "out.normal = textureSampleBias(normal_texture",
        "diffuse = textureSampleBias(base_color_texture",
        "return textureSampleBias(mask_texture",
        "return select(0.0, clamp(material.surface_params.y, -16.0, 15.99), material.surface_params.w > 0.5)",
    ] {
        assert!(
            shader.contains(required),
            "verified character mip-bias path must preserve {required}"
        );
    }
    for unverified in [
        "out.secondary_normal = textureSampleBias",
        "out.specular = textureSampleBias",
        "out.secondary_specular = textureSampleBias",
        "out.secondary_base = textureSampleBias",
        "out.emissive = textureSampleBias",
    ] {
        assert!(
            !samples.contains(unverified),
            "g_TextureMipBias must not expand to unverified sampler role {unverified}"
        );
    }
    assert!(!dither.contains("sampled_secondary_base = textureSampleBias"));
    assert!(!lightshaft.contains("textureSampleBias"));
    assert!(!properties.contains("textureSampleBias"));
}

#[test]
fn model_shader_composes_colorset_diffuse_at_source_resolution() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let compose = shader
        .split_once("fn sample_color_table_base")
        .and_then(|(_, rest)| rest.split_once("fn sample_color_table_specular"))
        .map(|(section, _)| section)
        .expect("color table base sample section");

    for required in [
        "material.tile_lod_params.w > 0.5",
        "textureSampleBias(base_color_texture, base_color_sampler, uv, mip_bias)",
        "mix(color_table[pair.a].diffuse.rgb, color_table[pair.b].diffuse.rgb, pair.weight)",
        "diffuse.rgb * color, diffuse.a",
    ] {
        assert!(
            compose.contains(required),
            "Compatibility base × colorset must compose in the shader: {required}"
        );
    }
    assert!(
        shader.contains("decode_index(index_rg(uv), material.tile_lod_params.y)")
    );
    assert!(
        !compose.contains("textureLoad(base_color_texture"),
        "the full-resolution diffuse must use the filtered sampler path"
    );
}

#[test]
fn model_shader_uses_sampled_arrays_and_independent_dissolve() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    for declaration in [
        "var directional_shadows: texture_depth_2d_array",
        "var point_shadows: texture_depth_2d_array",
        "var shadow_sampler: sampler_comparison",
        "var sphere_array: texture_2d_array<f32>",
        "var dissolve_noise: texture_2d<f32>",
        "var dissolve_distortion: texture_2d<f32>",
        "var dissolve_sampler: sampler",
    ] {
        assert!(shader.contains(declaration), "{declaration}");
    }
    assert!(shader.contains("var<uniform> color_table: array<ColorTableRow, 32>"));
    assert!(shader.contains("var<storage, read> crest_words"));
}

#[test]
fn model_shader_keeps_face_decal_independent_of_overlay() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_organic.wgsl"));
    assert!(shader.contains("textureSample(face_decal_texture, linear_clamp, decal_uv)"));
}

#[test]
fn aura_targets_matching_compatible_model_surfaces() {
    for shader_package in [
        "character.shpk",
        "characterglass.shpk",
        "characterinc.shpk",
        "characterlegacy.shpk",
        "charactermultitile.shpk",
        "characterreflection.shpk",
        "characterscroll.shpk",
        "characterstockings.shpk",
        "charactertransparency.shpk",
        "hair.shpk",
        "iris.shpk",
        "skin.shpk",
        "crystal.shpk",
        "meddle hair.shpk",
        "shader/characterglass.shpk",
    ] {
        let mut material = fallback_material();
        material.shader_package_name = Some(shader_package.to_string());
        let mut mesh = test_mesh("normal", 0.0);
        mesh.path = "chara/weapon/w0001/model/main.mdl#mesh0".to_string();
        let mut model = crate::render::ModelData {
            bounds: crate::render::ModelBounds::default(),
            materials: vec![material],
            textures: Vec::new(),
            meshes: vec![mesh],
        };
        let (_, _, batches) = flatten_model(&model);
        assert_eq!(batches[0].model_path, "chara/weapon/w0001/model/main.mdl");
        assert!(
            batches[0].accepts_aura_target("chara/weapon/w0001/model/main.mdl"),
            "{shader_package} must accept aura"
        );
        assert!(!batches[0].accepts_aura_target("chara/weapon/w0001/model/offhand.mdl"));

        model.materials[0].character_colors = Some(crate::render::ModelMaterialCharacterColors {
            colors: crate::render::CharacterAppearanceColors::default(),
            decal_texture: Some(0),
        });
        let (_, _, batches) = flatten_model(&model);
        assert!(
            batches[0].accepts_aura_target("chara/weapon/w0001/model/main.mdl"),
            "{shader_package} with character_colors must accept aura"
        );
    }

    for rejected_package in [
        "bg.shpk",
        "water.shpk",
        "characterocclusion.shpk",
        "charactertattoo.shpk",
    ] {
        let mut material = fallback_material();
        material.shader_package_name = Some(rejected_package.to_string());
        let model = crate::render::ModelData {
            bounds: crate::render::ModelBounds::default(),
            materials: vec![material],
            textures: Vec::new(),
            meshes: vec![test_mesh("normal", 0.0)],
        };
        let (_, _, batches) = flatten_model(&model);
        assert!(
            !batches[0].accepts_aura_target("test/normal.mdl"),
            "{rejected_package} must not accept aura"
        );
    }
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
fn model_skin_snapshot_dir() -> std::path::PathBuf {
    crate::render::test_support::snapshot_target_dir().join("weapon-vfx-audit/model-skin-shaders")
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn face_decal_survives_array_slot_in_model_pipeline() {
    use crate::render::test_support::{ModelSnapshotOptions, render_model_snapshot_with_options};

    let mut material = fallback_material();
    material.shader_package_name = Some("skin.shpk".to_string());
    material.path =
        Some("chara/human/c0101/obj/face/f0001/material/mt_c0101f0001_fac_a.mtrl".to_string());
    material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
        colors: crate::render::CharacterAppearanceColors {
            skin: [1.0; 4],
            decal: [1.0, 0.0, 0.0, 1.0],
            ..Default::default()
        },
        decal_texture: Some(0),
    });
    let mut mesh = test_mesh("normal", 0.0);
    for (vertex, position) in
        mesh.vertices
            .iter_mut()
            .zip([[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.0, 0.5, 0.0]])
    {
        vertex.position = position;
        vertex.normal = [0.0, 0.0, 1.0];
    }
    let mut decal = test_texture(crate::render::ModelTextureKind::Other);
    decal.rgba = vec![255, 0, 0, 255];
    let mut model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![material],
        textures: vec![decal],
        meshes: vec![mesh],
    };
    let options = ModelSnapshotOptions::new("face-decal-array-slot-on")
        .with_output_dir(model_skin_snapshot_dir())
        .with_viewport(96, 96)
        .with_hdr_scene_capture();
    let with_decal = render_model_snapshot_with_options(options.clone(), &model)
        .expect("render face decal through the model pipeline")
        .hdr_scene_rgba
        .expect("HDR face decal snapshot");
    model.materials[0]
        .character_colors
        .as_mut()
        .unwrap()
        .decal_texture = None;
    let without_decal = render_model_snapshot_with_options(
        ModelSnapshotOptions {
            name: "face-decal-array-slot-off".to_string(),
            ..options
        },
        &model,
    )
    .expect("render face without decal through the model pipeline")
    .hdr_scene_rgba
    .expect("HDR face baseline snapshot");
    assert!(
        with_decal
            .iter()
            .zip(&without_decal)
            .any(|(on, off)| { on[0] > off[0] + 0.02 && on[1] < off[1] - 0.02 }),
        "the face decal must change actual model pixels"
    );
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn aura_bind_group_can_draw_matching_model_surface() {
    use crate::render::test_support::{ModelSnapshotOptions, render_model_snapshot_with_options};
    use crate::assets::{
        AvfxColorCurve, AvfxCurve, AvfxCurveKey, AvfxEmitter, AvfxEmitterItem, AvfxFile,
        AvfxParticle, AvfxParticleData, AvfxParticleDataModelSkin, AvfxParticleTexture,
        AvfxTimeline, AvfxTimelineItem, AvfxUvSet, EmitterType, ParticleType, VfxPlayback,
        VfxTextureRgba, ModelVfxAttachment, ModelVfxAttachments, ModelVfxData,
        ModelVfxModelTargets,
    };

    let constant = |value| AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: 0.0,
            y: 0.0,
            z: value,
        }],
        ..Default::default()
    };

    let mut material = fallback_material();
    material.shader_package_name = Some("character.shpk".into());
    let mut mesh = test_mesh("normal", 0.0);
    mesh.path = "target.mdl#mesh0".into();
    for (vertex, position) in
        mesh.vertices
            .iter_mut()
            .zip([[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.0, 0.5, 0.0]])
    {
        vertex.position = position;
        vertex.normal = [0.0, 0.0, 1.0];
    }
    let mut model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![material],
        textures: Vec::new(),
        meshes: vec![mesh],
    };
    let mounts = ModelVfxAttachments {
        attachments: vec![ModelVfxAttachment {
            model_path: "target.mdl".into(),
            data: ModelVfxData {
                avfx_path: "aura.avfx".into(),
                file: AvfxFile {
                    timelines: vec![AvfxTimeline {
                        binder_index: -1,
                        items: vec![AvfxTimelineItem {
                            enabled: true,
                            start_time: 0,
                            end_time: -1,
                            binder_index: -1,
                            effector_index: -1,
                            emitter_index: 0,
                            platform: 0,
                            clip_index: -1,
                        }],
                        ..Default::default()
                    }],
                    emitters: vec![AvfxEmitter {
                        emitter_type: Some(EmitterType::Point),
                        effector_index: -1,
                        create_count: constant(1.0),
                        create_interval: constant(100.0),
                        particle_items: vec![AvfxEmitterItem {
                            enabled: true,
                            target_index: 0,
                            parameter_link: -1,
                            create_probability: 100,
                            create_count: 1,
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    particles: vec![AvfxParticle {
                        particle_type: Some(ParticleType::ModelSkin),
                        collision_type: -1,
                        data: AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
                            fresnel_type: 1,
                            aura_target: 2,
                            sem: constant(1.0),
                            eem: constant(1.0),
                            color_begin: AvfxColorCurve {
                                alpha: Some(constant(0.5)),
                                ..Default::default()
                            },
                            color_end: AvfxColorCurve {
                                alpha: Some(constant(0.5)),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        uv_sets: vec![AvfxUvSet::default()],
                        texture_color2: Some(AvfxParticleTexture {
                            enabled: true,
                            texture_index: 0,
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    texture_paths: vec!["aura.atex".into()],
                    ..Default::default()
                },
                textures: vec![Some(VfxTextureRgba {
                    width: 1,
                    height: 1,
                    rgba: vec![255, 0, 0, 255],
                    source_mip_count: 1,
                    ..Default::default()
                })],
                ..Default::default()
            },
            ..Default::default()
        }],
        model_skin_targets: ModelVfxModelTargets {
            weapon: Some("target.mdl".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut playback = VfxPlayback::new_with_model_surfaces(mounts.attachments[0].data.runtime(), &[0]);
    assert_eq!(playback.fallback_reason(), None);
    assert!(playback.update_to(0.1));
    assert_eq!(playback.model_skin_instances().len(), 1);
    for family in ["skin", "character", "characterlegacy"] {
        model.materials[0].shader_package_name = Some(format!("{family}.shpk"));
        let options = ModelSnapshotOptions::new(format!("aura-{family}-off"))
            .with_output_dir(model_skin_snapshot_dir())
            .with_viewport(96, 96)
            .with_hdr_scene_capture()
            .with_model_vfx(mounts.clone(), 0.1);
        let baseline = render_model_snapshot_with_options(options.clone(), &model)
            .expect("draw model with default overlay bind group")
            .hdr_scene_rgba
            .unwrap();
        let bound = render_model_snapshot_with_options(
            ModelSnapshotOptions {
                name: format!("aura-{family}-on"),
                ..options.clone().with_aura_definition(0, 0)
            },
            &model,
        )
        .expect("draw model with target Aura bind group")
        .hdr_scene_rgba
        .unwrap();
        assert!(baseline.iter().any(|pixel| pixel[0] > 0.1));
        let changed = baseline
            .iter()
            .zip(&bound)
            .filter(|(before, after)| (before[1] - after[1]).abs() > 0.05)
            .count();
        assert!(changed > 20, "active red Aura must change {family} pixels");
        assert!(
            baseline
                .iter()
                .zip(&bound)
                .all(|(before, after)| (before[3] - after[3]).abs() < 1e-3)
        );
        let emissive = render_model_snapshot_with_options(
            ModelSnapshotOptions {
                name: format!("aura-{family}-emissive"),
                ..options
                    .with_aura_definition(0, 0)
                    .with_render_options(ModelRenderOptions {
                        instance_env_parameter_w: 1.0,
                        ..Default::default()
                    })
            },
            &model,
        )
        .expect("draw Aura with the runtime emissive gate")
        .hdr_scene_rgba
        .unwrap();
        let brighter = bound
            .iter()
            .zip(&emissive)
            .filter(|(off, on)| on[0] > off[0] + 0.05)
            .count();
        assert!(
            brighter > 20,
            "SEM/EEM must brighten {family} pixels only when enabled"
        );
        assert!(
            bound
                .iter()
                .zip(&emissive)
                .all(|(off, on)| (off[3] - on[3]).abs() < 1e-3)
        );
    }

    let mut dual_model = model.clone();
    let mut offhand_mesh = dual_model.meshes[0].clone();
    offhand_mesh.path = "offhand.mdl#mesh0".into();
    for vertex in &mut dual_model.meshes[0].vertices {
        vertex.position[0] -= 0.55;
    }
    for vertex in &mut offhand_mesh.vertices {
        vertex.position[0] += 0.55;
    }
    dual_model.meshes.push(offhand_mesh);
    let mut dual_mounts = mounts.clone();
    dual_mounts.model_skin_targets.off_hand = Some("offhand.mdl".into());
    let attachment = &mut dual_mounts.attachments[0].data;
    let mut offhand_particle = attachment.file.particles[0].clone();
    if let AvfxParticleData::ModelSkin(data) = &mut offhand_particle.data {
        data.aura_target = 4;
    }
    offhand_particle
        .texture_color2
        .as_mut()
        .unwrap()
        .texture_index = 1;
    attachment.file.particles.push(offhand_particle);
    let mut offhand_item = attachment.file.emitters[0].particle_items[0];
    offhand_item.target_index = 1;
    attachment.file.emitters[0]
        .particle_items
        .push(offhand_item);
    attachment
        .file
        .texture_paths
        .push("offhand-aura.atex".into());
    attachment.textures.push(Some(VfxTextureRgba {
        width: 1,
        height: 1,
        rgba: vec![0, 0, 255, 255],
        source_mip_count: 1,
        ..Default::default()
    }));
    let dual_options = ModelSnapshotOptions::new("aura-independent-targets-off")
        .with_output_dir(model_skin_snapshot_dir())
        .with_viewport(128, 96)
        .with_camera(0.0, 0.0, 3.2, [0.0; 2])
        .with_hdr_scene_capture()
        .with_model_vfx(dual_mounts, 0.1);
    let dual_baseline = render_model_snapshot_with_options(dual_options.clone(), &dual_model)
        .expect("draw both model targets without Aura")
        .hdr_scene_rgba
        .unwrap();
    let dual_bound = render_model_snapshot_with_options(
        ModelSnapshotOptions {
            name: "aura-independent-targets-on".into(),
            ..dual_options.with_all_unambiguous_auras()
        },
        &dual_model,
    )
    .expect("draw both independent Aura targets")
    .hdr_scene_rgba
    .unwrap();
    for half in 0..2 {
        let changed = dual_baseline
            .iter()
            .zip(&dual_bound)
            .enumerate()
            .filter(|(index, (before, after))| {
                (index % 128) / 64 == half
                    && (before[0] - after[0]).abs() + (before[2] - after[2]).abs() > 0.05
            })
            .count();
        assert!(changed > 20, "Aura must change model pixels in half {half}");
    }

    // Both submeshes belong to the same body MDL; an AuTT part filter must
    // survive registration, GPU batching and the actual model draw.
    let mut body_model = dual_model.clone();
    for (part, mesh) in body_model.meshes.iter_mut().enumerate() {
        mesh.path = format!("body.mdl#mesh{part}");
        mesh.submesh = Some(crate::assets::ModelSubmeshInfo {
            index: part,
            table_index: part,
            imc_attribute_mask: None,
            attribute_index_mask: 1 << part,
            attribute_index_mask_hex: format!("0x{:08X}", 1u32 << part),
            attribute_names: vec![["atr_parts_b", "atr_parts_rod"][part].into()],
            bone_start_index: 0,
            bone_count: 0,
        });
    }
    let body_pixels = |flags: &[i32], enabled: bool| {
        let mut body_mounts = mounts.clone();
        body_mounts.model_skin_targets = ModelVfxModelTargets {
            body: vec!["body.mdl".into()],
            ..Default::default()
        };
        body_mounts.attachments[0].model_path = "body.mdl".into();
        let template = body_mounts.attachments[0].clone();
        body_mounts.attachments = flags.iter().map(|&flags| {
            let mut attachment = template.clone();
            let AvfxParticleData::ModelSkin(data) = &mut attachment.data.file.particles[0].data else {
                unreachable!()
            };
            data.aura_target = flags;
            attachment
        }).collect();
        let options = ModelSnapshotOptions::new("aura-body-submesh")
            .with_prepared_model_options(PreparedModelOptions::default().with_enabled_attribute_mask(u32::MAX))
            .with_output_dir(model_skin_snapshot_dir())
            .with_viewport(128, 96)
            .with_camera(0.0, 0.0, 3.2, [0.0; 2])
            .with_hdr_scene_capture()
            .with_model_vfx(body_mounts, 0.1);
        render_model_snapshot_with_options(if enabled { options.with_all_unambiguous_auras() } else { options }, &body_model)
            .expect("render body Aura").hdr_scene_rgba.unwrap()
    };
    let baseline = body_pixels(&[1], false);
    let changed = |flags| body_pixels(flags, true).iter().zip(&baseline)
        .map(|(a,b)| (a[0]-b[0]).abs() > 0.05).collect::<Vec<_>>();
    let part_b = changed(&[0x41]);
    let rod = changed(&[0x201]);
    assert!(part_b.iter().filter(|&&hit| hit).count() > 20);
    assert!(rod.iter().filter(|&&hit| hit).count() > 20);
    let all = changed(&[1]);
    // The client stores one winning Aura on the character, then resolves
    // the winning mask against each MDL. Equal priority preserves earlier birth.
    assert!(changed(&[0x41, 0x201]) == part_b);
    assert!(changed(&[0x201, 0x41]) == rod);
    for i in 0..all.len() {
        assert_eq!(all[i], part_b[i] || rod[i]);
        assert!(!(part_b[i] && rod[i]));
    }

    model.materials[0].shader_package_name = Some("character.shpk".into());
    let render_mode3 = |angle| {
        let mut attachment = mounts.clone();
        let particle = &mut attachment.attachments[0].data.file.particles[0];
        particle.rotation.y = Some(constant(angle));
        let AvfxParticleData::ModelSkin(data) = &mut particle.data else {
            unreachable!()
        };
        data.fresnel_type = 3;
        data.fresnel_curve = constant(1.0);
        data.color_begin.scale_rgb = Some(crate::assets::AvfxColorScaleRgb {
            r: Some(constant(0.0)),
            ..Default::default()
        });
        render_model_snapshot_with_options(
            ModelSnapshotOptions::new(format!("aura-mode3-angle-{angle}"))
                .with_output_dir(model_skin_snapshot_dir())
                .with_viewport(96, 96)
                .with_hdr_scene_capture()
                .with_model_vfx(attachment, 0.1)
                .with_aura_definition(0, 0),
            &model,
        )
        .expect("draw ModelSkin with instance-relative Fresnel direction")
        .hdr_scene_rgba
        .unwrap()
    };
    let mode3_aligned = render_mode3(0.0);
    let mode3_turned = render_mode3(std::f32::consts::FRAC_PI_2);
    assert!(
        mode3_aligned
            .iter()
            .zip(&mode3_turned)
            .filter(|(aligned, turned)| aligned[0] > turned[0] + 0.05)
            .count()
            > 20,
        "instance-relative FrsT=3 must change model pixels when the particle rotates"
    );

    let mut roll_model = model.clone();
    for vertex in &mut roll_model.meshes[0].vertices {
        vertex.normal = [1.0, 0.0, 0.0];
    }
    let render_billboard_aura = |mode, axis: &str, roll, msaa| {
        let mut attachment = mounts.clone();
        let particle = &mut attachment.attachments[0].data.file.particles[0];
        particle.rotation_direction_base = mode;
        let AvfxParticleData::ModelSkin(data) = &mut particle.data else {
            unreachable!()
        };
        data.fresnel_type = 3;
        data.fresnel_curve = constant(1.0);
        match axis {
            "x" => data.fresnel_rotation.y = Some(constant(std::f32::consts::FRAC_PI_2)),
            "y" => data.fresnel_rotation.x = Some(constant(std::f32::consts::FRAC_PI_2)),
            _ => unreachable!(),
        }
        data.color_begin.scale_rgb = Some(crate::assets::AvfxColorScaleRgb {
            r: Some(constant(0.0)),
            ..Default::default()
        });
        render_model_snapshot_with_options(
            ModelSnapshotOptions::new(format!(
                "aura-mode3-rbdt-{mode}-{axis}-roll-{roll}-msaa-{msaa}"
            ))
            .with_output_dir(model_skin_snapshot_dir())
            .with_viewport(96, 96)
            .with_camera(0.0, 0.0, 3.2, [0.0; 2])
            .with_render_options(ModelRenderOptions {
                camera_roll: roll,
                msaa_samples: msaa,
                ..Default::default()
            })
            .with_hdr_scene_capture()
            .with_model_vfx(attachment, 0.1)
            .with_aura_definition(0, 0),
            &roll_model,
        )
        .expect("draw ModelSkin with a rolled camera and instance-relative Fresnel")
        .hdr_scene_rgba
        .unwrap()
    };
    for msaa in [1, 4] {
        let rolled_screen = render_billboard_aura(5, "x", std::f32::consts::FRAC_PI_2, msaa);
        let rolled_camera = render_billboard_aura(6, "x", std::f32::consts::FRAC_PI_2, msaa);
        let rolled_y = render_billboard_aura(0, "y", std::f32::consts::FRAC_PI_2, msaa);
        let rolled_world_up = render_billboard_aura(0, "x", std::f32::consts::FRAC_PI_2, msaa);
        for actual in [&rolled_screen, &rolled_camera] {
            assert!(
                actual
                    .iter()
                    .zip(&rolled_y)
                    .all(|(a, b)| { a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3) }),
                "RBDT camera basis must match the fixed Fresnel axis at {msaa}x MSAA"
            );
        }
        for actual in [&rolled_screen, &rolled_camera] {
            assert!(
                actual
                    .iter()
                    .zip(&rolled_world_up)
                    .filter(|(a, b)| (a[0] - b[0]).abs() > 0.05)
                    .count()
                    > 20,
                "rolled Aura must differ from the world-up direction at {msaa}x MSAA"
            );
        }
    }

    let render_uvpd = |x, y, msaa| {
        let mut attachment = mounts.clone();
        let AvfxParticleData::ModelSkin(data) =
            &mut attachment.attachments[0].data.file.particles[0].data
        else {
            unreachable!()
        };
        data.fresnel_type = 0;
        data.uv_point_density.x = Some(constant(x));
        data.uv_point_density.y = Some(constant(y));
        render_model_snapshot_with_options(
            ModelSnapshotOptions::new(format!("aura-uvpd-{x}-{y}-msaa-{msaa}"))
                .with_output_dir(model_skin_snapshot_dir())
                .with_viewport(96, 96)
                .with_camera(0.0, 0.0, 3.2, [0.0; 2])
                .with_render_options(ModelRenderOptions {
                    msaa_samples: msaa,
                    ..Default::default()
                })
                .with_hdr_scene_capture()
                .with_model_vfx(attachment, 0.1)
                .with_aura_definition(0, 0),
            &model,
        )
        .expect("draw ModelSkin with authored triplanar weights")
        .hdr_scene_rgba
        .unwrap()
    };
    for msaa in [1, 4] {
        let axial = render_uvpd(1.0, 0.0, msaa);
        let diagonal = render_uvpd(0.6, 0.8, msaa);
        assert!(
            axial
                .iter()
                .zip(&diagonal)
                .filter(|(a, b)| a[0] > 0.4 && (b[0] / a[0] - 1.4).abs() < 0.08)
                .count()
                > 20,
            "UVPD diagonal weights must use Euclidean normalization at {msaa}x MSAA"
        );
    }
    let render_normal_weights = |normal: [f32; 3], name| {
        let mut normal_model = model.clone();
        for vertex in &mut normal_model.meshes[0].vertices {
            vertex.normal = normal;
        }
        let mut attachment = mounts.clone();
        let AvfxParticleData::ModelSkin(data) =
            &mut attachment.attachments[0].data.file.particles[0].data
        else {
            unreachable!()
        };
        data.fresnel_type = 0;
        render_model_snapshot_with_options(
            ModelSnapshotOptions::new(name)
                .with_output_dir(model_skin_snapshot_dir())
                .with_viewport(96, 96)
                .with_camera(0.0, 0.0, 3.2, [0.0; 2])
                .with_hdr_scene_capture()
                .with_model_vfx(attachment, 0.1)
                .with_aura_definition(0, 0),
            &normal_model,
        )
        .expect("draw ModelSkin with normal-derived triplanar weights")
        .hdr_scene_rgba
        .unwrap()
    };
    let normal_axial = render_normal_weights([1.0, 0.0, 0.0], "aura-normal-axial");
    let normal_diagonal = render_normal_weights([0.6, 0.8, 0.0], "aura-normal-diagonal");
    assert!(
        normal_axial
            .iter()
            .zip(&normal_diagonal)
            .filter(|(a, b)| a[0] > 0.4 && (b[0] / a[0] - 1.4).abs() < 0.08)
            .count()
            > 20,
        "normal-derived triplanar weights must match the client L2 normalization"
    );

    model.materials[0].color_table_rows = Some(vec![
        crate::render::ColorTableRowColors {
            diffuse: [1.; 3],
            emissive: [0., 0.456, 0.],
            roughness: 0.5,
            gloss_strength: 0.5,
            ..Default::default()
        };
        2
    ]);
    model.materials[0].index_texture = Some(0);
    model.textures = vec![test_texture(crate::render::ModelTextureKind::Index)];
    let render_mode = |cm, enabled, dynamic_green| {
        let mut attachment = mounts.clone();
        let AvfxParticleData::ModelSkin(data) =
            &mut attachment.attachments[0].data.file.particles[0].data
        else {
            unreachable!()
        };
        data.cm = cm;
        render_model_snapshot_with_options(
            ModelSnapshotOptions::new(format!(
                "aura-cm-{cm}-gate-{enabled}-dynamic-{dynamic_green}"
            ))
            .with_output_dir(model_skin_snapshot_dir())
            .with_viewport(96, 96)
            .with_hdr_scene_capture()
            .with_model_vfx(attachment, 0.1)
            .with_aura_definition(0, 0)
            .with_render_options(ModelRenderOptions {
                instance_env_parameter_w: f32::from(enabled),
                dynamic_emissive_color: [1.0, dynamic_green, 1.0],
                ..Default::default()
            }),
            &model,
        )
        .expect("draw Character Aura emissive combine mode")
        .hdr_scene_rgba
        .unwrap()
    };
    let replace_off = render_mode(0, false, 1.0);
    let add_off = render_mode(1, false, 1.0);
    assert!(
        replace_off
            .iter()
            .zip(&add_off)
            .all(|(a, b)| { a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3) })
    );
    let replace_on = render_mode(0, true, 1.0);
    let add_on = render_mode(1, true, 1.0);
    let brighter = replace_on
        .iter()
        .zip(&add_on)
        .filter(|(replace, add)| add[1] > replace[1] + 0.05)
        .count();
    assert!(
        brighter > 20,
        "bCM=1 must add existing emissive instead of replacing it"
    );
    let replace_dynamic = render_mode(0, true, 2.0);
    assert!(
        replace_on
            .iter()
            .zip(&replace_dynamic)
            .all(|(a, b)| { a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3) }),
        "bCM=0 at full strength must not retain dynamically scaled source emissive"
    );
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn aura_first_plane_uses_zy_model_position() {
    use crate::render::test_support::{ModelSnapshotOptions, render_model_snapshot_with_options};
    use crate::assets::{
        AvfxColorCurve, AvfxCurve, AvfxCurveKey, AvfxEmitter, AvfxEmitterItem, AvfxFile,
        AvfxParticle, AvfxParticleData, AvfxParticleDataModelSkin, AvfxParticleTexture,
        AvfxTimeline, AvfxTimelineItem, AvfxUvSet, EmitterType, ParticleType, VfxTextureRgba,
        ModelVfxAttachment, ModelVfxAttachments, ModelVfxData, ModelVfxModelTargets,
    };

    let constant = |value| AvfxCurve {
        keys: vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: 0.0,
            y: 0.0,
            z: value,
        }],
        ..Default::default()
    };
    let mut material = fallback_material();
    material.shader_package_name = Some("character.shpk".into());
    let mut mesh = test_mesh("normal", 0.0);
    mesh.path = "target.mdl#mesh0".into();
    for (vertex, position) in
        mesh.vertices
            .iter_mut()
            .zip([[-0.5, -0.5, 0.0], [0.5, -0.5, 0.0], [0.0, 0.5, 0.0]])
    {
        vertex.position = position;
        vertex.normal = [0.0, 0.0, 1.0];
    }
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![material],
        textures: Vec::new(),
        meshes: vec![mesh],
    };
    let mut mounts = ModelVfxAttachments {
        attachments: vec![ModelVfxAttachment {
            model_path: "target.mdl".into(),
            data: ModelVfxData {
                avfx_path: "aura-zy.avfx".into(),
                file: AvfxFile {
                    timelines: vec![AvfxTimeline {
                        binder_index: -1,
                        items: vec![AvfxTimelineItem {
                            enabled: true,
                            start_time: 0,
                            end_time: -1,
                            binder_index: -1,
                            effector_index: -1,
                            emitter_index: 0,
                            platform: 0,
                            clip_index: -1,
                        }],
                        ..Default::default()
                    }],
                    emitters: vec![AvfxEmitter {
                        emitter_type: Some(EmitterType::Point),
                        effector_index: -1,
                        create_count: constant(1.0),
                        create_interval: constant(100.0),
                        particle_items: vec![AvfxEmitterItem {
                            enabled: true,
                            target_index: 0,
                            parameter_link: -1,
                            create_probability: 100,
                            create_count: 1,
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    particles: vec![AvfxParticle {
                        particle_type: Some(ParticleType::ModelSkin),
                        collision_type: -1,
                        data: AvfxParticleData::ModelSkin(AvfxParticleDataModelSkin {
                            fresnel_type: 1,
                            aura_target: 2,
                            color_begin: AvfxColorCurve {
                                alpha: Some(constant(0.5)),
                                ..Default::default()
                            },
                            color_end: AvfxColorCurve {
                                alpha: Some(constant(0.5)),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                        uv_sets: vec![AvfxUvSet::default()],
                        texture_color2: Some(AvfxParticleTexture {
                            enabled: true,
                            texture_index: 0,
                            ..Default::default()
                        }),
                        ..Default::default()
                    }],
                    texture_paths: vec!["aura-zy.atex".into()],
                    ..Default::default()
                },
                textures: vec![None],
                ..Default::default()
            },
            ..Default::default()
        }],
        model_skin_targets: ModelVfxModelTargets {
            weapon: Some("target.mdl".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let AvfxParticleData::ModelSkin(data) = &mut mounts.attachments[0].data.file.particles[0].data
    else {
        unreachable!()
    };
    data.uv_point_density.x = Some(constant(1.0));

    let render = |name, left_red: u8, right_red: u8| {
        let mut attachment = mounts.clone();
        attachment.attachments[0].data.textures[0] = Some(VfxTextureRgba {
            width: 2,
            height: 2,
            rgba: [
                [left_red, 0, 0, 255],
                [right_red, 0, 0, 255],
                [left_red, 0, 0, 255],
                [right_red, 0, 0, 255],
            ]
            .into_iter()
            .flatten()
            .collect(),
            source_mip_count: 1,
            ..Default::default()
        });
        render_model_snapshot_with_options(
            ModelSnapshotOptions::new(name)
                .with_output_dir(model_skin_snapshot_dir())
                .with_viewport(96, 96)
                .with_hdr_scene_capture()
                .with_model_vfx(attachment, 0.1)
                .with_aura_definition(0, 0),
            &model,
        )
        .expect("draw ModelSkin with an asymmetric first-plane texture")
        .hdr_scene_rgba
        .unwrap()
    };
    let gradient = render("aura-zy-gradient", 0, 255);
    let constant = render("aura-zy-constant", 0, 0);
    let control = render("aura-zy-control", 255, 255);
    assert!(
        constant
            .iter()
            .zip(&control)
            .filter(|(a, b)| (a[0] - b[0]).abs() > 0.05)
            .count()
            > 20,
        "the asymmetric texture fixture must affect visible Aura pixels"
    );
    assert!(
        gradient
            .iter()
            .zip(&constant)
            .all(|(a, b)| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3)),
        "the first Aura plane must use (z, y), so constant z cannot sample the right column"
    );
}

#[test]
fn model_aura_uses_unskinned_position_in_projection() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    assert!(shader.contains("out.model_position = vec4<f32>(input.position, wetness);"));
    let aura = shader_fn_body(shader, "resolve_aura_surface_color");
    assert!(aura.contains("let position = input.model_position.xyz;"));
    assert!(aura.contains("bitcast<u32>(p[14].x)"));
    assert!(aura.contains("bitcast<u32>(p[14].z)"));
}

#[test]
fn model_aura_triplanar_weights_use_euclidean_length() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let aura = shader_fn_body(shader, "resolve_aura_surface_color");
    assert!(aura.contains("let weight_length = length(source_weights);"));
    assert!(aura.contains("source_weights / max(weight_length, 1e-6)"));
}

#[test]
fn model_aura_projection_uses_client_plane_axis_order() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let projection = shader_fn_body(shader, "aura_triplanar");
    for plane in ["position.zy", "position.xz", "position.xy"] {
        assert!(
            projection.contains(plane),
            "the client Aura projection must preserve {plane}"
        );
    }
}

#[test]
fn model_shader_applies_verified_tile_mip_bias_only_to_tile_arrays() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let tile = shader
        .split_once("fn resolve_tile_array")
        .and_then(|(_, rest)| rest.split_once("fn tile_array_layer"))
        .map(|(section, _)| section)
        .expect("tile array section");
    let detail = MaterialLayoutKind::EnvironmentBg(BgMap::Secondary)
        .source(false)
        .split_once("fn resolve_detail_array")
        .and_then(|(_, rest)| rest.split_once("\n}"))
        .map(|(section, _)| section)
        .expect("detail array section");

    for required in [
        "min(length(tile_matrix.xz), length(tile_matrix.yw)) * 0.0078125",
        "max(log2(max(matrix_scale, 1e-8)), 0.0)",
        "matrix_bias + material.tile_lod_params.x",
        "exp2(resolve_tile_lod_bias(extra.tile_matrix_a))",
        "exp2(resolve_tile_lod_bias(extra.tile_matrix_b))",
        "textureSampleGrad(tile_normal_array, linear_repeat",
        "textureSampleGrad(tile_orb_array, linear_repeat",
        "out.normal = normalize(mix(normal_a, normal_b, ramp_blend))",
        "out.orb = mix(",
    ] {
        assert!(
            shader.contains(required),
            "verified TileMipBiasOffset path must preserve {required}"
        );
    }
    assert_eq!(tile.matches("textureSampleGrad").count(),4);
    assert_eq!(detail.matches("textureSampleGrad").count(),4);
    assert!(
        !detail.contains("resolve_tile_lod_bias") && !detail.contains("material.tile_lod_params"),
        "TileMipBiasOffset must not expand to the BG detail array samplers"
    );
}

#[test]
fn model_shader_uses_camera_aware_energy_conserving_metal_lighting() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let surface_output = shader_fn_body(shader, "resolve_surface_output");

    for required in [
        "let view = resolve_view_direction(input.world_position);",
        "let f0 = mix(select(dielectric_f0, vec3<f32>(0.04), typed)",
        "* (1.0 - metalness)",
        "studio_environment(reflection, roughness)",
        "hemisphere_irradiance(normal, view)",
    ] {
        assert!(
            surface_output.contains(required),
            "surface lighting must preserve {required}"
        );
    }
    assert!(
        !surface_output.contains("light + vec3<f32>(0.0, 0.0, 1.0)"),
        "surface lighting must not use a fixed camera direction"
    );
}

#[test]
fn model_shader_applies_normal_light_once_per_direct_term() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let surface_output = shader_fn_body(shader, "resolve_surface_output");
    let direct_diffuse = surface_output
        .split_once("let key_irradiance")
        .and_then(|(_, rest)| rest.split_once("let ggx_direct_specular"))
        .map(|(section, _)| section)
        .expect("direct diffuse section");
    let direct_specular = surface_output
        .split_once("let ggx_direct_specular")
        .and_then(|(_, rest)| rest.split_once("let legacy_direct_lobe"))
        .map(|(section, _)| section)
        .expect("direct specular section");
    assert_eq!(
        direct_diffuse.matches("diffuse_term").count(),
        1,
        "direct diffuse must consume the resolved diffuse term exactly once"
    );
    assert_eq!(
        direct_specular.matches("spec_nl").count(),
        1,
        "direct specular must multiply the GGX BRDF by NdotL exactly once"
    );
}

#[test]
fn model_shader_consumes_only_color_table_specular_alpha_as_anisotropy() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    for required in [
        "specular: vec4<f32>",
        "clamp(samples.specular.a, 0.0, 1.0)",
        "material.sheen_sphere_params.z > 0.5",
        "fn ggx_anisotropic_distribution",
        "let anisotropy_frame = resolve_anisotropy_frame(input, normal);",
    ] {
        assert!(
            shader.contains(required),
            "anisotropy path must preserve {required}"
        );
    }
}

#[test]
fn model_material_visibility_and_wind_require_runtime_inputs() {
    let options = ModelRenderOptions::default();
    assert_eq!(options.ambient_visibility, 1.0);
    assert_eq!(options.material_wind, [0.0; 3]);
    let bad = ModelRenderOptions {
        ambient_visibility: f32::NAN,
        material_wind: [1., f32::INFINITY, 2.],
        ..options
    }
    .normalized();
    assert_eq!(bad.ambient_visibility, 1.);
    assert_eq!(bad.material_wind, [1., 0., 2.]);
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    assert!(shader.contains("input.color1.r * input.color1.r"));
    assert!(shader.contains("material.surface_params.x"));
}

#[test]
fn character_cloth_uses_view_normal_and_selected_sphere_layer() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let cloth = shader_fn_body(shader, "character_cloth_lighting");
    assert!(cloth.contains("extra.sheen.rgb"));
    assert!(cloth.contains("dot(normal, camera.view_right.xyz)"));
    assert!(cloth.contains("sample_sphere("));
    assert!(shader.contains("select(a.sphere.x, b.sphere.x, pair.weight > 0.5)"));
}

#[test]
fn equipment_crest_storage_indexes_its_own_linear_mips() {
    let mut crest = test_texture(ModelTextureKind::BaseColor);
    crest.width = 2;
    crest.rgba = vec![255, 0, 0, 255, 0, 0, 255, 0];
    let mut bytes = Vec::new();
    append_crest_storage(&mut bytes, &crest);
    assert_eq!(bytes.len() as u64, crest_storage_size(&crest));
    let words: &[u32] = bytemuck::cast_slice(&bytes);
    assert_eq!(&words[..5], &[2, 3, 9, 2, 1]);
    assert_eq!(&words[5..9], &[0x00003c00, 0x3c000000, 0, 0x00003c00]);
    assert_eq!(&words[9..11], &[1, 1]);
    let red = f16::from_bits(words[11] as u16).to_f32();
    assert!((red - 0.5).abs() < 0.005);
}

#[test]
fn crest_replacement_targets_selected_equipment_and_restores_default_asset() {
    let mut housing = fallback_material();
    housing.shader_package_name = Some("bgcrestchange.shpk".into());
    let mut model = crate::assets::ModelAsset {
        materials: vec![housing, fallback_material(), fallback_material()],
        ..Default::default()
    };
    let original = model.clone();
    let mut texture = test_texture(crate::assets::ModelTextureKind::BaseColor);
    model.set_company_crest(Some(texture.clone()), &[1]);
    assert_eq!(model.materials[0].crest_texture, Some(0));
    assert_eq!(model.materials[1].crest_texture, Some(0));
    assert_eq!(model.materials[2].crest_texture, None);
    texture.rgba = vec![255, 0, 0, 255];
    model.set_company_crest(Some(texture), &[2]);
    assert_eq!(model.textures.len(), 1);
    assert_eq!(model.textures[0].rgba, [255, 0, 0, 255]);
    assert_eq!(model.materials[1].crest_texture, None);
    assert_eq!(model.materials[2].crest_texture, Some(0));
    model.set_company_crest(None, &[]);
    assert_eq!(model, original);
}

#[test]
fn toon_bands_require_opt_in_and_clamp_the_number_of_levels() {
    let mut material = fallback_material();
    material.shader_package_name = Some("character.shpk".into());
    material.outline_width = 0.01;
    for (request, expected) in [(0, 0.), (1, 2.), (4, 4.), (255, 8.)] {
        material.toon_bands = request;
        let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
        assert_eq!(material_toon_params(&material, prepared)[3], expected);
        assert_eq!(prepared.unsupported_inputs.outline_composition, request == 0);
    }
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn toon_diffuse_curve_has_three_plateaus_across_interpolated_normals() -> anyhow::Result<()> {
    use crate::render::test_support::{render_model_snapshot_with_options, ModelSnapshotOptions};
    let mut material = fallback_material();
    material.toon_bands = 3;
    material.toon_reflection_scale = 0.;
    material.diffuse_color = [1.; 3];
    let mut mesh = test_mesh("normal", 0.);
    for (v, (position, normal)) in mesh.vertices.iter_mut().zip([
        ([-1., -1., 0.], [0.75, -0.55, 0.36]),
        ([1., -1., 0.], [-0.45, 0.65, 0.65]),
        ([0., 1., 0.], [0., 0., 1.]),
    ]) {
        v.position = position;
        v.normal = normal;
    }
    let dir = tempfile::tempdir()?;
    let options = ModelSnapshotOptions::new("toon-curve")
        .with_output_dir(dir.path()).with_viewport(128, 128)
        .with_camera(0., 0., 3., [0.; 2]).with_hdr_scene_capture()
        .with_render_options(ModelRenderOptions {
            ambient_intensity: 0., bloom: false, ..Default::default()
        });
    let model = crate::render::ModelData {
        bounds: Default::default(), materials: vec![material], textures: vec![], meshes: vec![mesh],
    };
    let snapshot = render_model_snapshot_with_options(options, &model)?;
    let pixels = snapshot.hdr_scene_rgba.unwrap();
    let background = pixels[0][0];
    let mut counts = std::collections::BTreeMap::new();
    for p in pixels.iter().filter(|p| p[0] != background) {
        *counts.entry((p[0] * 1000.).round() as i32).or_insert(0) += 1;
    }
    let plateaus: Vec<_> = counts.iter().filter(|(_, n)| **n > 60).map(|(v, _)| *v).collect();
    assert_eq!(plateaus.len(), 3, "red-channel plateaus: {plateaus:?}");
    assert!((plateaus[1] * 2 - plateaus[0] - plateaus[2]).abs() < 5);
    Ok(())
}

#[test]
fn model_shader_composes_colortable_lighting_fields_independently() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let surface_output = shader_fn_body(shader, "resolve_surface_output");

    // MeddleTools character topology keeps modern Roughness independent
    // of GlossStrength. Installed Legacy DXBC separately proves its MRT
    // exp2(-Gloss/15) parameterization. Installed character/legacy DXBC
    // consumes raw SpecularStrength through a direct mul, so it must not
    // be clamped before composition; the final physical F0 is bounded
    // separately.
    assert!(
        !surface_output.contains("mix(1.0, 0.68, gloss_strength)"),
        "roughness must not be scaled by GlossStrength"
    );
    assert!(
        !surface_output.contains("mix(0.025, 0.10, specular_strength)"),
        "SpecularStrength must not remap to an arbitrary F0 range"
    );
    for required in [
        "var legacy_gloss_roughness = exp2(-max(surface.properties.z, 0.0) / 15.0);",
        "let roughness_source = select(surface.properties.y, legacy_gloss_roughness, material.properties.x > 0.5 && material.family_params.x > 0.5)",
        "let uses_legacy_colortable = material.properties.x > 0.5 && material.family_params.x > 0.5;",
        "let dry_roughness = clamp(roughness_source, 0.06, 1.0);",
        "let specular_strength = max(surface.properties.w, 0.0);",
        "let colortable_specular_mask = select(1.0, clamp(surface.mask.r, 0.0, 1.0), uses_colortable_specular_mask) * surface.tile_specular_scale;",
        "let specular_weight = specular_strength * colortable_specular_mask;",
        "preview_f0_specular_weight = vec3<f32>(colortable_specular_mask);",
        "legacy_specular_mode < 1.5 && material.params.w > 0.5",
        "preview_f0_specular_weight = surface.mask * surface.mask * surface.tile_specular_scale;",
        "preview_f0_specular_weight = vec3<f32>(0.08 * surface.tile_specular_scale);",
        "let uses_colortable_specular_mask = material.properties.x > 0.5 && legacy_specular_mode < 0.5;",
        "surface.material_specular * preview_f0_specular_weight",
        "let specular_mask = clamp(resolve_specular_mask_factor(surface.mask.r), 0.0, 1.35);",
    ] {
        assert!(
            surface_output.contains(required),
            "surface lighting must preserve the verified composition: {required}"
        );
    }
    assert!(
        !surface_output.contains("clamp(surface.properties.w, 0.0, 1.0)"),
        "installed raw SpecularStrength must survive until the final F0 bound"
    );
    let material_properties = shader
        .split_once("fn resolve_material_properties")
        .and_then(|(_, rest)| rest.split_once("fn resolve_specular_mask_factor"))
        .map(|(section, _)| section)
        .expect("material properties section");
    assert!(
        !material_properties.contains("mask.r * 1.35"),
        "specular strength must compose with mask.R directly, without an empirical factor"
    );
    assert!(
        material_properties
            .contains("let specular_strength = mix(1.0, mask.r, material.params.w);"),
        "mask fallback must keep the verified specular strength composition"
    );
    let specular_mask_factor = shader_fn_body(shader, "resolve_specular_mask_factor");
    assert!(
        specular_mask_factor.contains("return mask_red * mask_red;")
            && specular_mask_factor.contains("return 1.0;")
            && !specular_mask_factor.contains("1.35")
            && !specular_mask_factor.contains("material.params.w"),
        "only verified legacy Compatibility Mask may add a second mask-R factor"
    );
    assert!(
        !surface_output.contains(
            "select(\n            resolve_specular_mask_factor(surface.mask.r),\n            1.0,\n            material.properties.x > 0.5,"
        ),
        "ColorTable properties must not disable the verified legacy Default/Mask permutation"
    );
}

#[test]
fn model_shader_uses_proven_legacy_camera_reflection_lobe() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let output = shader_fn_body(shader, "resolve_surface_output");
    assert!(
        output.contains("legacy_reflection_lobe(normal, view, light, legacy_directional_gloss(")
    );
    assert!(output.contains(
        "legacy_camera_reflection_lobe(normal, input.world_position, surface.properties.z, joint_data.camera_offset_scale.xyz)"
    ));
    assert!(shader.contains("mix(-15.0 * log2(clamp(g, 0.002, 0.99)), 10.0, wetness * wetness)"));
    let lobe = shader
        .split_once("fn legacy_reflection_lobe")
        .and_then(|(_, rest)| rest.split_once("fn ggx_anisotropic_distribution"))
        .map(|(section, _)| section)
        .expect("Legacy camera-reflection lobe section");
    for required in [
        "+ offset;",
        "let reflected_view = reflect(-view, normal);",
        "let normal_light = clamp(dot(normal, light), 0.0, 1.0);",
        "let visibility = min(3.0 - 3.0 * one_minus_light * one_minus_light, 1.0);",
        "let reflection_light = clamp(dot(reflected_view, light), 0.0, 1.0);",
        "return visibility * pow(reflection_light, max(gloss_strength, 0.0));",
    ] {
        assert!(
            lobe.contains(required),
            "Legacy lobe must retain installed DXBC formula: {required}"
        );
    }
    assert!(shader.contains("material.properties.x > 0.5 && material.family_params.x > 0.5;"));
}

#[test]
fn model_shader_applies_bg_uv_scales_only_to_bg_textures() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_bg.wgsl"));
    // 六个可缩放采样点直乘 uv_scale(mask/emissive/material map 不缩放)。
    for required in [
        "resolve_uv(input, material.uv_sources0.x, material.uv_scroll_masks0.x) * material.uv_scale_a.xy",
        "resolve_uv(input, material.uv_sources0.y, material.uv_scroll_masks0.y) * material.uv_scale_b.xy",
        "resolve_uv(input, material.uv_sources2.x, material.uv_scroll_masks2.x) * material.uv_scale_a.zw",
        "resolve_uv(input, material.uv_sources2.y, material.uv_scroll_masks2.y) * material.uv_scale_b.zw",
        "resolve_uv(input, material.uv_sources2.z, material.uv_scroll_masks2.z) * material.uv_scale_c.zw",
        "resolve_uv(input, material.uv_sources1.y, material.uv_scroll_masks1.y) * material.uv_scale_c.xy",
    ] {
        assert!(
            shader.contains(required),
            "bg uv scale must apply: {required}"
        );
    }
}

#[test]
fn model_shader_irise_ring_follows_dxbc_ps6_ps3_semantics() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_organic.wgsl"));
    let family = shader_fn_body(shader, "resolve_character_family_base");
    // 分侧：顶点色 G>0.5 选右眼色（单眼材质双眼共享）。
    for required in [
        "let is_right = input.color.g > 0.5;",
        "select(material.character_left_iris.rgb, material.character_right_iris.rgb, is_right)",
        "mix(white_eye, iris_color, clamp(samples.mask.b, 0.0, 1.0))",
        "material.iris_white_eye.rgb * mix(vec3<f32>(1.0), material.character_skin.rgb, skin_blend)",
        "clamp(samples.mask.r, 0.0, 1.0) * saturate(material.iris_white_eye.a)",
    ] {
        assert!(
            family.contains(required),
            "iris eye tint must match iris.shpk DXBC: {required}"
        );
    }
    // 角膜环：中心-半宽软环带 + 敖龙 band^4 / 材质覆写 band^2 + 同时混合 albedo 与 emissive。
    for required in [
        "let d = length(input.uv0 - vec2<f32>(0.5, 0.5));",
        "let mid = 0.5 * (radius.x + radius.y);",
        "let half_w = 0.5 * (radius.y - radius.x);",
        "let sd = d - mid;",
        "let band = select(t_out, t_in, sd < 0.0);",
        "let band2 = band * band;",
        "let has_override = material.iris_ring_b.w > 0.5;",
        "select(material.iris_ring_a.w, material.iris_ring_b.z, is_right)",
        "let ring_weight = band2 * select(band2, 1.0, has_override) * ring_enable;",
        "color = mix(color, material.iris_ring_color.rgb, ring_weight);",
        "*ring_emission += material.iris_ring_color.rgb * (ring_weight * max(material.iris_ring_a.x, 0.0));",
    ] {
        assert!(
            family.contains(required),
            "iris ring must implement PS6/PS3 soft band: {required}"
        );
    }
    // 环发射进最终颜色（emissive=0 时仅混暗边不发光），并在 iris 变体按 iris.3:505-554 乘环境光自适应倍率。
    assert!(
        shader.contains("+ ring_emission;"),
        "ring emission must be additive in Final"
    );
    let iris_shader = include_str!(concat!(env!("OUT_DIR"), "/model_iris.wgsl"));
    assert!(
        iris_shader.contains("1.0 + 9.0 * saturate((iris_amb_luma - 0.02) * 3.57142854)"),
        "iris.3 must apply 1x..10x ambient luminance multiplier to ring emission"
    );
    assert!(
        family.contains("if material.iris_ring_color.a > 0.5 {"),
        "ring must be gated by the uniform enable flag"
    );
}

#[test]
fn model_shader_uses_emissive_texture_or_fallback_without_empirical_gates() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let emissive = shader
        .split_once("fn resolve_emissive")
        .and_then(|(_, rest)| rest.split_once("fn resolve_shader_diffuse_tint"))
        .map(|(section, _)| section)
        .expect("emissive resolve section");
    for required in [
        "let material_emissive = material.emissive_color.rgb;",
        "let is_bg = material.feature_params.w > 0.5;",
        "let shader_emissive = select(",
        "vec3<f32>(0.0)",
        "let texture_presence = material.emissive_color.a;",
        "let texture_emissive = emissive_tex * texture_presence;",
        "let bg_emissive = base_color * base_color * material_emissive * normal_alpha;",
        "material.feature_params.w > 0.5",
        "return texture_emissive + fallback_emissive + shader_emissive;",
    ] {
        assert!(
            emissive.contains(required),
            "emissive source boundary must preserve {required}"
        );
    }
    assert!(
        shader.contains("resolve_emissive(samples.emissive, out.base, samples.normal.a)"),
        "BG emissive must receive the resolved base color and normal alpha"
    );
    for unsupported_formula in [
        "smoothstep",
        "mask.b",
        "vertex_alpha",
        "shader_multi_emissive",
        "texture_luma",
        "clamp",
    ] {
        assert!(
            !emissive.contains(unsupported_formula),
            "emissive must not reintroduce empirical gate {unsupported_formula}"
        );
    }
}

#[test]
fn model_shader_scales_only_character_colortable_emissive_by_lit_luminance() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let surface = shader_fn_body(shader, "resolve_surface_output");
    for required in [
        "out.emissive_texture_term = samples.emissive * material.emissive_color.a;",
        "out.emissive_texture_term * camera.dynamic_emissive_color.rgb",
        "let uses_character_colortable_emissive_scale = material.properties.x > 0.5 && material.family_params.y > 0.5;",
        "let lit_luminance = dot(lit, vec3<f32>(0.29891, 0.58661, 0.11448));",
        "select(1.0, max(lit_luminance, 1.0), uses_character_colortable_emissive_scale)",
        "var unscaled_emissive = surface.emissive - surface.emissive_texture_term;",
        "select(surface.emissive_texture_term, surface.color_table_emissive, uses_character_colortable_emissive_scale)",
        "let color = lit + unscaled_emissive + ring_emission;",
        "source_emissive * color_table_emissive_scale)",
        "let color_layers = dissolve_color(dissolve_state, aura.main, aura.emissive);",
        "out.color = vec4<f32>(color_layers.main + color_layers.emissive, surface.alpha);",
    ] {
        assert!(
            shader.contains(required) || surface.contains(required),
            "Character ColorTable emissive must retain installed Final formula: {required}"
        );
    }
    assert!(
        !surface.contains("surface.emissive * color_table_emissive_scale"),
        "static/shader emissive must not inherit the ColorTable-only luminance scale"
    );
}

#[test]
fn model_aura_emissive_keeps_runtime_gate_and_combine_modes() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let aura = shader_fn_body(shader, "resolve_aura_surface_color");
    for required in [
        "camera.instance_env_parameter.x > 0.0",
        "mix(p[3].y, p[3].z, fresnel) * p[15].x",
        "mix(original_emissive, aura_rgb, emission_strength)",
        "original_emissive + aura_rgb * emission_strength",
        "i32(p[15].z) != 0",
    ] {
        assert!(
            aura.contains(required),
            "Aura emissive must preserve {required}"
        );
    }
    assert!(!aura.contains("aura_texture_alpha * emission_strength"));
}

#[test]
fn model_shader_does_not_invent_generic_multi_diffuse_mask_blending() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let generic_tint = shader
        .split_once("fn resolve_shader_diffuse_tint")
        .and_then(|(_, rest)| rest.split_once("fn resolve_lightshaft_color"))
        .map(|(section, _)| section)
        .expect("generic shader tint section");
    assert!(
        generic_tint.contains("return material.shader_diffuse_color.rgb;")
            && !generic_tint.contains("shader_multi_diffuse_color")
            && !generic_tint.contains("clamp")
            && !generic_tint.contains("smoothstep")
            && !generic_tint.contains("mask.r")
            && !generic_tint.contains("0.35"),
        "generic Final must not invent a mask-R formula for g_MultiDiffuseColor"
    );
    assert!(
        shader.contains("let secondary_diffuse = samples.secondary_base.rgb * detail_array.secondary_tint;")
            && shader.contains("secondary_diffuse * material.shader_multi_diffuse_color.rgb"),
        "verified BG secondary-base mix must retain g_MultiDiffuseColor"
    );
}

#[test]
fn model_shader_preserves_verified_water_deep_color_as_linear_hdr() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_water.wgsl"));
    let surface = shader
        .split_once("fn resolve_surface_state")
        .and_then(|(_, rest)| rest.split_once("fn fresnel_schlick"))
        .map(|(section, _)| section)
        .expect("surface state section");
    assert!(
        surface.contains("material.water_deep_color.rgb,")
            && !surface.contains("clamp(material.water_deep_color"),
        "verified water deep color must not be clipped by a preview-only range"
    );
}

#[test]
fn model_shader_applies_verified_bg_detail_composition_in_final() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_bg_debug.wgsl"));
    let surface = shader
        .split_once("fn resolve_surface_state")
        .and_then(|(_, rest)| rest.split_once("fn resolve_surface_output"))
        .map(|(section, _)| section)
        .expect("surface state section");
    let normal = shader
        .split_once("fn resolve_normal")
        .and_then(|(_, rest)| rest.split_once("fn resolve_uv"))
        .map(|(section, _)| section)
        .expect("normal resolution section");

    assert!(
        surface.contains("detail_array.primary_tint")
            && surface.contains("detail_array.secondary_tint")
            && normal.contains("blend_rnm_normal(scaled_primary, detail_array.primary_normal)")
            && normal.contains("blend_rnm_normal(scaled_secondary, detail_array.secondary_normal)")
            && shader.contains("detail_color_strength"),
        "Final surface/normal path must use retail bg.shpk PS972/974/976 RNM + detail color tint"
    );
    for empirical_constant in ["* 0.22", "* 0.14", "0.32", "0.073", "* 0.65"] {
        assert!(
            !surface.contains(empirical_constant) && !normal.contains(empirical_constant),
            "detail composition must not restore empirical constant {empirical_constant}"
        );
    }
    for debug_sample in [
        "color = detail_array.diffuse",
        "color = detail_array.normal",
    ] {
        assert!(
            shader.contains(debug_sample),
            "detail array sampling must remain directly inspectable via {debug_sample}"
        );
    }
}

#[test]
fn model_shader_keeps_unverified_alpha_shaping_out_of_final() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let alpha = shader
        .split_once("fn resolve_surface_alpha")
        .and_then(|(_, rest)| rest.split_once("fn ordered_dither_threshold"))
        .map(|(section, _)| section)
        .expect("surface alpha section");
    assert!(
        !shader.contains("fn resolve_alpha_shaping")
            && !alpha.contains("material.alpha_params.x")
            && !alpha.contains("material.alpha_params.y")
            && !alpha.contains("pow("),
        "g_AlphaAperture/g_AlphaOffset must not alter Final without a verified formula"
    );
}

#[test]
fn model_shader_orients_two_sided_normals_toward_the_viewer() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_bg.wgsl"));
    let resolve_normal = shader
        .split_once("fn resolve_normal")
        .and_then(|(_, rest)| rest.split_once("\nfn resolve_uv"))
        .map(|(section, _)| section)
        .expect("resolve_normal section");

    assert!(
        !resolve_normal.contains("front_facing"),
        "resolve_normal must not derive two-sided orientation from triangle winding"
    );
    assert!(
        !resolve_normal.contains("face_sign"),
        "resolve_normal must not keep a winding-based face sign"
    );
    for required in [
        "orient_geometric_normal_toward_viewer(input.normal, view)",
        "orient_geometric_normal_toward_viewer(input.normal1, view)",
    ] {
        assert!(
            resolve_normal.contains(required),
            "every world-space normal path must apply {required}"
        );
    }
    for required in [
        "fn resolve_view_direction(world_position: vec3<f32>) -> vec3<f32>",
        "camera.camera_position.xyz - world_position",
        "vertex_normal: vec3<f32>, view: vec3<f32>",
        "select(-1.0, 1.0, dot(normal, view) >= 0.0)",
    ] {
        assert!(
            shader.contains(required),
            "two-sided orientation helper must contain {required}"
        );
    }
    let fs_main = shader_fn_body(shader, "fs_main");
    assert!(
        !fs_main.contains("front_facing"),
        "fs_main must not plumb triangle winding into surface state"
    );
}

#[test]
fn post_pipeline_uses_hdr_intermediates_and_tone_mapped_compose() {
    assert_eq!(
        POST_FORMAT,
        wgpu::TextureFormat::Rgba16Float,
        "scene/bright intermediates must keep HDR values above 1.0 until composition"
    );

    let shader = include_str!(concat!(env!("OUT_DIR"), "/postprocess.wgsl"));
    let compose = shader
        .split_once("fn compose_fs")
        .and_then(|(_, rest)| rest.split_once("fn tonemap_lut"))
        .map(|(section, _)| section)
        .expect("compose section");
    for required in [
        "let exposure = post.params.y;",
        "tonemap_lut(color)",
        "if post.params.z > 0.5",
    ] {
        assert!(
            compose.contains(required),
            "compose pass must contain {required}"
        );
    }
    let encode_call_count = compose.matches("linear_to_srgb_channel(color.").count();
    assert_eq!(
        encode_call_count, 3,
        "compose must encode RGB exactly once inside the non-sRGB branch"
    );
    assert!(
        shader.contains("fn tonemap_lut(input_color: vec3<f32>) -> vec3<f32>"),
        "compose must use the retail luminance LUT"
    );
}

#[test]
fn brightpass_and_starblur_use_weighted_scene_highlights() {
    assert_eq!(BLOOM_THRESHOLD, 2.5 / 255.);
    let shader = include_str!(concat!(env!("OUT_DIR"), "/postprocess.wgsl"));
    for required in [
        "sqrt(color) * weight",
        "mean >= post.params.z",
        "bloom_tap(uv + offset) + bloom_tap(uv - offset)",
        "starblur(input.uv)",
    ] {
        assert!(
            shader.contains(required),
            "bloom pass must contain {required}"
        );
    }
    let model_shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    assert!(
        !model_shader.contains("bright"),
        "material shader must not own bright-pass extraction anymore"
    );
    assert!(
        !model_shader.contains("highlight"),
        "material shader must not embed highlight extraction constants"
    );
}

#[test]
fn game_output_gamma_has_an_exact_neutral_slider() {
    let mut o = ModelRenderOptions::default();
    assert_eq!(o.output_gamma(), 0.);
    o.output_color_mode = OutputColorMode::GameSqrtUnorm;
    assert_eq!(o.output_gamma(), 1.);
    for (slider, expected) in [(0, 1.2), (60, 0.96), (100, 0.8), (255, 0.8)] {
        o.gamma_slider = slider;
        assert!((o.output_gamma() - expected).abs() < 1e-6);
    }
}

#[test]
fn compose_post_params_encode_exactly_once_for_the_target_format() {
    let srgb = compose_post_params(0.68, wgpu::TextureFormat::Rgba8UnormSrgb);
    assert_eq!(
        srgb,
        [0.68, DEFAULT_EXPOSURE, 0.0, 0.0],
        "sRGB targets encode on write; the shader must not encode again"
    );
    let linear = compose_post_params(0.68, wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(
        linear,
        [0.68, DEFAULT_EXPOSURE, 1.0, 0.0],
        "non-sRGB targets need the shader-side sRGB encode"
    );
}

#[test]
fn transparent_triangles_sort_back_to_front_without_moving_opaque() {
    let batches = vec![
        test_batch(0, PreparedRenderPass::Opaque, [0.0, 0.0, 100.0]),
        test_batch(1, PreparedRenderPass::Transparent, [0.0, 0.0, -2.0]),
        test_batch(2, PreparedRenderPass::Glass, [0.0, 0.0, 3.0]),
        test_batch(3, PreparedRenderPass::Cutout, [0.0, 0.0, -100.0]),
        test_batch(4, PreparedRenderPass::AdditiveLightShaft, [0.0, 0.0, 200.0]),
    ];

    let sorted = sorted_scene_transparent_batches(&[&batches], 0.0, 0.0);

    assert_eq!(
        sorted
            .draws
            .iter()
            .map(|draw| batches[draw.batch_index].material_slot)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    assert_eq!(sorted.indices[0], vec![3, 4, 5, 6, 7, 8]);
}

#[test]
fn transparent_triangles_reverse_order_with_the_camera() {
    let mut batch = test_batch(0, PreparedRenderPass::Transparent, [0.0; 3]);
    batch.transparent_triangles = vec![
        TransparentTriangle {
            indices: [0, 1, 2],
            center: [0.0, 0.0, 3.0],
        },
        TransparentTriangle {
            indices: [3, 4, 5],
            center: [0.0, 0.0, -2.0],
        },
    ];

    let front = sorted_scene_transparent_batches(&[std::slice::from_ref(&batch)], 0.0, 0.0);
    let back =
        sorted_scene_transparent_batches(&[std::slice::from_ref(&batch)], std::f32::consts::PI, 0.0);

    assert_eq!(front.indices[0], vec![3, 4, 5, 0, 1, 2]);
    assert_eq!(back.indices[0], vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(front.draws.len(), 1);
    assert_eq!(front.draws[0].index_count, 6);
}

#[test]
fn transparent_sort_merges_only_adjacent_batch_runs() {
    let mut first = test_batch(0, PreparedRenderPass::Transparent, [0.0; 3]);
    first.transparent_triangles = vec![
        TransparentTriangle {
            indices: [0, 1, 2],
            center: [0.0, 0.0, -3.0],
        },
        TransparentTriangle {
            indices: [6, 7, 8],
            center: [0.0, 0.0, 3.0],
        },
    ];
    let mut second = test_batch(1, PreparedRenderPass::Glass, [0.0; 3]);
    second.transparent_triangles = vec![TransparentTriangle {
        indices: [3, 4, 5],
        center: [0.0, 0.0, 0.0],
    }];

    let sorted = sorted_scene_transparent_batches(&[&[first, second]], 0.0, 0.0);

    assert_eq!(sorted.indices[0], vec![0, 1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(
        sorted.draws,
        vec![
            SceneTransparentDraw {
                instance_index: 0,
                batch_index: 0,
                index_start: 0,
                index_count: 3,
                static_indices: false,
            },
            SceneTransparentDraw {
                instance_index: 0,
                batch_index: 1,
                index_start: 3,
                index_count: 3,
                static_indices: false,
            },
            SceneTransparentDraw {
                instance_index: 0,
                batch_index: 0,
                index_start: 6,
                index_count: 3,
                static_indices: false,
            },
        ]
    );
}

#[test]
fn transparent_triangle_metadata_uses_global_indices_and_centroids() {
    let vertices = vec![
        test_vertex([0.0, 0.0, 0.0]),
        test_vertex([3.0, 0.0, 0.0]),
        test_vertex([0.0, 6.0, 0.0]),
    ];

    assert_eq!(
        transparent_triangles(&vertices, &[0, 1, 2], 10, [0.0; 3]),
        vec![TransparentTriangle {
            indices: [10, 11, 12],
            center: [1.0, 2.0, 0.0],
        }]
    );
}

#[test]
fn transformed_transparency_depth_preserves_source_order_on_ties() {
    let batch = test_batch(0, PreparedRenderPass::Transparent, [1., 0., 0.]);
    let batches = [std::slice::from_ref(&batch); 3];
    let matrices = [glam::Mat4::IDENTITY, glam::Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2), glam::Mat4::IDENTITY];
    let sorted = sorted_scene_transformed_batches(&batches, -glam::Vec3::Z, |_, _| true,
        |index, _, _, center| matrices[index].transform_point3(center));
    assert_eq!(sorted.draws.iter().map(|d| d.instance_index).collect::<Vec<_>>(), [1, 0, 2]);
}

#[test]
fn scene_transparent_sort_interleaves_instances_globally_by_depth() {
    // 实例 0（身体，前景透明）与实例 1（装备，背景透明）深度交错：全局序必须
    // 跨实例穿插，而不是先画完一个实例再画另一个。
    let mut body = test_batch(0, PreparedRenderPass::Transparent, [0.0; 3]);
    body.transparent_triangles = vec![
        TransparentTriangle {
            indices: [0, 1, 2],
            center: [0.0, 0.0, -1.0],
        },
        TransparentTriangle {
            indices: [3, 4, 5],
            center: [0.0, 0.0, 3.0],
        },
    ];
    let mut gear = test_batch(1, PreparedRenderPass::Transparent, [0.0; 3]);
    gear.transparent_triangles = vec![
        TransparentTriangle {
            indices: [0, 1, 2],
            center: [0.0, 0.0, 1.0],
        },
        TransparentTriangle {
            indices: [3, 4, 5],
            center: [0.0, 0.0, -3.0],
        },
    ];

    let sorted = sorted_scene_transparent_batches(&[&[body], &[gear]], 0.0, 0.0);

    // yaw=0 时视线朝 -Z：远处（z=-3）先画，近处（z=3）后画，两实例交替。
    assert_eq!(
        sorted
            .draws
            .iter()
            .map(|draw| (draw.instance_index, draw.batch_index))
            .collect::<Vec<_>>(),
        vec![(1, 0), (0, 0), (1, 0), (0, 0)]
    );
    // 每实例索引流按全局深度序写入自己的缓冲（实例 0：z=-1 先于 z=3；
    // 实例 1：z=-3 先于 z=1）。
    assert_eq!(sorted.indices[0], vec![0, 1, 2, 3, 4, 5]);
    assert_eq!(sorted.indices[1], vec![3, 4, 5, 0, 1, 2]);
    // 全局绘制的段序与各实例索引流一一对应。
    let body_draws = sorted
        .draws
        .iter()
        .filter(|draw| draw.instance_index == 0)
        .collect::<Vec<_>>();
    assert_eq!(body_draws[0].index_start, 0);
    assert_eq!(body_draws[1].index_start, 3);
}

#[test]
fn scene_transparent_sort_skips_opaque_and_merges_adjacent_runs() {
    let mut body_opaque = test_batch(0, PreparedRenderPass::Opaque, [0.0, 0.0, -50.0]);
    body_opaque.transparent_triangles = Vec::new();
    let mut gear = test_batch(1, PreparedRenderPass::Glass, [0.0; 3]);
    gear.transparent_triangles = vec![
        TransparentTriangle {
            indices: [0, 1, 2],
            center: [0.0, 0.0, 2.0],
        },
        TransparentTriangle {
            indices: [3, 4, 5],
            center: [0.0, 0.0, 1.0],
        },
    ];

    let sorted = sorted_scene_transparent_batches(&[&[body_opaque], &[gear]], 0.0, 0.0);

    // 不透明批次不参与排序；同实例同批次的相邻段合并成一段。
    assert_eq!(sorted.indices[0], Vec::<u32>::new());
    assert_eq!(sorted.indices[1], vec![3, 4, 5, 0, 1, 2]);
    assert_eq!(
        sorted.draws,
        vec![SceneTransparentDraw {
            instance_index: 1,
            batch_index: 0,
            index_start: 0,
            index_count: 6,
            static_indices: false,
        }]
    );
}

#[test]
fn same_material_submeshes_share_bind_group_and_merge_transparent_draws() {
    // Simulates #50745 solo: 21 submeshes sharing 1 transparent material with
    // deeply interleaved triangles across submeshes.
    let mut batches: Vec<DrawBatch> = (0..21)
        .map(|sub| {
            let mut batch = test_batch(1, PreparedRenderPass::Transparent, [0.0; 3]);
            batch.material_bind_group_index = sub; // intentionally distinct before assignment
            batch.transparent_triangles = (0..180)
                .map(|t| {
                    let base = (sub * 180 + t) as u32 * 3;
                    let z = ((t * 21 + sub) as f32) * 0.01 - 10.0;
                    TransparentTriangle {
                        indices: [base, base + 1, base + 2],
                        center: [0.0, 0.0, z],
                    }
                })
                .collect();
            batch
        })
        .collect();

    let unique_groups = assign_material_bind_group_indices(&mut batches);
    assert_eq!(
        unique_groups, 1,
        "21 submeshes sharing one material state must share 1 bind group index"
    );
    assert!(batches.iter().all(|b| b.material_bind_group_index == 0));

    let (groups, static_indices) = build_transparent_groups(&batches);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].triangle_count, 21 * 180);
    assert_eq!(static_indices.len(), 21 * 180 * 3);

    let sorted = sorted_scene_transparent_batches(&[&batches], 0.0, 0.0);
    assert_eq!(
        sorted.draws.len(),
        1,
        "interleaved submeshes sharing one material must collapse into 1 draw call"
    );
    assert_eq!(sorted.draws[0].index_count, (21 * 180 * 3) as u32);
    assert_eq!(sorted.indices[0].len(), 21 * 180 * 3);
}

#[test]
fn multi_material_interleaved_transparent_set_does_not_fragment_draw_calls() {
    // Simulates #50745 full set(5): 5 distinct transparent materials x 12 submeshes
    // (~8,800 triangles total) with overlapping Z ranges.
    let mut batches: Vec<DrawBatch> = Vec::new();
    for mat in 0..5usize {
        for sub in 0..12usize {
            let mut batch = test_batch(mat, PreparedRenderPass::Transparent, [0.0; 3]);
            batch.model_path = format!("chara/equipment/e0968/piece_{mat}.mdl");
            batch.transparent_triangles = (0..148)
                .map(|t| {
                    let base = ((mat * 12 + sub) * 148 + t) as u32 * 3;
                    // Deliberately interleave Z depths across all 5 materials and 12 submeshes.
                    let z = ((t * 60 + sub * 5 + mat) as f32) * 0.001 - 2.0 + (mat as f32) * 0.05;
                    TransparentTriangle {
                        indices: [base, base + 1, base + 2],
                        center: [0.0, 0.0, z],
                    }
                })
                .collect();
            batches.push(batch);
        }
    }
    let unique = assign_material_bind_group_indices(&mut batches);
    assert_eq!(unique, 5);

    let sorted = sorted_scene_transparent_batches(&[&batches], 0.0, 0.0);
    assert_eq!(
        sorted.draws.len(),
        5,
        "5 distinct transparent materials must emit exactly 5 draws, never 5000+ fragments"
    );
    let total_drawn: u32 = sorted.draws.iter().map(|d| d.index_count).sum();
    assert_eq!(total_drawn, (5 * 12 * 148 * 3) as u32);
    // Back-to-front order: piece 0 (lowest mean z) draws before piece 4 (highest mean z).
    let order: Vec<usize> = sorted
        .draws
        .iter()
        .map(|d| batches[d.batch_index].material_slot)
        .collect();
    assert_eq!(order, vec![0, 1, 2, 3, 4]);
}

#[test]
fn linear_skin_depth_matches_full_matrix_center_dot_forward() {
    let vertices = vec![
        GpuVertex {
            position: [0.3, -0.5, 1.2],
            joints: [u32::from_le_bytes([0, 1, 0, 0]), 0],
            weights0: [0.6, 0.4, 0.0, 0.0],
            weights1: [0.0; 4],
            ..GpuVertex::from_model_vertex(&test_vertex([0.0; 3]))
        },
        GpuVertex {
            position: [-0.8, 0.9, -0.4],
            joints: [u32::from_le_bytes([1, 2, 0, 0]), 0],
            weights0: [0.25, 0.75, 0.0, 0.0],
            weights1: [0.0; 4],
            ..GpuVertex::from_model_vertex(&test_vertex([0.0; 3]))
        },
        GpuVertex {
            position: [1.1, 0.2, 0.7],
            joints: [u32::from_le_bytes([0, 2, 0, 0]), 0],
            weights0: [0.5, 0.5, 0.0, 0.0],
            weights1: [0.0; 4],
            ..GpuVertex::from_model_vertex(&test_vertex([0.0; 3]))
        },
    ];
    let tris = vec![TransparentTriangle {
        indices: [0, 1, 2],
        center: [0.2, 0.2, 0.5],
    }];
    let skin = SkinCenters::new(&tris, &vertices);
    let palette = vec![
        glam::Mat4::from_rotation_translation(
            glam::Quat::from_euler(glam::EulerRot::YXZ, 0.7, -0.3, 0.2),
            glam::vec3(0.4, -0.2, 0.9),
        ),
        glam::Mat4::from_rotation_translation(
            glam::Quat::from_euler(glam::EulerRot::YXZ, -1.1, 0.5, -0.4),
            glam::vec3(-0.3, 0.8, -0.5),
        ),
        glam::Mat4::from_rotation_translation(
            glam::Quat::from_euler(glam::EulerRot::YXZ, 2.1, 0.1, 0.6),
            glam::vec3(0.1, 0.3, 1.4),
        ),
    ];
    let world = glam::Mat4::from_scale_rotation_translation(
        glam::vec3(1.2, 0.9, 1.1),
        glam::Quat::from_rotation_y(1.3),
        glam::vec3(2.5, -1.0, 3.2),
    );
    let forward = glam::vec3(-0.4, 0.2, -0.89).normalize();

    let expected = world.transform_point3(skin.center(0, &palette)).dot(forward);
    let projected = world.transpose() * forward.extend(0.0);
    let wf4 = projected.truncate().extend(0.0);
    let joint_depth: Vec<glam::Vec4> = palette.iter().map(|m| m.transpose() * wf4).collect();
    let actual = skin.depth(0, &joint_depth) + projected.w;
    assert!(
        (expected - actual).abs() < 1e-5,
        "expected {expected}, got {actual}"
    );
}

#[test]
fn scene_bounds_unwraps_all_instance_spheres() {
    // 相同中心不同半径：并集半径覆盖最大球。
    assert_eq!(
        scene_bounds_from_spheres(&[([0.0; 3], 1.0), ([0.0; 3], 3.0)]),
        ([0.0, 0.0, 0.0], 3.0)
    );
    // 分离球：中心取中点，半径覆盖两球。
    let (center, radius) =
        scene_bounds_from_spheres(&[([-2.0, 0.0, 0.0], 1.0), ([2.0, 0.0, 0.0], 1.0)]);
    assert!((center[0] - 0.0).abs() < 1e-6);
    assert!(
        (radius - 3.0).abs() < 1e-6,
        "radius must cover both spheres"
    );
    // 空场景：保守单位球。
    assert_eq!(scene_bounds_from_spheres(&[]), ([0.0; 3], 1.0));
}

#[test]
fn prepared_material_pass_maps_alpha_modes_and_draw_roles() {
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
            MaterialRenderMode::Transparent,
            ModelMeshDrawRole::Normal
        ),
        PreparedRenderPass::Transparent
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
            MaterialAlphaMode::Opaque,
            MaterialRenderMode::Opaque,
            ModelMeshDrawRole::CrestChange
        ),
        PreparedRenderPass::Transparent
    );

    let mut stockings = fallback_material();
    stockings.shader_package_name = Some("characterstockings.shpk".to_string());
    stockings.alpha_mode = MaterialAlphaMode::Blend;
    stockings.render_mode = MaterialRenderMode::Transparent;
    let prepared = prepare_material_for_draw_role(Some(&stockings), ModelMeshDrawRole::Normal);
    assert_eq!(prepared.render_pass, PreparedRenderPass::Opaque);
    assert!(prepared.render_pass.uses_opaque_pipeline());
}

#[test]
fn prepared_material_falls_back_for_missing_material_slot() {
    assert_eq!(
        prepare_material_for_draw_role(None, ModelMeshDrawRole::Normal),
        PreparedMaterial {
            render_pass: PreparedRenderPass::Opaque,
            shader_family: MaterialShaderFamily::Unknown,
            flow_mode: MaterialFlowMode::Standard,
            value_mode: crate::render::MaterialValueMode::Single,
            value_mode_raw: None,
            sub_color_mode: crate::render::MaterialSubColorMode::None,
            decal_color_mode: crate::render::MaterialDecalColorMode::Off,
            decal_color_mode_raw: None,
            skin_value_mode: crate::render::MaterialSkinValueMode::None,
            lightshaft_type: crate::render::MaterialLightShaftType::None,
            lightshaft_type_raw: None,
            alpha_policy: crate::render::PreparedMaterialAlphaPolicy::default(),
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
fn model_pipeline_blend_modes_report_blend_and_depth_policy() {
    assert_eq!(ModelPipelineBlend::Opaque.blend_state(), None);
    assert!(ModelPipelineBlend::Opaque.writes_depth());
    assert_eq!(ModelPipelineBlend::Opaque.fragment_entry(), "fs_opaque");
    assert_eq!(
        ModelPipelineBlend::Opaque.color_write_mask(),
        wgpu::ColorWrites::ALL
    );

    assert_eq!(ModelPipelineBlend::DitherDepth.blend_state(), None);
    assert!(ModelPipelineBlend::DitherDepth.writes_depth());
    assert_eq!(
        ModelPipelineBlend::DitherDepth.fragment_entry(),
        "fs_dither_depth"
    );
    assert_eq!(
        ModelPipelineBlend::DitherDepth.color_write_mask(),
        wgpu::ColorWrites::empty()
    );
    assert_eq!(
        ModelPipelineBlend::Alpha.blend_state(),
        Some(wgpu::BlendState::ALPHA_BLENDING)
    );
    assert!(!ModelPipelineBlend::Alpha.writes_depth());
    assert_eq!(
        ModelPipelineBlend::DitherAlpha.blend_state(),
        ModelPipelineBlend::Alpha.blend_state()
    );
    assert!(!ModelPipelineBlend::DitherAlpha.writes_depth());
    assert_eq!(
        ModelPipelineBlend::DitherAlpha.depth_compare(),
        wgpu::CompareFunction::Equal
    );
    assert_eq!(
        ModelPipelineBlend::DitherAlpha.fragment_entry(),
        "fs_main"
    );

    let additive = ModelPipelineBlend::Additive
        .blend_state()
        .expect("additive blend");
    assert_eq!(additive.color.src_factor, wgpu::BlendFactor::One);
    assert_eq!(additive.color.dst_factor, wgpu::BlendFactor::One);
    assert_eq!(additive.color.operation, wgpu::BlendOperation::Add);
    assert_eq!(additive.alpha.src_factor, wgpu::BlendFactor::One);
    assert_eq!(additive.alpha.dst_factor, wgpu::BlendFactor::One);
    assert!(!ModelPipelineBlend::Additive.writes_depth());
}

#[test]
fn model_shader_uses_installed_dither_texture_thresholds() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    assert!(shader.contains("const DITHER_4X4 = array<f32, 16>("));
    assert!(shader.contains("const BAYER_4X4 = array<f32, 16>("));
    for value in [
        "0.03137255", "0.42745098", "0.09803922", "0.57254902",
        "0.73333333", "0.18823529", "0.90588235", "0.30196078",
        "0.14117647", "0.65098039", "0.0627451", "0.49803922",
        "0.99215686", "0.36470588", "0.81960784", "0.24313725",
    ] {
        assert!(shader.contains(value), "installed dither threshold missing: {value}");
    }
}

#[test]
fn dither_depth_prepass_only_selects_dithered_transparent_batches() {
    let mut glass = test_batch(0, PreparedRenderPass::Glass, [0.0; 3]);
    glass.prepared_material.alpha_policy.draw_depth_mode = MaterialDrawDepthMode::Dither;
    assert!(glass.uses_dither_depth_prepass());

    let mut transparent = test_batch(1, PreparedRenderPass::Transparent, [0.0; 3]);
    assert!(!transparent.uses_dither_depth_prepass());
    transparent.prepared_material.alpha_policy.draw_depth_mode = MaterialDrawDepthMode::Dither;
    assert!(transparent.uses_dither_depth_prepass());

    let mut opaque = test_batch(2, PreparedRenderPass::Opaque, [0.0; 3]);
    opaque.prepared_material.alpha_policy.draw_depth_mode = MaterialDrawDepthMode::Dither;
    assert!(!opaque.uses_dither_depth_prepass());
}

#[test]
fn glass_blend_mode_only_switches_glass_batches_to_additive() {
    assert_eq!(
        ModelRenderOptions::default().glass_blend_mode,
        ModelGlassBlendMode::Alpha
    );

    let glass = test_batch(0, PreparedRenderPass::Glass, [0.0; 3]);
    assert!(!glass.uses_additive_glass_pipeline(ModelGlassBlendMode::Alpha));
    assert!(glass.uses_additive_glass_pipeline(ModelGlassBlendMode::Additive));

    let transparent = test_batch(1, PreparedRenderPass::Transparent, [0.0; 3]);
    assert!(!transparent.uses_additive_glass_pipeline(ModelGlassBlendMode::Additive));
}

#[test]
fn outline_pass_only_selects_eligible_surface_batches() {
    let mut normal = test_batch(0, PreparedRenderPass::Opaque, [0.0; 3]);
    assert!(!normal.uses_outline_pass());
    normal.prepared_material.feature_flags.uses_outline = true;
    assert!(normal.uses_outline_pass());

    normal.prepared_material.render_pass = PreparedRenderPass::Transparent;
    assert!(!normal.uses_outline_pass());

    let mut lightshaft = test_batch(1, PreparedRenderPass::AdditiveLightShaft, [0.0; 3]);
    lightshaft.prepared_material.feature_flags.uses_outline = true;
    lightshaft.draw_role = ModelMeshDrawRole::LightShaft;
    assert!(!lightshaft.uses_outline_pass());

    let mut crest = test_batch(2, PreparedRenderPass::Transparent, [0.0; 3]);
    crest.prepared_material.feature_flags.uses_outline = true;
    crest.draw_role = ModelMeshDrawRole::CrestChange;
    assert!(!crest.uses_outline_pass());
}

#[test]
fn dither_depth_prepass_is_opt_in_for_preview() {
    let options = ModelRenderOptions::default();
    assert!(!options.dither_depth_prepass);
    assert!(ModelRenderOptions {
        dither_depth_prepass: true,
        ..options
    }
    .normalized()
    .dither_depth_prepass);
}

#[test]
fn camera_uniform_preserves_finite_uv_scroll_time() {
    let mut options = ModelRenderOptions {
        uv_scroll_time: 12.5,
        debug_mode: ModelDebugMode::Mask,
        ..ModelRenderOptions::default()
    };
    let uniform = camera_uniform([0.0; 3], 1.0, [128, 64], 0.0, 0.0, 2.0, [0.0; 2], options);
    assert_eq!(uniform.options[2], 12.5);
    assert_eq!(uniform.options[3], 3.0);

    options.uv_scroll_time = f32::NAN;
    let uniform = camera_uniform([0.0; 3], 1.0, [128, 64], 0.0, 0.0, 2.0, [0.0; 2], options);
    assert_eq!(uniform.options[2], 0.0);
    assert_eq!(uniform.options[3], 3.0);
}

#[test]
fn camera_uniform_carries_dynamic_emissive_with_identity_and_finite_fallbacks() {
    let uniform = camera_uniform(
        [0.0; 3],
        1.0,
        [128, 64],
        0.0,
        0.0,
        2.0,
        [0.0; 2],
        ModelRenderOptions {
            dynamic_emissive_color: [2.0, 0.5, 3.0],
            ..ModelRenderOptions::default()
        },
    );
    assert_eq!(uniform.dynamic_emissive_color, [2.0, 0.5, 3.0, 1.0]);

    let uniform = camera_uniform(
        [0.0; 3],
        1.0,
        [128, 64],
        0.0,
        0.0,
        2.0,
        [0.0; 2],
        ModelRenderOptions {
            dynamic_emissive_color: [f32::NAN, f32::INFINITY, 0.25],
            ..ModelRenderOptions::default()
        },
    );
    assert_eq!(uniform.dynamic_emissive_color, [1.0, 1.0, 0.25, 1.0]);
}

#[test]
fn camera_uniform_carries_aura_emissive_gate_only_when_finite() {
    let make = |value| {
        camera_uniform(
            [0.0; 3],
            1.0,
            [128, 64],
            0.0,
            0.0,
            2.0,
            [0.0; 2],
            ModelRenderOptions {
                instance_env_parameter_w: value,
                ..Default::default()
            },
        )
    };
    assert_eq!(make(1.0).instance_env_parameter, [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(make(f32::NAN).instance_env_parameter, [0.0; 4]);
    assert_eq!(make(f32::INFINITY).instance_env_parameter, [0.0; 4]);
}

#[test]
fn camera_uniform_rotates_view_and_studio_key_light_together() {
    let front = camera_uniform(
        [0.0; 3],
        1.0,
        [128, 128],
        0.0,
        0.0,
        2.0,
        [0.0; 2],
        ModelRenderOptions::default(),
    );
    let back = camera_uniform(
        [0.0; 3],
        1.0,
        [128, 128],
        std::f32::consts::PI,
        0.0,
        2.0,
        [0.0; 2],
        ModelRenderOptions::default(),
    );
    let light_view_dot = |uniform: &CameraUniform| {
        uniform.light_dir[0] * uniform.view_dir[0]
            + uniform.light_dir[1] * uniform.view_dir[1]
            + uniform.light_dir[2] * uniform.view_dir[2]
    };

    assert!(front.view_dir[2] > 0.99);
    assert!(back.view_dir[2] < -0.99);
    assert!(light_view_dot(&front) > 0.5);
    assert!(light_view_dot(&back) > 0.5);
}

#[test]
fn environment_caps_grazing_and_cloth_tints_specular_only() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let fresnel = shader_fn_body(shader, "environment_fresnel_weight");
    assert!(fresnel.contains("max(f0, vec3<f32>(1.0 - roughness))"));
    assert!(fresnel.contains("pow(1.0 - saturate(abs(nv)), 5.0)"));
    assert!(!shader.contains("PREVIEW_RIM_SCALE"));
    let output = shader_fn_body(shader, "resolve_surface_output");
    assert!(output.contains("environment_fresnel_weight(dot(normal, view), f0, roughness)"));
    assert!(output.contains("lit_specular * cloth.tint"));
    assert!(!output.contains("ambient_diffuse * cloth.tint"));
}

#[test]
fn preview_lighting_contract_is_explicit_and_stable() {
    let uniform = camera_uniform(
        [0.0; 3],
        1.0,
        [128, 128],
        0.0,
        0.0,
        2.0,
        [0.0; 2],
        ModelRenderOptions::default(),
    );
    let expected = glam::Vec3::new(PREVIEW_KEY_RIGHT, PREVIEW_KEY_UP, PREVIEW_KEY_VIEW).normalize();
    let actual = glam::Vec3::from_array([
        uniform.light_dir[0],
        uniform.light_dir[1],
        uniform.light_dir[2],
    ]);
    assert!(actual.abs_diff_eq(expected, 1.0e-6));

    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    for constant in [
        "PREVIEW_KEY_COLOR",
        "PREVIEW_DIRECT_DIFFUSE_SCALE",
        "PREVIEW_DIRECT_SPECULAR_SCALE",
        "PREVIEW_AMBIENT_GROUND",
        "PREVIEW_AMBIENT_SKY",
        "PREVIEW_ENV_GROUND",
        "PREVIEW_ENV_SKY",
        "PREVIEW_LEGACY_KEY",
        "PREVIEW_LEGACY_FILL",
    ] {
        assert!(
            shader.contains(constant),
            "preview lighting parameter {constant} must stay named and auditable"
        );
    }
}

#[test]
fn model_debug_modes_have_stable_shader_values() {
    assert_eq!(ModelDebugMode::Final.shader_value(), 0.0);
    assert_eq!(ModelDebugMode::BaseColor.shader_value(), 1.0);
    assert_eq!(ModelDebugMode::Normal.shader_value(), 2.0);
    assert_eq!(ModelDebugMode::Mask.shader_value(), 3.0);
    assert_eq!(ModelDebugMode::MaterialProperties.shader_value(), 4.0);
    assert_eq!(ModelDebugMode::Specular.shader_value(), 5.0);
    assert_eq!(ModelDebugMode::Emissive.shader_value(), 6.0);
    assert_eq!(ModelDebugMode::Alpha.shader_value(), 7.0);
    assert_eq!(ModelDebugMode::Uv0.shader_value(), 8.0);
    assert_eq!(ModelDebugMode::Uv1.shader_value(), 9.0);
    assert_eq!(ModelDebugMode::Uv2.shader_value(), 10.0);
    assert_eq!(ModelDebugMode::Uv3.shader_value(), 11.0);
    assert_eq!(ModelDebugMode::VertexColor.shader_value(), 12.0);
    assert_eq!(ModelDebugMode::MeshRole.shader_value(), 13.0);
    assert_eq!(ModelDebugMode::ColorTableIndex.shader_value(), 14.0);
    assert_eq!(ModelDebugMode::MultiMap.shader_value(), 15.0);
    assert_eq!(ModelDebugMode::TileProperties.shader_value(), 16.0);
    assert_eq!(ModelDebugMode::SheenProperties.shader_value(), 17.0);
    assert_eq!(ModelDebugMode::SphereProperties.shader_value(), 18.0);
    assert_eq!(ModelDebugMode::TileMatrix.shader_value(), 19.0);
    assert_eq!(ModelDebugMode::TileNormalArray.shader_value(), 20.0);
    assert_eq!(ModelDebugMode::TileOrbArray.shader_value(), 21.0);
    assert_eq!(ModelDebugMode::DetailDiffuseArray.shader_value(), 22.0);
    assert_eq!(ModelDebugMode::DetailNormalArray.shader_value(), 23.0);
    assert_eq!(ModelDebugMode::VertexColor1.shader_value(), 24.0);
    assert_eq!(ModelDebugMode::SecondaryNormal.shader_value(), 25.0);
    assert_eq!(ModelDebugMode::Flow0.shader_value(), 26.0);
    assert_eq!(ModelDebugMode::Flow1.shader_value(), 27.0);
    assert_eq!(ModelDebugMode::UnsupportedInputs.shader_value(), 28.0);
    assert_eq!(ModelDebugMode::ViewDirection.shader_value(), 29.0);
    assert_eq!(ModelDebugMode::LitSpecular.shader_value(), 30.0);
}

#[test]
fn unsupported_inputs_diagnostic_color_prioritizes_visible_families() {
    let prepared = |patch: &dyn Fn(&mut PreparedMaterialUnsupportedInputs)| {
        let mut prepared = prepare_material_for_draw_role(None, ModelMeshDrawRole::Normal);
        patch(&mut prepared.unsupported_inputs);
        prepared
    };

    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|_| {})),
        [0.05, 0.22, 0.1, 1.0],
        "fully supported materials must not look like unsupported ones"
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.lightshaft_clip = true;
        })),
        [1.0, 0.82, 0.2, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.environment_mapping = true;
        })),
        [0.25, 0.5, 1.0, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.character_reflection = true;
        })),
        [1.0, 0.3, 0.75, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.character_scroll_variant = true;
        })),
        [1.0, 0.55, 0.1, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.glass_shader_parameters = true;
            inputs.incomplete_shader_family_logic = true;
        })),
        [0.15, 0.85, 0.9, 1.0],
        "family-specific flags must win over the generic incomplete-family hue"
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.incomplete_shader_family_logic = true;
        })),
        [0.95, 0.2, 0.2, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.alpha_multi_values = true;
        })),
        [0.68, 0.28, 1.0, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.multi_color_composition = true;
        })),
        [0.92, 0.36, 0.16, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.detail_composition = true;
        })),
        [0.72, 0.52, 0.96, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.alpha_shaping = true;
        })),
        [0.94, 0.44, 0.78, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.vertex_color_composition = true;
        })),
        [0.18, 0.76, 0.54, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.specular_color_mask_composition = true;
        })),
        [0.84, 0.28, 0.62, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.outline_composition = true;
        })),
        [0.46, 0.82, 0.94, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.toon_lighting = true;
        })),
        [0.88, 0.64, 0.22, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.sheen_lighting = true;
        })),
        [0.95, 0.48, 0.62, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.sphere_lighting = true;
        })),
        [0.34, 0.7, 0.92, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.ambient_occlusion_mask = true;
        })),
        [0.58, 0.72, 0.16, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.ssao_mask = true;
        })),
        [0.58, 0.72, 0.16, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.legacy_gloss_composition = true;
        })),
        [0.76, 0.3, 0.9, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.legacy_specular_type = true;
        })),
        [0.58, 0.38, 0.88, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.tile_mip_bias_offset = true;
        })),
        [0.78, 0.4, 0.12, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.vertex_movement_parameters = true;
        })),
        [0.32, 0.88, 0.28, 1.0]
    );
    assert_eq!(
        unsupported_inputs_diagnostic_color(prepared(&|inputs| {
            inputs.runtime_color_table = true;
        })),
        [0.6, 0.6, 0.6, 1.0],
        "any other unsupported input must still surface as unsupported"
    );
}

#[test]
fn model_shader_exposes_unsupported_inputs_debug_view() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr_debug.wgsl"));
    assert!(
        shader.contains("unsupported_color: vec4<f32>"),
        "material uniform must carry the unsupported-input diagnostic color"
    );
    let debug_output = shader
        .split_once("fn debug_fragment_output")
        .map(|(_, rest)| rest)
        .expect("debug fragment output section");
    assert!(
        debug_output.contains("color = material.unsupported_color.rgb;"),
        "debug output must route the unsupported-input mode to the diagnostic color"
    );
}

#[test]
fn lightshaft_dedicated_pipeline_is_only_used_for_final_rendering() {
    assert!(lightshaft_uses_dedicated_pipeline(ModelDebugMode::Final));
    assert!(!lightshaft_uses_dedicated_pipeline(
        ModelDebugMode::BaseColor
    ));
    assert!(!lightshaft_uses_dedicated_pipeline(
        ModelDebugMode::MeshRole
    ));
}

#[test]
fn shared_surface_samplers_preserve_index_and_map_filtering() {
    let roles = PreparedTextureSamplingSet::default();
    for role in [roles.base_color, roles.normal, roles.mask, roles.specular, roles.emissive] {
        let sampler = sampler_descriptor_for_sampling("shared", role);
        assert_eq!(sampler.address_mode_u, wgpu::AddressMode::Repeat);
        assert_eq!(sampler.address_mode_v, wgpu::AddressMode::Repeat);
        assert_eq!(sampler.min_filter, wgpu::FilterMode::Linear);
        assert_eq!(sampler.mag_filter, wgpu::FilterMode::Linear);
        assert_eq!(sampler.mipmap_filter, wgpu::MipmapFilterMode::Linear);
    }
    let index = sampler_descriptor_for_sampling("index", roles.index);
    assert_eq!(index.address_mode_u, wgpu::AddressMode::Repeat);
    assert_eq!(index.address_mode_v, wgpu::AddressMode::Repeat);
    assert_eq!(index.mag_filter, wgpu::FilterMode::Nearest);
    assert_eq!(index.min_filter, wgpu::FilterMode::Nearest);
    assert_eq!(index.mipmap_filter, wgpu::MipmapFilterMode::Nearest);
}

#[test]
fn material_sampler_roles_keep_independent_prepared_policies() {
    let base_sampling = test_sampling(
        PreparedTextureColorSpace::Srgb,
        PreparedTextureFilter::Linear,
        PreparedTextureAddressMode::ClampToEdge,
    );
    let emissive_sampling = test_sampling(
        PreparedTextureColorSpace::Srgb,
        PreparedTextureFilter::Linear,
        PreparedTextureAddressMode::Repeat,
    );
    let index_sampling = test_sampling(
        PreparedTextureColorSpace::NonColor,
        PreparedTextureFilter::Nearest,
        PreparedTextureAddressMode::Repeat,
    );
    let prepared = PreparedMaterial {
        render_pass: PreparedRenderPass::Opaque,
        shader_family: MaterialShaderFamily::Character,
        flow_mode: MaterialFlowMode::Standard,
        value_mode: crate::render::MaterialValueMode::Single,
        value_mode_raw: None,
        sub_color_mode: crate::render::MaterialSubColorMode::None,
        decal_color_mode: crate::render::MaterialDecalColorMode::Off,
        decal_color_mode_raw: None,
        skin_value_mode: crate::render::MaterialSkinValueMode::None,
        lightshaft_type: crate::render::MaterialLightShaftType::None,
        lightshaft_type_raw: None,
        alpha_policy: crate::render::PreparedMaterialAlphaPolicy::default(),
        texture_bindings: PreparedTextureBindings::default(),
        texture_sampling: PreparedTextureSamplingSet {
            base_color: base_sampling,
            emissive: emissive_sampling,
            index: index_sampling,
            ..PreparedTextureSamplingSet::default()
        },
        uv_sources: PreparedMaterialUvSources::default(),
        feature_flags: PreparedMaterialFeatureFlags::default(),
        unsupported_inputs: PreparedMaterialUnsupportedInputs::default(),
        resource_availability: PreparedMaterialResourceAvailability::default(),
        runtime_fallbacks: PreparedMaterialRuntimeFallbacks::default(),
        runtime_input_requirements: PreparedMaterialRuntimeInputRequirements::default(),
        render_backfaces: true,
    };

    let base = sampler_descriptor_for_sampling("base", prepared.texture_sampling.base_color);
    let emissive = sampler_descriptor_for_sampling("emissive", prepared.texture_sampling.emissive);
    let index = sampler_descriptor_for_sampling("index", prepared.texture_sampling.index);
    assert_eq!(base.address_mode_u, wgpu::AddressMode::ClampToEdge);
    assert_eq!(emissive.address_mode_u, wgpu::AddressMode::Repeat);
    assert_eq!(index.mag_filter, wgpu::FilterMode::Nearest);
}

#[test]
fn sampler_descriptor_follows_prepared_filter_and_address_policy() {
    let linear_repeat = sampler_descriptor_for_sampling(
        "linear repeat",
        test_sampling(
            PreparedTextureColorSpace::Srgb,
            PreparedTextureFilter::Linear,
            PreparedTextureAddressMode::Repeat,
        ),
    );
    assert_eq!(linear_repeat.mag_filter, wgpu::FilterMode::Linear);
    assert_eq!(linear_repeat.min_filter, wgpu::FilterMode::Linear);
    assert_eq!(linear_repeat.mipmap_filter, wgpu::MipmapFilterMode::Linear);
    assert_eq!(linear_repeat.address_mode_u, wgpu::AddressMode::Repeat);
    assert_eq!(linear_repeat.address_mode_v, wgpu::AddressMode::Repeat);

    let nearest_clip = sampler_descriptor_for_sampling(
        "nearest clip",
        test_sampling(
            PreparedTextureColorSpace::NonColor,
            PreparedTextureFilter::Nearest,
            PreparedTextureAddressMode::Clip,
        ),
    );
    assert_eq!(nearest_clip.mag_filter, wgpu::FilterMode::Nearest);
    assert_eq!(nearest_clip.min_filter, wgpu::FilterMode::Nearest);
    assert_eq!(nearest_clip.mipmap_filter, wgpu::MipmapFilterMode::Nearest);
    assert_eq!(nearest_clip.address_mode_u, wgpu::AddressMode::ClampToEdge);
    assert_eq!(nearest_clip.address_mode_v, wgpu::AddressMode::ClampToEdge);
}

#[test]
fn texture_formats_follow_prepared_color_space() {
    assert_eq!(
        mip_semantic_for_color_space(PreparedTextureColorSpace::Srgb),
        RgbaMipSemantic::SrgbColor,
        "sRGB-sampled textures need sRGB GPU decoding with linear alpha"
    );
    assert_eq!(
        mip_semantic_for_color_space(PreparedTextureColorSpace::NonColor),
        RgbaMipSemantic::LinearData,
        "Non-Color textures must stay raw linear data"
    );
    assert_eq!(
        texture_format_for_color_space(PreparedTextureColorSpace::Srgb),
        wgpu::TextureFormat::Rgba8UnormSrgb
    );
    assert_eq!(
        texture_format_for_color_space(PreparedTextureColorSpace::NonColor),
        wgpu::TextureFormat::Rgba8Unorm
    );
}

#[test]
fn draw_role_debug_colors_distinguish_visible_roles() {
    assert_eq!(
        draw_role_debug_color(ModelMeshDrawRole::Normal),
        [0.16, 0.72, 1.0, 1.0]
    );
    assert_eq!(
        draw_role_debug_color(ModelMeshDrawRole::Glass),
        [0.66, 0.92, 1.0, 1.0]
    );
    assert_eq!(
        draw_role_debug_color(ModelMeshDrawRole::MaterialChange),
        [1.0, 0.34, 0.76, 1.0]
    );
    assert_eq!(
        draw_role_debug_color(ModelMeshDrawRole::CrestChange),
        [1.0, 0.62, 0.2, 1.0]
    );
}

#[test]
fn prepared_material_preserves_culling_policy() {
    let mut material = fallback_material();
    material.render_backfaces = false;
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![material],
        textures: Vec::new(),
        meshes: Vec::new(),
    };

    assert_eq!(
        prepare_material_for_draw_role(model.materials().first(), ModelMeshDrawRole::Normal),
        PreparedMaterial {
            render_pass: PreparedRenderPass::Opaque,
            shader_family: MaterialShaderFamily::Unknown,
            flow_mode: MaterialFlowMode::Standard,
            value_mode: crate::render::MaterialValueMode::Single,
            value_mode_raw: None,
            sub_color_mode: crate::render::MaterialSubColorMode::None,
            decal_color_mode: crate::render::MaterialDecalColorMode::Off,
            decal_color_mode_raw: None,
            skin_value_mode: crate::render::MaterialSkinValueMode::None,
            lightshaft_type: crate::render::MaterialLightShaftType::None,
            lightshaft_type_raw: None,
            alpha_policy: crate::render::PreparedMaterialAlphaPolicy::default(),
            texture_bindings: PreparedTextureBindings::default(),
            texture_sampling: PreparedTextureSamplingSet::default(),
            uv_sources: PreparedMaterialUvSources::default(),
            feature_flags: PreparedMaterialFeatureFlags::default(),
            unsupported_inputs: PreparedMaterialUnsupportedInputs::default(),
            resource_availability: PreparedMaterialResourceAvailability::default(),
            runtime_fallbacks: PreparedMaterialRuntimeFallbacks::default(),
            runtime_input_requirements: PreparedMaterialRuntimeInputRequirements::default(),
            render_backfaces: false,
        }
    );
}

#[test]
fn prepared_render_pass_uses_source_order_for_render_mode_fallbacks() {
    assert_eq!(
        test_prepared_render_pass(
            MaterialAlphaMode::Opaque,
            MaterialRenderMode::Glass,
            ModelMeshDrawRole::Normal
        ),
        PreparedRenderPass::Glass
    );
    assert_eq!(
        test_prepared_render_pass(
            MaterialAlphaMode::Opaque,
            MaterialRenderMode::Transparent,
            ModelMeshDrawRole::Normal
        ),
        PreparedRenderPass::Transparent
    );
    assert_eq!(
        test_prepared_render_pass(
            MaterialAlphaMode::Opaque,
            MaterialRenderMode::Opaque,
            ModelMeshDrawRole::Normal
        ),
        PreparedRenderPass::Opaque
    );
}

#[test]
fn effective_mask_texture_uses_only_explicit_mask_sampler() {
    let mut material = fallback_material();
    material.material_map_texture = Some(2);
    material.multi_map_texture = Some(3);

    assert_eq!(effective_mask_texture(&material), None);

    material.mask_texture = Some(1);
    assert_eq!(effective_mask_texture(&material), Some(1));
}

#[test]
fn effective_normal_texture_uses_primary_water_wave_only_for_water() {
    let mut material = fallback_material();
    material.normal_texture = Some(2);
    material.water_wave_texture = Some(7);
    material.water_wave1_texture = Some(8);
    material.water_whitecap_texture = Some(9);

    let regular = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(effective_normal_texture(&material, regular), Some(2));

    material.shader_package_name = Some("water.shpk".to_string());
    let water = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(effective_normal_texture(&material, water), Some(7));

    material.water_wave_texture = None;
    assert_eq!(effective_normal_texture(&material, water), Some(2));
}

#[test]
fn rgba_mip_chain_downsamples_each_texture_semantic() {
    let alternating = [
        0, 0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 0,
    ];
    let srgb = rgba_mip_chain(2, 2, &alternating, RgbaMipSemantic::SrgbColor);
    let linear = rgba_mip_chain(2, 2, &alternating, RgbaMipSemantic::LinearData);
    assert_eq!(srgb.len(), 2);
    assert_eq!(srgb[1].rgba, [188, 188, 188, 128]);
    assert_eq!(linear[1].rgba, [128, 128, 128, 128]);

    let normals = [
        255, 128, 128, 0, 128, 255, 128, 255, 255, 128, 128, 0, 128, 255, 128, 255,
    ];
    let normal = rgba_mip_chain(2, 2, &normals, RgbaMipSemantic::PackedNormalRg);
    assert_eq!(normal[1].rgba, [218, 218, 128, 128]);
}

#[test]
fn array_mips_preserve_layers_and_packed_normal_payloads() {
    let texture = |kind, rgba| crate::render::ModelTexture {
        path: format!("synthetic/{kind:?}.tex"),
        kind,
        cube_mips: Vec::new(),
        texel_layout: crate::render::ModelTextureTexelLayout::Standard,
        width: 2,
        height: 4,
        array_size: 2,
        array_layer_height: 2,
        rgba,
        rgba_f32: None,
        bc: None,
    };
    let first = texture(
        crate::render::ModelTextureKind::TileNormalArray,
        vec![
            128, 128, 0, 0, 128, 128, 64, 0, 128, 128, 128, 255, 128, 128, 255, 255, 128, 128, 200,
            64, 128, 128, 200, 64, 128, 128, 200, 64, 128, 128, 200, 64,
        ],
    );
    let second = texture(
        crate::render::ModelTextureKind::TileOrbArray,
        vec![
            10, 0, 0, 255, 20, 0, 0, 255, 30, 0, 0, 255, 40, 0, 0, 255, 50, 0, 0, 255, 60, 0, 0,
            255, 70, 0, 0, 255, 80, 0, 0, 255,
        ],
    );

    let pixels = |t, semantic| {
        array_layer_mips(t, semantic)
            .map(|levels| {
                assert_eq!((levels[1].width, levels[1].height), (1, 1));
                levels[1].rgba.clone()
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pixels(&first, RgbaMipSemantic::PackedNormalRg),
        [vec![128, 128, 112, 128], vec![128, 128, 200, 64]]
    );
    assert_eq!(
        pixels(&second, RgbaMipSemantic::LinearData),
        [vec![25, 0, 0, 255], vec![65, 0, 0, 255]]
    );
}

#[test]
fn rgba_mip_chain_reaches_one_by_one_for_odd_dimensions() {
    let levels = rgba_mip_chain(3, 5, &vec![255; 3 * 5 * 4], RgbaMipSemantic::LinearData);
    assert_eq!(
        levels
            .iter()
            .map(|level| (level.width, level.height))
            .collect::<Vec<_>>(),
        [(3, 5), (1, 2), (1, 1)]
    );
}

#[test]
fn material_array_params_encode_prepared_resources() {
    let mut prepared = prepare_material_for_draw_role(None, ModelMeshDrawRole::Normal);
    prepared.resource_availability.tile_array = crate::render::PreparedTextureArrayResource {
        status: crate::render::PreparedTextureArrayStatus::Ready,
        layer_count: Some(4),
    };
    prepared.resource_availability.detail_array = crate::render::PreparedTextureArrayResource {
        status: crate::render::PreparedTextureArrayStatus::Ready,
        layer_count: Some(8),
    };
    assert_eq!(material_array_params(prepared), [4.0, 8.0, 1.0, 1.0]);

    prepared.resource_availability.tile_array.status =
        crate::render::PreparedTextureArrayStatus::InvalidLayout;
    prepared.resource_availability.tile_array.layer_count = None;
    assert_eq!(material_array_params(prepared), [1.0, 8.0, 0.0, 1.0]);
}

#[test]
fn material_tile_lod_params_require_a_ready_tile_array() {
    let mut material = fallback_material();
    let mut model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: Vec::new(),
        textures: Vec::new(),
        meshes: Vec::new(),
    };
    material.tile_mip_bias_offset = -1.0;
    let mut prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_tile_lod_params(&material, &model, prepared),
        [0.0; 4]
    );

    prepared.resource_availability.tile_array = crate::render::PreparedTextureArrayResource {
        status: crate::render::PreparedTextureArrayStatus::Ready,
        layer_count: Some(64),
    };
    assert_eq!(
        material_tile_lod_params(&material, &model, prepared),
        [-1.0, 0.0, 0.0, 0.0]
    );

    material.tile_mip_bias_offset = f32::INFINITY;
    assert_eq!(
        material_tile_lod_params(&material, &model, prepared),
        [0.0; 4]
    );

    model.textures = vec![test_texture(crate::render::ModelTextureKind::Index)];
    material.index_texture = Some(0);
    material.shader_package_name = Some("character.shpk".to_string());
    material.color_table_rows = Some(vec![Default::default(); 32]);
    assert_eq!(
        material_tile_lod_params(&material, &model, prepared),
        [0., 16., 1., 0.]
    );
    material.shader_package_name = Some("characterlegacy.shpk".to_string());
    material.color_table_rows = Some(vec![Default::default(); 16]);
    material.base_color_texture = Some(0);
    assert_eq!(
        material_tile_lod_params(&material, &model, prepared),
        [0., 8., 0., 1.]
    );
    material.index_texture = None;
    assert_eq!(
        material_tile_lod_params(&material, &model, prepared),
        [0.; 4]
    );
}

#[test]
fn material_shader_params_clamp_normal_scales() {
    let mut material = fallback_material();
    assert_eq!(material_shader_params(&material), [1.0, 1.0, 1.0, 1.0]);

    material.normal_scale = 2.25;
    material.multi_normal_scale = 0.5;
    material.detail_normal_scale = 3.5;
    material.multi_detail_normal_scale = f32::INFINITY;
    assert_eq!(material_shader_params(&material), [2.25, 0.5, 3.5, 4.0]);

    material.normal_scale = 8.0;
    material.multi_normal_scale = -1.0;
    material.detail_normal_scale = 8.0;
    material.multi_detail_normal_scale = 0.25;
    assert_eq!(material_shader_params(&material), [4.0, 0.0, 4.0, 0.25]);
}

#[test]
fn material_tile_params_preserve_tile_select_values() {
    let mut material = fallback_material();
    assert_eq!(material_tile_params(&material), [0.0, 1.0, 16.0, 16.0]);

    material.tile_index = 7.0;
    material.tile_alpha = 0.35;
    material.tile_scale = [24.0, 12.0];
    assert_eq!(material_tile_params(&material), [7.0, 0.35, 24.0, 12.0]);

    material.tile_index = f32::INFINITY;
    material.tile_alpha = 8.0;
    material.tile_scale = [f32::NAN, f32::NEG_INFINITY];
    assert_eq!(material_tile_params(&material), [0.0, 1.0, 16.0, 16.0]);
}

#[test]
fn vertex_mode_and_bg_glare_preserve_gpu_defaults_and_floor() {
    use crate::assets::model::BgSurfaceParameters;
    let mut material = fallback_material();
    let params = |m: &ModelMaterial, family| material_specular_and_vertex_params(m, family);
    assert_eq!(params(&material, MaterialShaderFamily::Character).1[3], -1.);
    material.vertex_color_emissive = true;
    assert_eq!(params(&material, MaterialShaderFamily::Character).1[3], 1.);
    material.shader_package_name = Some("bg.shpk".into());
    assert_eq!(
        params(&material, MaterialShaderFamily::Bg),
        ([1.; 4], [1., 1., 1., 0.])
    );
    material.bg_surface = Some(BgSurfaceParameters {
        noise_layers: 0,
        noise_range: [50., 100., 50., 100.],
        specular: [0.25, 1., 4.],
        multi_specular: [0.2, 0.3, 0.4],
        alpha_multi_param: [0.; 4],
        emissive_glare_power: 0.,
    });
    assert_eq!(
        params(&material, MaterialShaderFamily::Bg),
        ([0.25, 1., 4., 2. / 255.], [0.2, 0.3, 0.4, 0.])
    );
    material.shader_package_name = Some("bgprop.shpk".into());
    assert_eq!(params(&material, MaterialShaderFamily::Bg).0[3], 0.);
}

#[test]
fn material_toon_sheen_sphere_params_preserve_shader_inputs() {
    let mut material = fallback_material();
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(material_toon_sheen_params(&material), [0.0, 2.0, 0.0, 0.0]);
    assert_eq!(
        material_toon_params(&material, prepared),
        [50.0, 2.5, 4.0e-45, 0.0]
    );
    assert_eq!(
        material_sheen_sphere_params(&material),
        [1.0, 0.0, 0.0, 0.0]
    );

    material.toon_index = 5.0;
    material.toon_light_scale = 1.5;
    material.toon_light_spec_aperture = 64.0;
    material.toon_reflection_scale = 3.5;
    material.toon_spec_index = 2.0;
    material.sheen_rate = 0.25;
    material.sheen_tint_rate = 0.35;
    material.sheen_aperture = 0.8;
    material.sphere_map_index = 3.0;
    assert_eq!(
        material_toon_sheen_params(&material),
        [5.0, 1.5, 0.25, 0.35]
    );
    material.shader_package_name = Some("character.shpk".to_string());
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_toon_params(&material, prepared),
        [64.0, 3.5, 2.0, 0.0]
    );
    assert_eq!(
        material_sheen_sphere_params(&material),
        [0.8, 3.0, 0.0, 0.0]
    );

    material.toon_index = f32::NAN;
    material.toon_light_scale = f32::INFINITY;
    material.toon_light_spec_aperture = f32::NAN;
    material.toon_reflection_scale = f32::INFINITY;
    material.toon_spec_index = f32::NEG_INFINITY;
    material.sheen_rate = f32::NEG_INFINITY;
    material.sheen_tint_rate = f32::NAN;
    material.sheen_aperture = f32::INFINITY;
    material.sphere_map_index = f32::NAN;
    assert_eq!(material_toon_sheen_params(&material), [0.0, 2.0, 0.0, 0.0]);
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_toon_params(&material, prepared),
        [50.0, 2.5, 4.0e-45, 0.0]
    );
    assert_eq!(
        material_sheen_sphere_params(&material),
        [1.0, 0.0, 0.0, 0.0]
    );

    material.index_texture = Some(0);
    material.color_table_rows = Some(vec![Default::default(); 32]);
    assert_eq!(
        material_sheen_sphere_params(&material),
        [1.0, 0.0, 1.0, 0.0],
        "only an indexed ColorTable may expose alpha as anisotropy"
    );
}

#[test]
fn material_alpha_params_preserve_shader_inputs() {
    let mut material = fallback_material();
    assert_eq!(material_alpha_params(&material), [2.0, 0.0, 0.5, 0.0]);

    material.alpha_aperture = 2.5;
    material.alpha_offset = -0.2;
    material.shadow_alpha_threshold = 0.35;
    material.transparency = 0.6;
    assert_eq!(material_alpha_params(&material), [2.5, -0.2, 0.35, 0.6]);

    material.alpha_aperture = f32::NAN;
    material.alpha_offset = f32::INFINITY;
    material.shadow_alpha_threshold = 4.0;
    material.transparency = -1.0;
    assert_eq!(material_alpha_params(&material), [2.0, 0.0, 1.0, 0.0]);
}

#[test]
fn character_alpha_split_requires_an_unfaded_threshold_blend() {
    let mut material = fallback_material();
    material.alpha_mode = MaterialAlphaMode::Blend;
    material.shader_package_name = Some("character.shpk".into());
    assert!(!has_character_alpha_split(&material));
    material.alpha_threshold = 0.5;
    assert!(has_character_alpha_split(&material));
    assert_eq!(material_alpha_composition_params(&material)[2], 1.);
    material.opacity = 0.5;
    assert!(!has_character_alpha_split(&material));
    material.opacity = 1.;
    material.draw_depth_mode = MaterialDrawDepthMode::Dither;
    assert!(!has_character_alpha_split(&material));
    material.draw_depth_mode = MaterialDrawDepthMode::None;
    for package in ["charactertransparency.shpk", "hair.shpk", "characterglass.shpk"] {
        material.shader_package_name = Some(package.into());
        assert!(!has_character_alpha_split(&material), "{package}");
    }
}

#[test]
fn material_alpha_composition_params_scope_vertex_alpha_remap_to_dxbc_packages() {
    let mut material = fallback_material();
    material.vertex_alpha_to_one = 0.01;
    assert_eq!(
        material_alpha_composition_params(&material),
        [0.01, 0.0, 0.0, 0.0]
    );

    for package in [
        "character.shpk",
        "characterlegacy.shpk",
        "characterglass.shpk",
    ] {
        material.shader_package_name = Some(package.to_string());
        assert_eq!(
            material_alpha_composition_params(&material),
            [0.01, 1.0, 0.0, 0.0]
        );
    }

    material.shader_package_name = Some("charactertattoo.shpk".to_string());
    assert_eq!(
        material_alpha_composition_params(&material),
        [0.01, 0.0, 0.0, 0.0]
    );
    material.vertex_alpha_to_one = f32::NAN;
    assert_eq!(
        material_alpha_composition_params(&material),
        [0.0, 0.0, 0.0, 0.0]
    );
}

#[test]
fn material_alpha_policy_params_encode_prepared_shader_policy() {
    let mut prepared = PreparedMaterial {
        render_pass: PreparedRenderPass::Transparent,
        shader_family: MaterialShaderFamily::CharacterTransparency,
        flow_mode: MaterialFlowMode::Standard,
        value_mode: crate::render::MaterialValueMode::Single,
        value_mode_raw: None,
        sub_color_mode: crate::render::MaterialSubColorMode::None,
        decal_color_mode: crate::render::MaterialDecalColorMode::Off,
        decal_color_mode_raw: None,
        skin_value_mode: crate::render::MaterialSkinValueMode::None,
        lightshaft_type: crate::render::MaterialLightShaftType::None,
        lightshaft_type_raw: None,
        alpha_policy: crate::render::PreparedMaterialAlphaPolicy {
            source: PreparedAlphaSource::NormalBlue,
            draw_depth_mode: MaterialDrawDepthMode::Dither,
            lighting_enabled: false,
        },
        texture_bindings: PreparedTextureBindings::default(),
        texture_sampling: PreparedTextureSamplingSet::default(),
        uv_sources: PreparedMaterialUvSources::default(),
        feature_flags: PreparedMaterialFeatureFlags::default(),
        unsupported_inputs: PreparedMaterialUnsupportedInputs::default(),
        resource_availability: PreparedMaterialResourceAvailability::default(),
        runtime_fallbacks: PreparedMaterialRuntimeFallbacks::default(),
        runtime_input_requirements: PreparedMaterialRuntimeInputRequirements::default(),
        render_backfaces: true,
    };
    assert_eq!(material_alpha_policy_params(prepared), [2.0, 0.0, 1.0, 1.0]);

    prepared.render_pass = PreparedRenderPass::Glass;
    prepared.alpha_policy.source = PreparedAlphaSource::BaseColorAlpha;
    prepared.alpha_policy.draw_depth_mode = MaterialDrawDepthMode::None;
    prepared.alpha_policy.lighting_enabled = true;
    assert_eq!(material_alpha_policy_params(prepared), [1.0, 1.0, 0.0, 2.0]);

    prepared.render_pass = PreparedRenderPass::Transparent;
    prepared.alpha_policy.source = PreparedAlphaSource::MaterialTransparency;
    assert_eq!(material_alpha_policy_params(prepared), [3.0, 1.0, 0.0, 1.0]);

    prepared.alpha_policy.source = PreparedAlphaSource::NormalAlpha;
    assert_eq!(material_alpha_policy_params(prepared), [4.0, 1.0, 0.0, 1.0]);
}

#[test]
fn material_water_colors_preserve_finite_shader_inputs() {
    let mut material = fallback_material();
    material.water_deep_color = [0.1, 0.2, 0.3, 0.4];
    material.water_refraction_color = [0.5, 0.6, 0.7, 0.8];
    material.water_whitecap_color = [0.9, 1.0, 1.1, 0.25];
    assert_eq!(material_water_deep_color(&material), [0.1, 0.2, 0.3, 0.4]);
    assert_eq!(
        material_water_refraction_color(&material),
        [0.5, 0.6, 0.7, 0.8]
    );
    assert_eq!(
        material_water_whitecap_color(&material),
        [0.9, 1.0, 1.1, 0.25]
    );

    material.water_deep_color = [f32::NAN, 0.2, f32::INFINITY, 0.4];
    assert_eq!(
        material_water_deep_color(&material),
        [0.3529, 0.2, 0.3921, 0.4]
    );
}

#[test]
fn material_detail_params_preserve_detail_uv_values() {
    let mut material = fallback_material();
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_detail_params(&material, prepared),
        [0.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(material_detail_color(&material), [0.5, 0.5, 0.5, 1.0]);
    assert_eq!(material_multi_detail_color(&material), [0.5, 0.5, 0.5, 1.0]);
    assert_eq!(material_detail_color_uv_scale(&material), [4.0; 4]);
    assert_eq!(material_detail_normal_uv_scale(&material), [4.0; 4]);

    material.detail_id = 3.0;
    material.multi_detail_id = 5.0;
    material.detail_color = [0.2, 0.4, 0.6, 0.8];
    material.multi_detail_color = [0.1, 0.3, 0.5, 0.7];
    material.detail_color_uv_scale = [8.0, 6.0, 4.0, 2.0];
    material.detail_normal_uv_scale = [7.0, 5.0, 3.0, 1.0];
    material.shader_package_name = Some("bg.shpk".to_string());
    material.value_mode = MaterialValueMode::Multi;
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_detail_params(&material, prepared),
        [3.0, 5.0, 1.0, 0.0]
    );
    material.value_mode = MaterialValueMode::Single;
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_detail_params(&material, prepared),
        [3.0, 5.0, 0.0, 0.0]
    );
    material.value_mode = MaterialValueMode::Multi;
    assert_eq!(material_detail_color(&material), [0.2, 0.4, 0.6, 0.8]);
    assert_eq!(material_multi_detail_color(&material), [0.1, 0.3, 0.5, 0.7]);
    assert_eq!(
        material_detail_color_uv_scale(&material),
        [8.0, 6.0, 4.0, 2.0]
    );
    assert_eq!(
        material_detail_normal_uv_scale(&material),
        [7.0, 5.0, 3.0, 1.0]
    );

    material.detail_id = f32::NAN;
    material.multi_detail_id = f32::INFINITY;
    material.detail_color = [0.25, f32::NAN, f32::INFINITY, 0.5];
    material.multi_detail_color = [f32::NEG_INFINITY, 0.3, 0.5, f32::NAN];
    material.detail_color_uv_scale = [1.0, f32::NAN, f32::INFINITY, 2.0];
    material.detail_normal_uv_scale = [f32::NEG_INFINITY, 3.0, 4.0, f32::NAN];
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_detail_params(&material, prepared),
        [0.0, 0.0, 1.0, 0.0]
    );
    assert_eq!(material_detail_color(&material), [0.25, 0.5, 0.5, 0.5]);
    assert_eq!(material_multi_detail_color(&material), [0.5, 0.3, 0.5, 1.0]);
    assert_eq!(
        material_detail_color_uv_scale(&material),
        [1.0, 4.0, 4.0, 2.0]
    );
    assert_eq!(
        material_detail_normal_uv_scale(&material),
        [4.0, 3.0, 4.0, 4.0]
    );
}

#[test]
fn material_shader_colors_preserve_material_constants() {
    let mut material = fallback_material();
    assert_eq!(material_shader_diffuse_color(&material), [1.0; 4]);
    assert_eq!(material_shader_multi_diffuse_color(&material), [1.0; 4]);
    assert_eq!(
        material_shader_emissive_color(&material),
        [0.0, 0.0, 0.0, 1.0]
    );
    assert_eq!(
        material_shader_multi_emissive_color(&material),
        [0.0, 0.0, 0.0, 1.0]
    );

    material.shader_diffuse_color = [0.8, 0.7, 0.6, 0.5];
    material.shader_multi_diffuse_color = [0.6, 0.7, 0.8, 0.9];
    material.shader_emissive_color = [0.1, 0.2, 0.3, 1.0];
    material.shader_multi_emissive_color = [0.4, 0.5, 0.6, 1.0];
    assert_eq!(
        material_shader_diffuse_color(&material),
        [0.8, 0.7, 0.6, 0.5]
    );
    assert_eq!(
        material_shader_multi_diffuse_color(&material),
        [0.6, 0.7, 0.8, 0.9]
    );
    assert_eq!(
        material_shader_emissive_color(&material),
        [0.1, 0.2, 0.3, 1.0]
    );
    assert_eq!(
        material_shader_multi_emissive_color(&material),
        [0.4, 0.5, 0.6, 1.0]
    );

    material.shader_diffuse_color = [0.25, f32::NAN, f32::INFINITY, 0.5];
    material.shader_emissive_color = [f32::NEG_INFINITY, 0.2, 0.3, f32::NAN];
    assert_eq!(
        material_shader_diffuse_color(&material),
        [0.25, 1.0, 1.0, 0.5]
    );
    assert_eq!(
        material_shader_emissive_color(&material),
        [0.0, 0.2, 0.3, 1.0]
    );
}

#[test]
fn material_outline_specular_surface_params_preserve_shader_inputs() {
    let mut material = fallback_material();
    let unknown = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(material_outline_params(&material), [0.0, 0.0, 0.0, 0.0]);
    assert_eq!(material_specular_color_mask(&material), [1.0; 4]);
    assert_eq!(
        material_surface_params(&material, unknown),
        [1.0, 0.0, 0.0, 0.0]
    );

    material.shader_package_name = Some("character.shpk".to_string());
    material.outline_color = [0.1, 0.2, 0.3, 0.4];
    material.outline_width = 0.05;
    material.specular_color_mask = [0.7, 0.8, 0.9, 1.0];
    material.ssao_mask = 0.6;
    material.texture_mip_bias = -0.75;
    material.shadow_pos_offset = 0.125;
    assert_eq!(material_outline_params(&material), [0.1, 0.2, 0.3, 0.05]);
    assert_eq!(
        material_specular_color_mask(&material),
        [0.7, 0.8, 0.9, 1.0]
    );
    let character = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_surface_params(&material, character),
        [0.6, -0.75, 0.125, 1.0]
    );

    material.outline_color = [0.25, f32::NAN, f32::INFINITY, 0.5];
    material.outline_width = f32::NEG_INFINITY;
    material.specular_color_mask = [f32::NAN, 0.3, f32::INFINITY, 0.5];
    material.ssao_mask = f32::INFINITY;
    material.texture_mip_bias = f32::NAN;
    material.shadow_pos_offset = f32::NEG_INFINITY;
    assert_eq!(material_outline_params(&material), [0.25, 0.0, 0.0, 0.0]);
    assert_eq!(
        material_specular_color_mask(&material),
        [1.0, 0.3, 1.0, 0.5]
    );
    assert_eq!(
        material_surface_params(&material, character),
        [1.0, 0.0, 0.0, 1.0]
    );
}

#[test]
fn legacy_compatibility_specular_mode_is_key_aware() {
    let mut material = fallback_material();
    assert!(!material_is_character_legacy(&material));
    assert_eq!(material_family_params(&material), [0.0; 4]);
    assert_eq!(material_legacy_specular_mode(&material), 0.0);

    material.shader_package_name = Some("character.shpk".to_string());
    assert!(!material_is_character_legacy(&material));
    assert_eq!(material_family_params(&material), [0.0; 4]);
    material.color_table_rows = Some(vec![crate::render::ColorTableRowColors::default()]);
    assert_eq!(material_family_params(&material), [0.0, 1.0, 0.0, 0.0]);

    material.shader_package_name = Some("characterlegacy.shpk".to_string());
    assert!(material_is_character_legacy(&material));
    assert_eq!(material_family_params(&material), [1.0, 1.0, 0.0, 0.0]);
    material.value_mode = crate::render::MaterialValueMode::Compatibility;
    assert_eq!(material_legacy_specular_mode(&material), 1.0);

    material.specular_type = MaterialSpecularType::Mask;
    assert_eq!(material_legacy_specular_mode(&material), 2.0);

    material.specular_type = MaterialSpecularType::Unknown;
    assert_eq!(material_legacy_specular_mode(&material), 0.0);

    material.specular_type = MaterialSpecularType::Mask;
    material.value_mode = crate::render::MaterialValueMode::MultiMaterial;
    assert_eq!(material_legacy_specular_mode(&material), 0.0);

    material.shader_package_name = Some("CharacterLegacy.SHPK".to_string());
    assert!(material_is_character_legacy(&material));
    material.shader_package_name = Some("character.shpk".to_string());
    assert!(!material_is_character_legacy(&material));
}

#[test]
fn material_uv_scroll_preserves_scroll_multipliers() {
    let mut material = fallback_material();
    assert_eq!(material_uv_scroll(&material), [0.0; 4]);

    material.uv_scroll = [-10.0, 20.0, -30.0, 40.0];
    assert_eq!(material_uv_scroll(&material), [-10.0, 20.0, -30.0, 40.0]);

    material.uv_scroll = [1.0, f32::NAN, f32::INFINITY, 2.0];
    assert_eq!(material_uv_scroll(&material), [1.0, 0.0, 0.0, 2.0]);
}

#[test]
fn material_optics_movement_and_shaft_are_family_gated() {
    let mut m = fallback_material();
    m.glass_ior = 1.5;
    m.glass_thickness_max = 0.08;
    m.vertex_movement_max_length = 5.;
    m.lightshaft_angle_clip = 0.025;
    m.lightshaft_near_clip = 0.5;
    assert_eq!(
        material_glass_optics(&m, MaterialShaderFamily::CharacterGlass),
        [1.5, 0.08, 1., 0.]
    );
    assert_eq!(
        material_glass_optics(&m, MaterialShaderFamily::Character),
        [0.; 4]
    );
    let wind = material_movement_and_shaft(&m, MaterialShaderFamily::Hair);
    assert!((wind[1] - 0.05).abs() < 1e-6);
    assert_eq!((wind[0], wind[3]), (1., 0.));
    let shaft = material_movement_and_shaft(&m, MaterialShaderFamily::LightShaft);
    assert_eq!((shaft[0], shaft[2], shaft[3]), (0., 0.025, 0.5));
    m.shader_package_name = Some("lightshaft.shpk".into());
    assert_eq!(
        crate::assets::model::prepare_material_for_draw_role(Some(&m), ModelMeshDrawRole::Normal)
            .render_pass,
        PreparedRenderPass::AdditiveLightShaft
    );
}

#[test]
fn material_lightshaft_params_preserve_shader_inputs() {
    let mut material = fallback_material();
    assert_eq!(material_lightshaft_color(&material), [1.0; 4]);
    assert_eq!(material_lightshaft_tex_anim(&material), [0.0; 4]);
    assert_eq!(material_lightshaft_tex_u(&material), [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(material_lightshaft_tex_v(&material), [0.0, 1.0, 0.0, 0.0]);
    assert_eq!(material_lightshaft_ray(&material), [0.0; 4]);
    assert_eq!(draw_role_params(ModelMeshDrawRole::Normal), [0.0; 4]);
    assert_eq!(
        draw_role_params(ModelMeshDrawRole::LightShaft),
        [1.0, 0.0, 0.0, 0.0]
    );
    assert_eq!(
        draw_role_params(ModelMeshDrawRole::CrestChange),
        [0.0, 1.0, 0.0, 0.0]
    );
    assert_eq!(
        draw_role_params(ModelMeshDrawRole::MaterialChange),
        [0.0, 0.0, 1.0, 0.0]
    );

    material.lightshaft_color = [0.2, 0.4, 0.6, 0.8];
    material.lightshaft_tex_anim = [0.1, 0.2, 0.3, 0.4];
    material.lightshaft_tex_u = [1.5, 0.5, 0.25, 0.0];
    material.lightshaft_tex_v = [0.25, 1.75, 0.5, 0.0];
    material.lightshaft_ray = [2.0, 3.0, 4.0, 5.0];
    assert_eq!(material_lightshaft_color(&material), [0.2, 0.4, 0.6, 0.8]);
    assert_eq!(
        material_lightshaft_tex_anim(&material),
        [0.1, 0.2, 0.3, 0.4]
    );
    assert_eq!(material_lightshaft_tex_u(&material), [1.5, 0.5, 0.25, 0.0]);
    assert_eq!(material_lightshaft_tex_v(&material), [0.25, 1.75, 0.5, 0.0]);
    assert_eq!(material_lightshaft_ray(&material), [2.0, 3.0, 4.0, 5.0]);

    material.lightshaft_color = [0.2, f32::NAN, f32::INFINITY, 0.8];
    material.lightshaft_tex_u = [f32::NAN, 0.5, f32::INFINITY, 0.0];
    assert_eq!(material_lightshaft_color(&material), [0.2, 1.0, 1.0, 0.8]);
    assert_eq!(material_lightshaft_tex_u(&material), [1.0, 0.5, 0.0, 0.0]);
}

#[test]
fn material_uv_source_params_preserve_prepared_texture_sources() {
    let prepared = PreparedMaterial {
        render_pass: PreparedRenderPass::Opaque,
        shader_family: MaterialShaderFamily::Character,
        flow_mode: MaterialFlowMode::Standard,
        value_mode: crate::render::MaterialValueMode::Single,
        value_mode_raw: None,
        sub_color_mode: crate::render::MaterialSubColorMode::None,
        decal_color_mode: crate::render::MaterialDecalColorMode::Off,
        decal_color_mode_raw: None,
        skin_value_mode: crate::render::MaterialSkinValueMode::None,
        lightshaft_type: crate::render::MaterialLightShaftType::None,
        lightshaft_type_raw: None,
        alpha_policy: crate::render::PreparedMaterialAlphaPolicy::default(),
        texture_bindings: PreparedTextureBindings::default(),
        texture_sampling: PreparedTextureSamplingSet::default(),
        uv_sources: PreparedMaterialUvSources {
            textures: PreparedTextureUvSources {
                base_color: PreparedUvSource::Uv0,
                secondary_base_color: PreparedUvSource::Uv0,
                normal: PreparedUvSource::Uv1,
                secondary_normal: PreparedUvSource::Uv0,
                mask: PreparedUvSource::Uv2,
                skin_diffuse: PreparedUvSource::Uv2,
                skin_normal: PreparedUvSource::Uv2,
                skin_mask: PreparedUvSource::Uv2,
                material_map: PreparedUvSource::Uv3,
                multi_map: PreparedUvSource::Uv3,
                specular: PreparedUvSource::Uv2,
                secondary_specular: PreparedUvSource::Uv0,
                emissive: PreparedUvSource::Uv1,
                environment: PreparedUvSource::Uv0,
                index: PreparedUvSource::Uv1,
                other: PreparedUvSource::Uv2,
            },
            scroll: PreparedTextureScrollSet {
                base_color: true,
                normal: true,
                specular: true,
                ..PreparedTextureScrollSet::default()
            },
            uv0_scroll: PreparedUvSource::Uv0,
            uv1_scroll: PreparedUvSource::Uv1,
        },
        feature_flags: PreparedMaterialFeatureFlags::default(),
        unsupported_inputs: PreparedMaterialUnsupportedInputs::default(),
        resource_availability: PreparedMaterialResourceAvailability::default(),
        runtime_fallbacks: PreparedMaterialRuntimeFallbacks::default(),
        runtime_input_requirements: PreparedMaterialRuntimeInputRequirements::default(),
        render_backfaces: true,
    };

    assert_eq!(
        material_uv_source_params(prepared),
        (
            [0.0, 1.0, 2.0, 3.0],
            [3.0, 2.0, 1.0, 0.0],
            [0.0; 4],
            [1.0, 2.0, 0.0, 0.0]
        )
    );
    assert_eq!(
        material_uv_scroll_mask_params(prepared),
        (
            [1.0, 1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0; 4],
            [0.0; 4],
        )
    );
}

#[test]
fn material_feature_params_encode_prepared_flow_policy() {
    let mut prepared = prepare_material_for_draw_role(None, ModelMeshDrawRole::Normal);
    assert_eq!(material_feature_params(prepared), [0.0; 4]);

    prepared.feature_flags.uses_flow = true;
    assert_eq!(material_feature_params(prepared), [1.0, 0.0, 0.0, 0.0]);

    prepared.shader_family = MaterialShaderFamily::Water;
    assert_eq!(material_feature_params(prepared), [1.0, 1.0, 0.0, 0.0]);
}

#[test]
fn secondary_scroll_maps_reuse_extra_bindings_with_presence_flags() {
    let mut material = fallback_material();
    material.shader_package_name = Some("bguvscroll.shpk".to_string());
    material.value_mode = crate::render::MaterialValueMode::Multi;
    material.secondary_base_color_texture = Some(0);
    material.secondary_normal_texture = Some(1);
    material.secondary_specular_texture = Some(99);
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![material.clone()],
        textures: vec![
            test_texture(crate::render::ModelTextureKind::SecondaryBaseColor),
            test_texture(crate::render::ModelTextureKind::SecondaryNormal),
        ],
        meshes: Vec::new(),
    };
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);

    assert!(prepared.feature_flags.uses_secondary_maps);
    assert_eq!(material_feature_params(prepared), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(
        material_secondary_map_params(&material, &model, prepared),
        [1.0, 1.0, 0.0, 1.0]
    );
    assert_eq!(material_uv_source_params(prepared).2, [1.0, 1.0, 1.0, 0.0]);
    assert_eq!(
        material_uv_scroll_mask_params(prepared).2,
        [1.0, 1.0, 1.0, 0.0]
    );
}

#[test]
fn lightshaft_sampler1_reuses_only_the_secondary_color_binding() {
    let mut material = fallback_material();
    material.shader_package_name = Some("lightshaft.shpk".to_string());
    material.secondary_base_color_texture = Some(0);
    material.secondary_normal_texture = Some(1);
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![material.clone()],
        textures: vec![
            test_texture(crate::render::ModelTextureKind::SecondaryBaseColor),
            test_texture(crate::render::ModelTextureKind::SecondaryNormal),
        ],
        meshes: Vec::new(),
    };
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::LightShaft);

    assert!(prepared.feature_flags.uses_secondary_maps);
    assert!(!prepared.feature_flags.uses_scroll);
    assert_eq!(material_feature_params(prepared), [0.0, 0.0, 1.0, 0.0]);
    assert_eq!(
        material_secondary_map_params(&material, &model, prepared),
        [1.0, 0.0, 0.0, 0.0]
    );
}

#[test]
fn gpu_vertex_layout_exposes_extended_model_channels() {
    let layout = GpuVertex::layout();

    assert_eq!(
        layout.array_stride,
        std::mem::size_of::<GpuVertex>() as wgpu::BufferAddress
    );
    assert_eq!(layout.step_mode, wgpu::VertexStepMode::Vertex);
    assert_eq!(
        layout
            .attributes
            .iter()
            .map(|attribute| (
                attribute.shader_location,
                attribute.offset,
                attribute.format
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                0,
                std::mem::offset_of!(GpuVertex, position) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x3
            ),
            (
                1,
                std::mem::offset_of!(GpuVertex, normal) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x3
            ),
            (
                2,
                std::mem::offset_of!(GpuVertex, texcoord0) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                3,
                std::mem::offset_of!(GpuVertex, bitangent) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                4,
                std::mem::offset_of!(GpuVertex, color) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                5,
                std::mem::offset_of!(GpuVertex, texcoord1) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                6,
                std::mem::offset_of!(GpuVertex, texcoord2) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x2
            ),
            (
                7,
                std::mem::offset_of!(GpuVertex, texcoord5) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                8,
                std::mem::offset_of!(GpuVertex, color1) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                9,
                std::mem::offset_of!(GpuVertex, normal1) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x3
            ),
            (
                10,
                std::mem::offset_of!(GpuVertex, bitangent1) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                11,
                std::mem::offset_of!(GpuVertex, flow0) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                12,
                std::mem::offset_of!(GpuVertex, flow1) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                13,
                std::mem::offset_of!(GpuVertex, joints) as wgpu::BufferAddress,
                wgpu::VertexFormat::Uint32x2
            ),
            (
                14,
                std::mem::offset_of!(GpuVertex, weights0) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
            (
                15,
                std::mem::offset_of!(GpuVertex, weights1) as wgpu::BufferAddress,
                wgpu::VertexFormat::Float32x4
            ),
        ]
    );
    assert_eq!(
        std::mem::size_of::<GpuVertex>(),
        228,
        "u32 槽位排在 f32 前，全部字段 4 字节对齐、无填充"
    );
}

#[test]
fn flatten_model_filters_non_surface_roles_but_keeps_additive_lightshafts() {
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![fallback_material()],
        textures: Vec::new(),
        meshes: vec![
            test_mesh("normal", 0.0),
            test_mesh("shadow", 1.0),
            test_mesh("terrainShadow", 2.0),
            test_mesh("verticalFog", 3.0),
            test_mesh("lightShaft", 4.0),
            test_mesh("materialChange", 5.0),
            test_mesh("glass", 6.0),
        ],
    };

    let (vertices, indices, batches) = flatten_model(&model);

    assert_eq!(vertices.len(), 12);
    assert_eq!(indices.len(), 12);
    assert_eq!(batches.len(), 4);
    assert_eq!(batches[0].pass(), PreparedRenderPass::Opaque);
    assert_eq!(batches[1].pass(), PreparedRenderPass::AdditiveLightShaft);
    assert_eq!(batches[1].layout, MaterialLayoutKind::SpecialLightShaft);
    assert_eq!(batches[2].pass(), PreparedRenderPass::Opaque);
    assert_eq!(batches[3].pass(), PreparedRenderPass::Glass);
    assert_eq!(
        batches
            .iter()
            .map(|batch| batch.draw_role)
            .collect::<Vec<_>>(),
        vec![
            ModelMeshDrawRole::Normal,
            ModelMeshDrawRole::LightShaft,
            ModelMeshDrawRole::MaterialChange,
            ModelMeshDrawRole::Glass
        ]
    );
}

#[test]
fn flatten_model_skips_hidden_meshes_entirely() {
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![fallback_material()],
        textures: Vec::new(),
        meshes: vec![
            test_mesh("normal", 0.0),
            test_mesh("glass", 3.0),
            test_mesh("normal", 6.0),
        ],
    };

    // 隐藏下标 1（glass）：连同透明批次一并跳过，其余网格照常展平。
    let (vertices, indices, batches) = flatten_model_with_options(
        &model,
        PreparedModelOptions::default().with_hidden_mesh_indices(vec![1]),
    );

    assert_eq!(vertices.len(), 6);
    assert_eq!(indices.len(), 6);
    assert_eq!(batches.len(), 2);
    assert!(
        batches
            .iter()
            .all(|batch| batch.pass() == PreparedRenderPass::Opaque)
    );
    // 不隐藏时 glass 批次在场（对照，确保隐藏是标签生效而非数据差异）。
    let (_, _, all_batches) = flatten_model(&model);
    assert_eq!(all_batches.len(), 3);
}

#[test]
fn flatten_model_preserves_extended_vertex_channels() {
    let mut mesh = test_mesh("normal", 0.0);
    mesh.vertices[0].uv1 = [0.1, 0.2];
    mesh.vertices[0].uv2 = [0.3, 0.4];
    mesh.vertices[0].uv3 = [0.5, 0.6];
    mesh.vertices[0].texcoord2 = Some([0.572265625, -3.24609375]);
    mesh.vertices[0].texcoord5 = Some([0., 1., 0., 0.]);
    mesh.vertices[0].color1 = Some([0.7, 0.8, 0.9, 1.0]);
    mesh.vertices[0].normal1 = Some([1.0, 0.0, 0.0]);
    mesh.vertices[0].bitangent1 = Some([0.0, 1.0, 0.0, -1.0]);
    mesh.vertices[0].flow0 = Some([0.11, 0.22, 0.33, 0.44]);
    mesh.vertices[0].flow1 = Some([0.55, 0.66, 0.77, 0.88]);
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![fallback_material()],
        textures: Vec::new(),
        meshes: vec![mesh],
    };

    let (vertices, _, _) = flatten_model(&model);

    assert_eq!(vertices[0].texcoord0, [0., 0., 0.1, 0.2]);
    assert_eq!(vertices[0].texcoord1, [0.3, 0.4, 0.5, 0.6]);
    assert_eq!(vertices[0].texcoord2, [0.572265625, -3.24609375]);
    assert_eq!(vertices[0].texcoord5, [0., 1., 0., 0.]);
    assert_eq!(vertices[0].color1, [0.7, 0.8, 0.9, 1.0]);
    assert_eq!(vertices[0].normal1, [1.0, 0.0, 0.0]);
    assert_eq!(vertices[0].bitangent1, [0.0, 1.0, 0.0, -1.0]);
    assert_eq!(vertices[0].flow0, [0.11, 0.22, 0.33, 0.44]);
    assert_eq!(vertices[0].flow1, [0.55, 0.66, 0.77, 0.88]);
    assert_eq!(vertices[1].color1, [1.0, 1.0, 1.0, -1.0]);
    assert_eq!(vertices[1].normal1, [0.0, 1.0, 0.0]);
    assert_eq!(vertices[1].bitangent1, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(vertices[1].flow0, [0.0; 4]);
    assert_eq!(vertices[1].flow1, [0.0; 4]);
    // 无蒙皮数据的默认槽位：joint 0 + 全重 1.0 在 slot0（joint 数 0 的旧
    // shader 分支下不读取，渲染与非蒙皮路径逐位一致）。
    assert_eq!(vertices[0].joints, [0; 2]);
    assert_eq!(vertices[0].weights0, [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(vertices[0].weights1, [0.0; 4]);
}

fn skinned_test_mesh() -> crate::render::ModelMesh {
    let mut mesh = test_mesh("normal", 0.0);
    mesh.submesh = Some(crate::assets::ModelSubmeshInfo {
        index: 0,
        table_index: 0,
        imc_attribute_mask: None,
        attribute_index_mask: 0,
        attribute_index_mask_hex: "0x0".to_string(),
        attribute_names: Vec::new(),
        bone_start_index: 0,
        bone_count: 2,
    });
    mesh.bone_table = Some(crate::assets::ModelBoneTable {
        index: 0,
        bone_count: 2,
        bone_indices: vec![0, 1],
        bone_names: vec![Some("n_root".to_string()), Some("n_spine".to_string())],
    });
    mesh.vertices[0].blend_weights = Some(crate::assets::ModelBlendWeights {
        count: 2,
        values: [0.8, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    });
    mesh.vertices[0].blend_indices = Some(crate::assets::ModelBlendIndices {
        count: 2,
        values: [0, 1, 0, 0, 0, 0, 0, 0],
    });
    mesh.vertices[1].blend_weights = Some(crate::assets::ModelBlendWeights {
        count: 1,
        values: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    });
    mesh.vertices[1].blend_indices = Some(crate::assets::ModelBlendIndices {
        count: 1,
        values: [1, 0, 0, 0, 0, 0, 0, 0],
    });
    mesh
}

fn skinned_test_skeleton() -> crate::assets::ModelSkeleton {
    crate::assets::ModelSkeleton {
        bone_names: vec!["n_root".to_string(), "n_spine".to_string()],
        parent_indices: vec![-1, 0],
        rest_pose: vec![crate::assets::BoneTransform::IDENTITY; 2],
        body_scaling: None,
    }
}

#[test]
fn mdl_lod_selects_one_authored_level_at_each_boundary() {
    use crate::assets::model::ModelMeshLod;
    let full = ModelMeshLod { level: 0, ranges: [Some(4.0), Some(16.0), Some(0.0)] };
    for (distance, expected) in [(28.99, 0), (29.0, 1), (40.99, 1), (41.0, 2), (100.0, 2)] {
        assert_eq!(full.selected_level(distance, None), Some(expected));
    }
    let sparse = ModelMeshLod { ranges: [Some(4.0), None, Some(0.0)], ..full };
    assert_eq!(sparse.selected_level(1.0, Some(1)), Some(0));
    assert_eq!(sparse.selected_level(29.0, None), Some(2));
    let missing_near = ModelMeshLod { ranges: [None, Some(0.0), Some(0.0)], ..full };
    assert_eq!(missing_near.selected_level(0.0, Some(0)), Some(1));
    assert_eq!(missing_near.selected_level(25.0, None), Some(2));
    assert_eq!(ModelMeshLod::default().selected_level(100.0, Some(2)), Some(0));
}

#[test]
fn flatten_model_with_skeleton_builds_joint_table_and_remaps_vertices() {
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![fallback_material()],
        textures: Vec::new(),
        meshes: vec![skinned_test_mesh()],
    };
    let skeleton = skinned_test_skeleton();

    let FlattenedModel {
        vertices,
        joint_names,
        ..
    } = flatten_model_with_options_and_skeleton(
        &model,
        PreparedModelOptions::default(),
        Some(&skeleton),
    );

    assert_eq!(joint_names, ["n_root", "n_spine"]);
    // 顶点 0：双骨权重按 bone_table 绝对下标 0/1 映射到 joint 0/1，
    // 原始量化权重原样传递（GPU 按和归一）；8 个 u8 索引低字节在前打包。
    assert_eq!(
        vertices[0].joints,
        [
            u32::from_le_bytes([0, 1, 0, 0]),
            u32::from_le_bytes([0, 0, 0, 0])
        ]
    );
    assert_eq!(vertices[0].weights0, [0.8, 0.2, 0.0, 0.0]);
    // 顶点 1：单骨 n_spine → joint 1。
    assert_eq!(vertices[1].joints, [u32::from_le_bytes([1, 0, 0, 0]), 0]);
    assert_eq!(vertices[1].weights0, [1.0, 0.0, 0.0, 0.0]);
    // 顶点 2 无 blend 数据 → 默认槽位。
    assert_eq!(vertices[2].joints, [0; 2]);
    assert_eq!(vertices[2].weights0, [1.0, 0.0, 0.0, 0.0]);
}

#[test]
fn flatten_model_with_skeleton_merges_bone_names_across_meshes() {
    let mut second = skinned_test_mesh();
    second.bone_table = Some(crate::assets::ModelBoneTable {
        index: 0,
        bone_count: 1,
        bone_indices: vec![1],
        bone_names: vec![Some("n_spine".to_string())],
    });
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![fallback_material()],
        textures: Vec::new(),
        meshes: vec![skinned_test_mesh(), second],
    };
    let skeleton = skinned_test_skeleton();

    let FlattenedModel {
        vertices,
        joint_names,
        ..
    } = flatten_model_with_options_and_skeleton(
        &model,
        PreparedModelOptions::default(),
        Some(&skeleton),
    );

    // 跨 mesh 同名骨骼只进一次 joint 表；第二个 mesh 的 n_spine 引用映射到 joint 1。
    assert_eq!(joint_names, ["n_root", "n_spine"]);
    assert_eq!(vertices[3].joints, [u32::from_le_bytes([1, 0, 0, 0]), 0]);
}

#[test]
fn remap_vertex_skinning_uses_absolute_bone_table_index() {
    let mut vertex = test_vertex([0.0; 3]);
    vertex.blend_weights = Some(crate::assets::ModelBlendWeights {
        count: 1,
        values: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
    });
    vertex.blend_indices = Some(crate::assets::ModelBlendIndices {
        count: 1,
        values: [2, 0, 0, 0, 0, 0, 0, 0],
    });
    let bone_table = crate::assets::ModelBoneTable {
        index: 0,
        bone_count: 4,
        bone_indices: vec![0, 1, 2, 3],
        bone_names: vec![
            Some("a".to_string()),
            Some("b".to_string()),
            Some("c".to_string()),
            Some("d".to_string()),
        ],
    };
    // blend 索引是 bone_table 的绝对下标（d0001e0001_dwn 实测：submesh
    // 窗口基址 bone_start_index 不参与重映射，按窗口偏移会把网格撕碎）。
    // 索引 2 → bone_table[2] = "c"，与 submesh 声明的窗口无关。
    let joint_names = vec![
        "x".to_string(),
        "y".to_string(),
        "c".to_string(),
        "z".to_string(),
    ];
    let (joints, weights) = remap_vertex_skinning(&vertex, &bone_table, &joint_names);
    assert_eq!(joints[0], 2);
    assert_eq!(weights[0], 1.0);
}

#[test]
fn flatten_model_separates_independent_preview_components() {
    let model = std::rc::Rc::new(ComponentTestModel {
        data: crate::render::ModelData {
            bounds: crate::render::ModelBounds::default(),
            materials: vec![fallback_material()],
            textures: Vec::new(),
            meshes: vec![test_mesh("normal", 0.0), test_mesh("normal", 0.0)],
        },
        components: vec![0, 1],
    });

    let (vertices, _, _) = flatten_model(&model);
    let primary_max = vertices[..3]
        .iter()
        .map(|vertex| vertex.position[0])
        .fold(f32::NEG_INFINITY, f32::max);
    let secondary_min = vertices[3..]
        .iter()
        .map(|vertex| vertex.position[0])
        .fold(f32::INFINITY, f32::min);

    assert!(
        secondary_min - primary_max >= 0.04,
        "components must keep a visible preview gap"
    );
}

#[test]
fn flatten_model_overlaps_components_when_preview_layout_disabled() {
    // 角色拼装：component_preview_layout=false 时全部件原位重叠（全零偏移）。
    let model = std::rc::Rc::new(ComponentTestModel {
        data: crate::render::ModelData {
            bounds: crate::render::ModelBounds::default(),
            materials: vec![fallback_material()],
            textures: Vec::new(),
            meshes: vec![test_mesh("normal", 0.0), test_mesh("normal", 5.0)],
        },
        components: vec![0, 1],
    });

    let (vertices, _, _) = flatten_model_with_options(
        &model,
        PreparedModelOptions::default().with_component_preview_layout(false),
    );
    assert_eq!(vertices[0].position, [0.0, 0.0, 0.0]);
    assert_eq!(vertices[3].position, [5.0, 0.0, 0.0]);

    let (vertices, _, _) = flatten_model_with_options(
        &model,
        PreparedModelOptions::default().with_component_preview_layout(true),
    );
    assert!(
        (vertices[3].position[0] - 5.0).abs() > 0.04,
        "layout enabled must spread components apart from their source positions"
    );
}

#[test]
fn mdl_attachment_offsets_match_flattened_vertices_and_shape_layout() {
    let mut primary = test_mesh("normal", 0.0);
    primary.path = "main.mdl#part-0".into();
    let shape = crate::render::ModelShapeInfo {
        index: 0,
        name: Some("extended".into()),
        shape_index_mask: 1,
        shape_index_mask_hex: "0x1".into(),
        shape_mesh_index: 0,
        shape_value_count: 1,
    };
    primary.shape_influences.push(shape.clone());
    primary.shape_targets.push(crate::render::ModelShapeTarget {
        shape,
        vertex_deltas: vec![crate::render::ModelShapeVertexDelta {
            vertex_index: 0,
            position: [5.0, 0.0, 0.0],
            normal: [0.0; 3],
        }],
    });
    let mut secondary = test_mesh("normal", 4.0);
    secondary.path = "sub.mdl#part-0".into();
    let model = ComponentTestModel {
        data: crate::render::ModelData {
            bounds: Default::default(),
            materials: vec![fallback_material()],
            textures: Vec::new(),
            meshes: vec![primary, secondary],
        },
        components: vec![0, 1],
    };
    let mut primary_offsets = Vec::new();
    for (layout, shape) in [(true, 0), (true, 1), (false, 1)] {
        let flattened = flatten_model_with_options_and_skeleton(
            &model,
            PreparedModelOptions::default()
                .with_component_preview_layout(layout)
                .with_enabled_shape_mask(shape),
            None,
        );
        for (mesh_index, path) in ["main.mdl", "sub.mdl"].into_iter().enumerate() {
            let offset = flattened.mdl_preview_offsets[path];
            assert_eq!(flattened.draw_batches[mesh_index].model_path, path);
            if !layout {
                assert_eq!(offset, [0.0; 3]);
            }
            let source =
                model_mesh_vertices_with_shape_mask(&model.data.meshes[mesh_index], Some(shape));
            for (index, vertex) in source.iter().enumerate() {
                let actual = flattened.vertices[mesh_index * 3 + index].position;
                for axis in 0..3 {
                    assert!((actual[axis] - vertex.position[axis] - offset[axis]).abs() < 1e-6);
                }
            }
        }
        primary_offsets.push(flattened.mdl_preview_offsets["main.mdl"]);
        assert!(!flattened.mdl_preview_offsets.contains_key("unrelated.mdl"));
    }
    assert_ne!(
        primary_offsets[0], primary_offsets[1],
        "shape changes must update attachment placement"
    );
}

#[test]
fn material_character_color_channels_follow_shader_family() {
    let appearance = crate::render::CharacterAppearanceColors {
        skin: [0.60, 0.45, 0.35, 1.0],
        lip: [0.70, 0.30, 0.30, 0.80],
        main: [0.20, 0.15, 0.10, 1.0],
        mesh: [0.90, 0.85, 0.70, 1.0],
        left_iris: [0.10, 0.50, 0.20, 1.0],
        right_iris: [0.50, 0.20, 0.60, 1.0],
        option: [0.40, 0.60, 0.80, 1.0],
        decal: [0.30, 0.30, 0.35, 0.70],
        lipstick: true,
        highlights: true,
        face_paint_reversed: true,
    };
    let mut material = fallback_material();
    assert_eq!(
        material_character_color_channels(&material),
        CharacterColorChannels::default(),
        "materials without character colors keep every channel zeroed"
    );

    material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
        colors: appearance,
        decal_texture: Some(3),
    });
    // 非消费 family（character）不写通道。
    material.shader_package_name = Some("character.shpk".to_string());
    assert_eq!(
        material_character_color_channels(&material),
        CharacterColorChannels::default()
    );

    // skin family 全收：脸材质吃唇妆与面妆。
    material.shader_package_name = Some("skin.shpk".to_string());
    material.path =
        Some("chara/human/c0101/obj/face/f0001/material/mt_c0101f0001_fac_a.mtrl".to_string());
    let channels = material_character_color_channels(&material);
    assert_eq!(channels.skin, [0.60, 0.45, 0.35, 1.0]);
    assert_eq!(channels.lip, [0.70, 0.30, 0.30, 0.80]);
    assert_eq!(channels.decal, [0.30, 0.30, 0.35, 0.70]);
    assert_eq!(channels.decal_uv, [-1.0, 1.0, 1.0, 1.0]);
    assert_eq!(channels.main, [0.0; 4]);
    assert_eq!(channels.option, [0.0; 4]);
    // 身体 skin 材质不吃唇妆（无唇形遮罩）。
    material.path =
        Some("chara/human/c0101/obj/body/b0001/material/v0001/mt_c0101b0001_a.mtrl".to_string());
    let channels = material_character_color_channels(&material);
    assert_eq!(
        channels.lip, [0.0; 4],
        "body skin must not consume lip color"
    );
    assert_eq!(channels.skin, [0.60, 0.45, 0.35, 1.0]);
    // lipstick 关闭：脸材质也不吃唇妆。
    material.path =
        Some("chara/human/c0101/obj/face/f0001/material/mt_c0101f0001_fac_a.mtrl".to_string());
    material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
        colors: crate::render::CharacterAppearanceColors {
            lipstick: false,
            ..appearance
        },
        decal_texture: None,
    });
    let channels = material_character_color_channels(&material);
    assert_eq!(channels.lip, [0.0; 4]);
    assert_eq!(
        channels.decal, [0.0; 4],
        "missing decal texture keeps decal inactive"
    );
    assert_eq!(channels.decal_uv, [0.0; 4]);

    // hair family：收发色与挑染；mask 细节标记按材质路径（脸部 hair 材质关闭）。
    material.shader_package_name = Some("hair.shpk".to_string());
    material.path = Some(
        "chara/human/c1801/obj/hair/h0002/material/v0001/mt_c1801h0002_hir_a.mtrl".to_string(),
    );
    material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
        colors: appearance,
        decal_texture: None,
    });
    let channels = material_character_color_channels(&material);
    assert_eq!(channels.main, [0.20, 0.15, 0.10, 1.0]);
    assert_eq!(channels.mesh, [0.90, 0.85, 0.70, 1.0]);
    assert_eq!(channels.skin, [0.0; 4]);
    assert_eq!(
        channels.params,
        [1.0, 0.0, 0.0, 0.0],
        "hair part uses mask R channel as AO detail"
    );
    // 脸部 hair 材质（眉毛/睫毛）：mask R 同样是明暗细节图（眉发丝纹理 +
    // 睫毛区压暗），与头发一致走 mask 细节。
    material.path =
        Some("chara/human/c1801/obj/face/f0001/material/mt_c1801f0001_etc_a.mtrl".to_string());
    assert_eq!(
        material_character_color_channels(&material).params,
        [1.0, 0.0, 0.0, 0.0]
    );
    // highlights 关闭：挑染通道不激活。
    material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
        colors: crate::render::CharacterAppearanceColors {
            highlights: false,
            ..appearance
        },
        decal_texture: None,
    });
    assert_eq!(material_character_color_channels(&material).mesh, [0.0; 4]);

    // iris family：左右眼色激活标记恒为 1.0，与 limbal 强度解耦；option/skin 写入 RGB 供
    // iris.1:93-109 虹膜混入与眼白肤色调制，alpha 保持 0.0 避免触发非 Iris 回退覆写。
    material.shader_package_name = Some("iris.shpk".to_string());
    material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
        colors: crate::render::CharacterAppearanceColors {
            left_iris: [0.10, 0.50, 0.20, 0.0],
            right_iris: [0.50, 0.20, 0.60, 0.0],
            ..appearance
        },
        decal_texture: None,
    });
    let channels = material_character_color_channels(&material);
    assert_eq!(channels.left_iris, [0.10, 0.50, 0.20, 1.0]);
    assert_eq!(channels.right_iris, [0.50, 0.20, 0.60, 1.0]);
    assert_eq!(channels.option, [0.40, 0.60, 0.80, 0.0]);
    assert_eq!(channels.skin[3], 0.0);

    // charactertattoo family：收特征色。
    material.shader_package_name = Some("charactertattoo.shpk".to_string());
    let channels = material_character_color_channels(&material);
    assert_eq!(channels.option, [0.40, 0.60, 0.80, 1.0]);
}

#[test]
fn material_iris_params_gate_limbal_option_color_and_material_override() {
    let mut material = fallback_material();
    let non_iris = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_iris_params(&material, non_iris),
        ([0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4])
    );

    material.shader_package_name = Some("iris.shpk".to_string());
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(prepared.shader_family, MaterialShaderFamily::Iris);

    // 1. 无 character_colors 且无材质覆写：左右 limbal 默认 0.0，关闭环带。
    let (_, ring_color, ring_a, ring_b) = material_iris_params(&material, prepared);
    assert_eq!(ring_color, [0.0, 0.0, 0.0, 0.0]);
    assert_eq!(ring_a[3], 0.0, "left limbal defaults to 0.0");
    assert_eq!(ring_b[2], 0.0, "right limbal defaults to 0.0");
    assert_eq!(ring_b[3], 0.0, "no material override");

    // 2. 非敖龙族（limbal 均为 0.0）：关闭环带，但虹膜染色通道仍保持激活。
    let non_aura = crate::render::CharacterAppearanceColors {
        left_iris: [0.82, 0.0, 0.12, 0.0],
        right_iris: [0.82, 0.0, 0.12, 0.0],
        option: [0.9, 0.8, 0.7, 1.0],
        ..Default::default()
    };
    material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
        colors: non_aura,
        decal_texture: None,
    });
    let channels = material_character_color_channels(&material);
    assert_eq!(channels.left_iris, [0.82, 0.0, 0.12, 1.0]);
    assert_eq!(channels.right_iris, [0.82, 0.0, 0.12, 1.0]);
    let (_, ring_color, ring_a, ring_b) = material_iris_params(&material, prepared);
    assert_eq!(ring_color[3], 0.0, "non-Au Ra must disable ring");
    assert_eq!((ring_a[3], ring_b[2], ring_b[3]), (0.0, 0.0, 0.0));

    // 3. 敖龙族四态（0x00 / 0x40 / 0x20 / 0x60）：环色取 OptionColor（Palette 3）。
    let option_rgb = [0.70, 0.15, 0.45];
    for (left, right, expect_active) in [
        (0.0f32, 0.0f32, 0.0f32),
        (1.0, 0.0, 1.0),
        (0.0, 1.0, 1.0),
        (1.0, 1.0, 1.0),
    ] {
        material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
            colors: crate::render::CharacterAppearanceColors {
                left_iris: [0.2, 0.4, 0.6, left],
                right_iris: [0.2, 0.4, 0.6, right],
                option: [option_rgb[0], option_rgb[1], option_rgb[2], 1.0],
                ..Default::default()
            },
            decal_texture: None,
        });
        let (_, ring_color, ring_a, ring_b) = material_iris_params(&material, prepared);
        assert_eq!(ring_color, [option_rgb[0], option_rgb[1], option_rgb[2], expect_active]);
        assert_eq!(ring_a[3], left);
        assert_eq!(ring_b[2], right);
        assert_eq!(ring_b[3], 0.0, "Au Ra ring uses band^4, not override");
    }

    // 4. 材质覆写 0x58DE06E2：夕雾金环（emissive=0.25）即使 limbal==0 也启用覆写环带；
    // iris.1:106,110 对 g_WhiteEyeColor 与 G_IRIS_RING_OVERRIDE_COLOR 做平方上传（不误改 OptionColor）。
    material.white_eye_color = [0.72, 0.693, 0.67, 0.0];
    material.iris_white_eye_skin_mod = [0.3, 0.0];
    material.iris_option_color_mix = 0.5;
    material.iris_ring_color = [0.45, 0.3046, 0.18, 0.0];
    material.iris_ring_emissive_intensity = 0.25;
    material.character_colors = Some(crate::render::ModelMaterialCharacterColors {
        colors: non_aura,
        decal_texture: None,
    });
    let (white_eye, ring_color, ring_a, ring_b) = material_iris_params(&material, prepared);
    assert!((white_eye[0] - 0.72 * 0.72).abs() < 1e-6);
    assert!((white_eye[1] - 0.693 * 0.693).abs() < 1e-6);
    assert!((white_eye[2] - 0.67 * 0.67).abs() < 1e-6);
    assert_eq!(white_eye[3], 0.5);
    assert!((ring_color[0] - 0.45 * 0.45).abs() < 1e-6);
    assert!((ring_color[1] - 0.3046 * 0.3046).abs() < 1e-6);
    assert!((ring_color[2] - 0.18 * 0.18).abs() < 1e-6);
    assert_eq!(ring_color[3], 1.0);
    assert_eq!(ring_a[0], 0.25);
    assert_eq!(ring_b[3], 1.0, "material override flag set for band^2");
    let iris_channels = material_character_color_channels(&material);
    assert_eq!(iris_channels.params, [0.0, 0.0, 0.3, 0.0]);
    assert_eq!(iris_channels.skin[3], 0.0);
    assert_eq!(iris_channels.option[3], 0.0);

    // 5. 材质覆写 0x58DE06E2：高地男暗边（emissive=0.0），仅混 albedo 不发光。
    material.iris_ring_color = [0.12, 0.10, 0.08, 0.0];
    material.iris_ring_emissive_intensity = 0.0;
    let (_, ring_color, ring_a, ring_b) = material_iris_params(&material, prepared);
    assert!((ring_color[0] - 0.12 * 0.12).abs() < 1e-6);
    assert!((ring_color[1] - 0.10 * 0.10).abs() < 1e-6);
    assert!((ring_color[2] - 0.08 * 0.08).abs() < 1e-6);
    assert_eq!(ring_color[3], 1.0);
    assert_eq!(ring_a[0], 0.0);
    assert_eq!(ring_b[3], 1.0);
}

#[test]
fn flatten_model_applies_only_explicitly_enabled_shape_targets() {
    let mut mesh = test_mesh("normal", 0.0);
    let shape = crate::render::ModelShapeInfo {
        index: 0,
        name: Some("shape_a".to_string()),
        shape_index_mask: 1,
        shape_index_mask_hex: "0x00000001".to_string(),
        shape_mesh_index: 0,
        shape_value_count: 1,
    };
    mesh.shape_influences.push(shape.clone());
    mesh.shape_targets.push(crate::render::ModelShapeTarget {
        shape,
        vertex_deltas: vec![crate::render::ModelShapeVertexDelta {
            vertex_index: 0,
            position: [5.0, 0.0, 0.0],
            normal: [0.0, 0.0, 0.0],
        }],
    });
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![fallback_material()],
        textures: Vec::new(),
        meshes: vec![mesh],
    };

    let (base_vertices, _, _) = flatten_model(&model);
    let (shaped_vertices, _, batches) = flatten_model_with_options(
        &model,
        PreparedModelOptions::default().with_enabled_shape_mask(1),
    );

    assert_eq!(base_vertices[0].position, [0.0, 0.0, 0.0]);
    assert_eq!(shaped_vertices[0].position, [5.0, 0.0, 0.0]);
    assert_eq!(batches.len(), 1);
}

fn test_prepared_render_pass(
    alpha_mode: MaterialAlphaMode,
    render_mode: MaterialRenderMode,
    draw_role: ModelMeshDrawRole,
) -> PreparedRenderPass {
    let mut material = fallback_material();
    material.alpha_mode = alpha_mode;
    material.render_mode = render_mode;
    let model = crate::render::ModelData {
        bounds: crate::render::ModelBounds::default(),
        materials: vec![material],
        textures: Vec::new(),
        meshes: Vec::new(),
    };
    prepare_material_for_draw_role(model.materials().first(), draw_role).render_pass
}

fn test_batch(material_slot: usize, pass: PreparedRenderPass, center: [f32; 3]) -> DrawBatch {
    let transparent_triangles = pass.sorts_back_to_front().then(|| TransparentTriangle {
        indices: [
            material_slot as u32 * 3,
            material_slot as u32 * 3 + 1,
            material_slot as u32 * 3 + 2,
        ],
        center,
    });
    DrawBatch {
        scattering: Default::default(),
        lod: 0,
        lod_group: 0,
        model_path: "test.mdl".to_string(),
        visor_part: false,
        material_slot,
        layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
        material_bind_group_index: material_slot,
        character_alpha_split: false,
        aura_surface_compatible: false,
        dissolve_surface_compatible: false,
        aura_parts: 0,
        draw_role: ModelMeshDrawRole::Normal,
        index_start: 0,
        index_count: 3,
        prepared_material: PreparedMaterial {
            render_pass: pass,
            shader_family: MaterialShaderFamily::Unknown,
            flow_mode: MaterialFlowMode::Standard,
            value_mode: crate::render::MaterialValueMode::Single,
            value_mode_raw: None,
            sub_color_mode: crate::render::MaterialSubColorMode::None,
            decal_color_mode: crate::render::MaterialDecalColorMode::Off,
            decal_color_mode_raw: None,
            skin_value_mode: crate::render::MaterialSkinValueMode::None,
            lightshaft_type: crate::render::MaterialLightShaftType::None,
            lightshaft_type_raw: None,
            alpha_policy: crate::render::PreparedMaterialAlphaPolicy::default(),
            texture_bindings: PreparedTextureBindings::default(),
            texture_sampling: PreparedTextureSamplingSet::default(),
            uv_sources: PreparedMaterialUvSources::default(),
            feature_flags: PreparedMaterialFeatureFlags::default(),
            unsupported_inputs: PreparedMaterialUnsupportedInputs::default(),
            resource_availability: PreparedMaterialResourceAvailability::default(),
            runtime_fallbacks: PreparedMaterialRuntimeFallbacks::default(),
            runtime_input_requirements: PreparedMaterialRuntimeInputRequirements::default(),
            render_backfaces: true,
        },
        water_plane: None,
        skin_centers: None,
        transparent_triangles: transparent_triangles.into_iter().collect(),
    }
}

fn test_sampling(
    color_space: PreparedTextureColorSpace,
    filter: PreparedTextureFilter,
    address_mode: PreparedTextureAddressMode,
) -> PreparedTextureSampling {
    PreparedTextureSampling {
        color_space,
        filter,
        address_mode,
    }
}

pub(super) fn test_mesh(category: &str, x: f32) -> crate::render::ModelMesh {
    crate::render::ModelMesh {
        lod: Default::default(),
        path: format!("test/{category}.mdl"),
        part_index: 0,
        mesh_category: Some(category.to_string()),
        submesh: None,
        shape_influences: Vec::new(),
        shape_targets: Vec::new(),
        material_index: 0,
        material_slot: 0,
        material_name: "test".to_string(),
        color: [1.0, 1.0, 1.0],
        bone_table: None,
        vertices: vec![
            test_vertex([x, 0.0, 0.0]),
            test_vertex([x + 1.0, 0.0, 0.0]),
            test_vertex([x, 1.0, 0.0]),
        ],
        indices: vec![0, 1, 2],
    }
}

fn test_vertex(position: [f32; 3]) -> crate::render::ModelVertex {
    crate::render::ModelVertex {
        position,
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

pub(super) fn test_texture(kind: crate::render::ModelTextureKind) -> crate::render::ModelTexture {
    crate::render::ModelTexture {
        path: "test.tex".to_string(),
        kind,
        cube_mips: Vec::new(),
        texel_layout: crate::render::ModelTextureTexelLayout::Standard,
        width: 1,
        height: 1,
        array_size: 1,
        array_layer_height: 1,
        rgba: vec![0, 0, 0, 255],
        rgba_f32: None,
        bc: None,
    }
}

#[test]
fn skin_face_material_forces_opaque_pass_and_alpha_policy() {
    let mut material = fallback_material();
    material.shader_package_name = Some("skin.shpk".to_string());
    material.skin_value_mode = crate::render::MaterialSkinValueMode::Face;
    material.render_mode = MaterialRenderMode::Transparent;
    material.alpha_mode = MaterialAlphaMode::Blend;

    let model = crate::render::ModelData {
        meshes: vec![test_mesh("normal", 0.0)],
        materials: vec![material.clone()],
        textures: Vec::new(),
        bounds: crate::render::ModelBounds::default(),
    };

    let (_, _, batches) = flatten_model(&model);
    assert_eq!(batches.len(), 1);
    let batch = &batches[0];
    assert_eq!(batch.pass(), PreparedRenderPass::Opaque);
    assert_eq!(
        batch.prepared_material.alpha_policy.source,
        PreparedAlphaSource::Opaque
    );
    assert!(batch.transparent_triangles.is_empty());
    assert_eq!(
        render_mode_value_for_pass(&material, batch.prepared_material),
        0.0
    );
    assert_eq!(
        alpha_mode_value_for_pass(&material, batch.prepared_material),
        0.0
    );
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn mounted_scene_effect_changes_hdr_pixels_only_during_its_owner_lifetime() {
    use crate::assets::*;
    use crate::render::test_support::{ModelSnapshotOptions, render_model_snapshot_with_options};

    let mut mesh = test_mesh("normal", 0.0);
    mesh.path = "effector.mdl#mesh0".into();
    for (vertex, position) in
        mesh.vertices
            .iter_mut()
            .zip([[-0.5, -0.5, 0.], [0.5, -0.5, 0.], [0., 0.5, 0.]])
    {
        vertex.position = position;
        vertex.normal = [0., 0., 1.];
    }
    let model = crate::render::ModelData {
        bounds: Default::default(),
        materials: vec![fallback_material()],
        textures: vec![],
        meshes: vec![mesh],
    };
    let curve = |z| {
        Some(AvfxCurve {
            keys: vec![AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: 0.,
                y: 0.,
                z,
            }],
            ..Default::default()
        })
    };
    let blur = AvfxEffectorBlurData {
        length: curve(0.5),
        outer_radius: curve(2.),
        angle: curve(28.),
        angle_strength: curve(0.7),
        one_side: true,
        strength: curve(1.),
        gradation: curve(1.),
        ..Default::default()
    };
    let filters = [
        (
            0,
            AvfxEffectorData::PointLight {
                color: AvfxColorCurve::default(),
                distance_scale: curve(10.),
                position: Some(AvfxCurve3Axis {
                    z: curve(1.),
                    ..Default::default()
                }),
                rotation: None,
                attenuation: Some(2),
                enable_shadow: false,
                enable_character_shadow: false,
                enable_map_shadow: false,
                enable_move_shadow: false,
                shadow_create_distance_near: None,
                shadow_create_distance_far: None,
            },
        ),
        (
            1,
            AvfxEffectorData::DirectionalLight {
                ambient: Default::default(),
                color: Default::default(),
                power: curve(1.),
                power_random: None,
                rotation: None,
            },
        ),
        (4, AvfxEffectorData::GaussianBlur(blur.clone())),
        (7, AvfxEffectorData::RadialBlur(blur.clone())),
        (5, AvfxEffectorData::DirectionalBlur(blur)),
        (
            3,
            AvfxEffectorData::ChromaticAberration {
                refraction_strength: curve(0.4),
                separation_strength: curve(0.2),
                effect_strength: curve(0.4),
                strength: curve(1.),
                gradation: curve(1.),
                inner_radius: None,
                outer_radius: curve(2.),
                fade_start_distance: None,
                fade_end_distance: None,
                fade_base_point: None,
            },
        ),
        (
            6,
            AvfxEffectorData::CameraQuake {
                attenuation: curve(1.),
                position: Some(AvfxCurve3Axis {
                    x: curve(0.2),
                    ..Default::default()
                }),
                radius_in: None,
                radius_out: None,
                radius_in_random: None,
                radius_out_random: None,
                attenuation_random: None,
                rotation: None,
            },
        ),
    ];
    let folder = tempfile::tempdir().unwrap();
    let options = ModelSnapshotOptions::new("effector")
        .with_camera(0., 0., 3., [0.; 2])
        .with_viewport(64, 64)
        .with_output_dir(folder.path())
        .with_hdr_scene_capture();
    let render = |options| {
        render_model_snapshot_with_options(options, &model)
            .unwrap()
            .hdr_scene_rgba
            .unwrap()
    };
    let baseline = render(options.clone());
    for (ty, data) in filters {
        let mut mounts = ModelVfxAttachments {
            attachments: vec![ModelVfxAttachment {
                model_path: "effector.mdl".into(),
                data: ModelVfxData {
                    file: AvfxFile {
                        timelines: vec![AvfxTimeline {
                            binder_index: -1,
                            items: vec![AvfxTimelineItem {
                                enabled: true,
                                start_time: 2,
                                end_time: 12,
                                effector_index: -1,
                                emitter_index: 0,
                                binder_index: -1,
                                clip_index: -1,
                                platform: 0,
                            }],
                            ..Default::default()
                        }],
                        emitters: vec![AvfxEmitter {
                            emitter_type: Some(EmitterType::Point),
                            effector_index: 0,
                            ..Default::default()
                        }],
                        effectors: vec![AvfxEffector {
                            raw_effector_type: ty,
                            affect_game: true,
                            data: Some(data),
                            ..Default::default()
                        }],
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        let before = render(options.clone().with_model_vfx(mounts.clone(), 0.));
        assert!(before == baseline);
        let during = render(options.clone().with_model_vfx(mounts.clone(), 0.2));
        let mut after_options = options.clone().with_model_vfx(mounts.clone(), 1.);
        after_options.model_vfx_camera_inputs = (0..=30)
            .map(|frame| crate::render::test_support::ModelVfxCameraInput {
                time: frame as f32 / 30.,
                yaw: 0.,
                pitch: 0.,
                zoom: 3.,
                pan: [0.; 2],
                roll: 0.,
            })
            .collect();
        let after = render(after_options);
        if ty == 3 {
            check_chromatic_hdr_against_client_constants(&baseline, &during);
        } else if ty == 4 {
            check_gaussian_hdr_against_client_kernel(&baseline, &during);
        }
        if ty == 5 || ty == 7 {
            check_parallel_or_radial_hdr(&baseline, &during, ty == 5);
        }
        if ty == 5 {
            let mut pair = mounts.clone();
            let mut suppressed = pair.attachments[0].clone();
            let effector = &mut suppressed.data.file.effectors[0];
            let Some(AvfxEffectorData::DirectionalBlur(blur)) = &mut effector.data else { unreachable!() };
            // An unmasked parallel effect without AStr has zero merge coverage.
            blur.angle_strength = None;
            pair.attachments.push(suppressed);
            assert!(render(options.clone().with_model_vfx(pair.clone(), 0.2)) == baseline);
            pair.attachments.reverse();
            assert!(render(options.clone().with_model_vfx(pair, 0.2)) == during);
        }
        assert!(after == baseline, "EfVT {ty} outlived its emitter");
        if ty < 2 {
            mounts.attachments[0].data.file.effectors[0].affect_game = false;
            assert!(
                render(options.clone().with_model_vfx(mounts.clone(), 0.2)) == baseline,
                "private light reached model"
            );
            if ty == 1 {
                let mut receiver = mounts.attachments[0].clone();
                let file = &mut receiver.data.file;
                file.effectors.clear();
                let emitter = &mut file.emitters[0];
                emitter.effector_index = -1;
                emitter.create_count = curve(1.).unwrap();
                emitter.create_interval = curve(100.).unwrap();
                emitter.particle_items.push(AvfxEmitterItem {
                    enabled: true,
                    parameter_link: -1,
                    create_count: 1,
                    create_probability: 100,
                    ..Default::default()
                });
                file.particles.push(AvfxParticle {
                    particle_type: Some(ParticleType::Quad),
                    collision_type: -1,
                    ..Default::default()
                });
                let mut receiver_only = mounts.clone();
                receiver_only.attachments = vec![receiver.clone()];
                let unlit = render(options.clone().with_model_vfx(receiver_only, 0.2));
                assert!(unlit != baseline, "receiver quad missing");
                mounts.attachments.push(receiver);
                assert!(
                    render(options.clone().with_model_vfx(mounts.clone(), 0.2)) == unlit,
                    "private light reached another Document"
                );
                mounts.attachments[0].data.file.effectors[0].affect_other_vfx = true;
                let shared = render(options.clone().with_model_vfx(mounts.clone(), 0.2));
                assert!(shared != unlit, "shared light missed another Document");
                let mut own = mounts.attachments.remove(0).data.file.effectors.remove(0);
                own.affect_other_vfx = false;
                let file = &mut mounts.attachments[0].data.file;
                file.effectors.push(own);
                file.emitters[0].effector_index = 0;
                assert!(
                    render(options.clone().with_model_vfx(mounts, 0.2)) == shared,
                    "owner missed its private light"
                );
            }
        }
        assert!(
            baseline
                .iter()
                .zip(during)
                .filter(|(a, b)| (0..3).any(|i| (a[i] - b[i]).abs() > 0.005))
                .count()
                > 8,
            "EfVT {ty} did not affect the visible triangle"
        );
    }
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
fn check_chromatic_hdr_against_client_constants(base: &[[f32; 4]], actual: &[[f32; 4]]) {
    // g_ChromaticAberrationColors captured at the client's second constant
    // upload (0x14036ef98) for CSR=.4, CSS=.2, CGE=.4, Str=Gra=1, radii 0..2.
    // Each pair of rows has one scale and two translations.
    let matrices = [
        [1., 0., 0.040000003],
        [1.1, -0.03810512, -0.022000004],
        [1.2, 0.041569225, -0.024],
    ];
    let mut worst = 0.0_f32;
    for (i, pixel) in actual.iter().enumerate() {
        let uv = (glam::Vec2::new((i % 64) as f32, (i / 64) as f32) + 0.5) / 64.;
        let offset = uv - 0.5;
        let d2 = offset.length_squared();
        let bend = 0.4 + d2 * 0.6;
        let opacity = 1. - 0.5 * d2;
        for (c, [scale, shift_x, shift_y]) in matrices.into_iter().enumerate() {
            let delta = offset * (scale - 1.) + glam::Vec2::new(shift_x, shift_y);
            let sample = sample_hdr64(base, (uv + delta * bend) * 64. - 0.5)[c];
            let expected = base[i][c] + (sample - base[i][c]) * opacity;
            worst = worst.max((pixel[c] - expected).abs());
        }
        worst = worst.max((pixel[3] - base[i][3] * (1. - opacity)).abs());
    }
    assert!(worst < 0.004, "client chromatic HDR mismatch {worst}");
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
fn sample_hdr64(src: &[[f32; 4]], at: glam::Vec2) -> glam::Vec4 {
    let texel =
        |x: i32, y: i32| glam::Vec4::from(src[(y.clamp(0, 63) * 64 + x.clamp(0, 63)) as usize]);
    let [x, y] = at.floor().as_ivec2().to_array();
    let t = at - at.floor();
    texel(x, y)
        .lerp(texel(x + 1, y), t.x)
        .lerp(texel(x, y + 1).lerp(texel(x + 1, y + 1), t.x), t.y)
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
fn check_gaussian_hdr_against_client_kernel(base: &[[f32; 4]], actual: &[[f32; 4]]) {
    // Pairs copied by the native VSSampling16 constant uploader and the original
    // pixel program's index-dependent weights, including its final center tap.
    let offsets = [
        [-1.5, -1.5],
        [1.5, -1.5],
        [-1.5, 1.5],
        [1.5, 1.5],
        [-1., -2.],
        [0., -2.],
        [1., -2.],
        [-2., -1.],
        [-2., 0.],
        [-2., 1.],
        [2., -1.],
        [2., 0.],
        [2., 1.],
        [-1., 2.],
        [0., 2.],
        [1., 2.],
    ];
    let mut src = base.to_vec();
    // For Len=0.5 the client supplies 1/8, 1/4 and 1/2 to the three passes.
    for length in [0.125, 0.25, 0.5] {
        let mut dst = Vec::with_capacity(src.len());
        for (i, center) in src.iter().enumerate() {
            let pos = glam::Vec2::new((i % 64) as f32, (i / 64) as f32);
            let mut sum = glam::Vec4::from(*center) * 0.100127;
            for (tap, offset) in offsets.into_iter().enumerate() {
                let weight = match tap {
                    0..=3 => 0.0570505,
                    5 | 8 | 11 | 14 => 0.0607299,
                    _ => 0.053594,
                };
                sum += sample_hdr64(&src, pos + glam::Vec2::from(offset) * (16. * length)) * weight;
            }
            dst.push(sum.to_array().map(|v| half::f16::from_f32(v).to_f32()));
        }
        src = dst;
    }
    let mut worst = 0.0_f32;
    for (i, pixel) in actual.iter().enumerate() {
        let uv = (glam::Vec2::new((i % 64) as f32, (i / 64) as f32) + 0.5) / 64.;
        let gain = 1. - 0.5 * (uv - 0.5).length_squared();
        let expected = glam::Vec4::from(base[i]).lerp(src[i].into(), gain);
        worst = worst.max((expected - glam::Vec4::from(*pixel)).abs().max_element());
    }
    assert!(
        worst < 0.004,
        "client GaussianBlur/DonutMerge mismatch {worst}"
    );
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
fn check_parallel_or_radial_hdr(base: &[[f32; 4]], actual: &[[f32; 4]], parallel: bool) {
    use glam::{Vec2, Vec4};
    let mut src = base.to_vec();
    let (sin, cos) = 28f32.to_radians().sin_cos();
    for length in [0.125, 0.25, 0.5] {
        src = (0..src.len()).map(|i| {
            let pos = Vec2::new((i % 64) as f32, (i / 64) as f32);
            let mut sum = Vec4::from(src[i]);
            if parallel {
                let offset = Vec2::new(cos, -sin) * (8. * length);
                sum += sample_hdr64(&src, pos + offset) * (2. / 3.);
                sum += sample_hdr64(&src, pos + offset * 2.) / 3.;
                sum *= 0.5;
            } else {
                let offset = (Vec2::splat(31.5) - pos) * (length / 3.);
                for tap in 1..4 {
                    sum += sample_hdr64(&src, pos + offset * tap as f32) * (1. - 0.25 * tap as f32);
                }
                sum /= 2.5;
            }
            sum.to_array().map(|x| half::f16::from_f32(x).to_f32())
        }).collect();
    }
    let mut worst = 0.0_f32;
    for (i, pixel) in actual.iter().enumerate() {
        let uv = (Vec2::new((i % 64) as f32, (i / 64) as f32) + 0.5) / 64.;
        let weight = if parallel { 0.7 } else { 1. - 0.5 * (uv - 0.5).length_squared() };
        let mut expected = Vec4::from(base[i]).lerp(src[i].into(), weight);
        if parallel {
            expected.w = base[i][3];
            assert_eq!(pixel[3], expected.w);
        }
        worst = worst.max((expected - Vec4::from(*pixel)).abs().max_element());
    }
    assert!(worst < 0.004, "parallel={parallel}, client blur HDR mismatch {worst}");
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
fn retail_point_light_character_shadow_changes_receiver_hdr() -> anyhow::Result<()> {
    use crate::assets::{
        resource::{Resource, SqPackResource},
        *,
    };
    use crate::render::test_support;
    use crate::scene::timeline::{ActionPlayer, Event, Preview};
    use serde_json::json;

    let path = "vfx/ws/wax_ws_s15/eff/wax_ws_s15c3x.avfx";
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let file = AvfxFile::parse(&game.read(path)?).map_err(anyhow::Error::msg)?;
    let mut playback = VfxPlayback::new(VfxRuntime::new(&file));
    for _ in 0..30 {
        playback.advance(1. / 30.).map_err(anyhow::Error::msg)?;
    }
    let mut lights = Vec::new();
    playback.visit_scene_effects(|e| lights.push(e));
    assert!(lights.iter().any(
        |e| matches!(e.kind, VfxSceneEffectKind::PointLight { shadow: Some(s), intensity, .. }
        if s.character && !s.map && s.near == 0.5 && s.far == 15. && intensity[0] > 1.)
    ));
    test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    for samples in [1, 4] {
        let target = test_support::create_target_texture(&device, 384, 384, format);
        let depth = test_support::create_depth_texture(&device, 384, 384, samples)
            .create_view(&Default::default());
        let binding = |origin| json!({"origin":origin,"kind":0,"id":-1});
        let event: Event = serde_json::from_value(json!({
            "chain":[{"tmb":"point-shadow.tmb","actor":0,"track":0,"command":1,"actor_start":0,"track_start":0,
                "start":0,"duration":120,"ability_delay":0,"conditions":null}],
            "avfx":path,"targets":[binding(1),binding(2)],"scale":[1,1,1],"rotation_radians":[0,0,0],
            "position":[0,0,0],"color":[1,1,1,1],"visibility":0
        }))?;
        let config: Preview = serde_json::from_value(json!({"units_per_second":30,
        "bindings":[{"target":binding(1),"position":[0,0,0]},{"target":binding(2),"position":[0,0,0]}]}))?;
        let (mut action, _) = ActionPlayer::load(vec![event], config, |name| Ok(game.read(name)?))?;
        for f in 0..=30 {
            action.advance_to(f as f64 / 30.)?;
        }
        let plane = |path: &str, center: [f32; 3], extent: f32| {
            let mut mesh = test_mesh("normal", 0.);
            mesh.path = format!("{path}#mesh0");
            mesh.vertices = [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]]
                .map(|[x, y]| {
                    let mut vertex =
                        test_vertex([center[0] + extent * x, center[1] + extent * y, center[2]]);
                    vertex.normal = [0., 0., 1.];
                    vertex
                })
                .to_vec();
            mesh.indices = vec![0, 1, 2, 0, 2, 3];
            mesh
        };
        let receiver = "bgcommon/test/shadow_receiver.mdl";
        let render = |caster: &str, shadow_enabled: bool| -> anyhow::Result<Vec<[f32; 4]>> {
            let model = crate::render::ModelData {
                bounds: Default::default(),
                materials: vec![fallback_material()],
                textures: vec![],
                meshes: vec![
                    plane(receiver, [0., 0., 0.], 1.8),
                    plane(caster, [0., 0.7, 0.6], 0.22),
                ],
            };
            let mut renderer = ModelRenderer::new_with_skeleton_and_prepared_options_and_msaa(
                device.clone(),
                queue.clone(),
                format,
                &model,
                Default::default(),
                None,
                samples,
            );
            let mut batch = renderer.context().create_vfx_particles(&[], &[]);
            action.sample_scene_effects(&mut batch, 0);
            assert!(batch.scene_effects.iter().any(|(_, _, e)| matches!(
                e.kind,
                VfxSceneEffectKind::PointLight {
                    shadow: Some(_),
                    ..
                }
            )));
            if !shadow_enabled {
                for (_, _, effect) in &mut batch.scene_effects {
                    if let VfxSceneEffectKind::PointLight { shadow, .. } = &mut effect.kind {
                        *shadow = None;
                    }
                }
            }
            renderer.render_to(
                &target.create_view(&Default::default()),
                &depth,
                [384, 384],
                0.,
                0.,
                2.8,
                [0.; 2],
                Default::default(),
                Some(&batch),
            );
            if caster.starts_with("chara/")
                && let Some(dir) = std::env::var_os("XIV_FRAME_IMAGES")
            {
                let name = if shadow_enabled {
                    "point-shadow"
                } else {
                    "point-lit"
                };
                let rgba = test_support::read_texture_rgba(renderer.context(), &target, 384, 384)?;
                std::fs::write(
                    std::path::Path::new(&dir).join(format!("{name}-{samples}.rgba")),
                    rgba,
                )?;
            }
            if let Some(dir) = std::env::var_os("XIV_PIPELINE_IMAGES") {
                if caster.starts_with("chara/") {
                    let name = if shadow_enabled {
                        "shadow-on.png"
                    } else {
                        "shadow-off.png"
                    };
                    let rgba =
                        test_support::read_texture_rgba(renderer.context(), &target, 384, 384)?;
                    image::save_buffer(
                        std::path::Path::new(&dir).join(name),
                        &rgba,
                        384,
                        384,
                        image::ColorType::Rgba8,
                    )?;
                }
            }
            Ok(test_support::read_texture_rgba16f(
                renderer.context(),
                renderer.hdr_scene_texture().unwrap(),
                384,
                384,
            )?)
        };
        let character = "chara/test/shadow_caster.mdl";
        let map = "bgcommon/test/shadow_caster.mdl";
        let lit = render(character, false)?;
        let shaded = render(character, true)?;
        let map_only = render(map, true)?;
        let map_control = render(map, false)?;
        assert_eq!(
            map_only, map_control,
            "character-only light selected a map caster"
        );
        assert_eq!(map_control, lit);
        let darkened = shaded
            .iter()
            .zip(&lit)
            .filter(|(a, b)| b[0] - a[0] > 0.008)
            .count();
        let brightened = shaded
            .iter()
            .zip(&lit)
            .filter(|(a, b)| a[0] - b[0] > 0.008)
            .count();
        eprintln!("retail frame 30: {darkened} darker HDR pixels, {brightened} brighter");
        assert!(darkened > 40 && brightened == 0);
        // Compare neighboring receiver pixels in the difference image so the
        // caster outline and shading shared by the control cancel out.
        let delta: Vec<_> = lit.iter().zip(&shaded).map(|(a, b)| a[0] - b[0]).collect();
        // Interior of the foreground caster. It is directly illuminated and must
        // retain the unshadowed reference even where it slopes in atlas space.
        for y in 134..154 {
            for x in 182..202 {
                assert!(delta[y * 384 + x].abs() < 0.001, "self-shadow at ({x},{y})");
            }
        }
        let sharp_edges = delta
            .chunks_exact(384)
            .flat_map(|row| row.windows(2))
            .filter(|pair| (pair[0] - pair[1]).abs() > 0.02)
            .count();
        eprintln!("shadow horizontal neighbor contrast >0.02 HDR: {sharp_edges}");
        assert!(sharp_edges > 10);
    }
    Ok(())
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires XIV_ALLOW_GPU_TESTS=1 and native wgpu"]
fn crystal_cube_tex_faces_mips_and_reflected_views() -> anyhow::Result<()> {
    // Each 2x2 face encodes its own face number and both image coordinates.
    // Mip 1 has a different face-dependent value. Build a real BGRA TEX.
    use crate::render::ModelTextureKind;
    use wgpu::util::DeviceExt;
    crate::render::test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let mut bytes = vec![0u8; 80];
    bytes[..4].copy_from_slice(&0x0200_0000u32.to_le_bytes());
    bytes[4..8].copy_from_slice(&0x1450u32.to_le_bytes());
    bytes[8..10].copy_from_slice(&2u16.to_le_bytes());
    bytes[10..12].copy_from_slice(&2u16.to_le_bytes());
    bytes[12..14].copy_from_slice(&1u16.to_le_bytes());
    bytes[14] = 2;
    bytes[28..32].copy_from_slice(&80u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&176u32.to_le_bytes());

    let mut expected = Vec::new();
    let mut views = Vec::new();
    for face in 0..6u8 {
        for y in 0..2 {
            for x in 0..2 {
                let [r, g, b] = [32 * face + 20, x * 120 + 10, y * 150 + 55];
                bytes.extend([b, g, r, 255]);
                expected.push([r, g, b, 200 + face]);
                let s = f32::from(x) - 0.5;
                let t = f32::from(y) - 0.5;
                let [dx, dy, dz] = match face {
                    0 => [1., -t, -s],
                    1 => [-1., -t, s],
                    2 => [s, 1., t],
                    3 => [s, -1., -t],
                    4 => [s, -t, 1.],
                    _ => [-s, -t, -1.],
                };
                // Move the camera around the same Y-up surface.
                views.push([-dx, dy, -dz, 0.]);
            }
        }
    }
    for face in 0..6 {
        bytes.extend([0, 0, 200 + face, 255]);
    }
    let decode =
        |data: &[u8], kind| crate::assets::texture_decode::decode_tex_bytes_for_model(data, kind);
    assert!(decode(&bytes, ModelTextureKind::BaseColor).is_none());
    assert!(decode(&bytes[..bytes.len() - 1], ModelTextureKind::Environment).is_none());
    let decoded = decode(&bytes, ModelTextureKind::Environment).unwrap();
    let mut model = test_texture(ModelTextureKind::Environment);
    model.width = decoded.width;
    model.height = decoded.height;
    model.cube_mips = decoded.cube_mips;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let cube = create_environment_cube(&device, &queue, "orientation fixture", Some(&model));
    let view = cube.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::Cube),
        ..Default::default()
    });
    let sampler = device.create_sampler(&Default::default());
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("production crystal sample with fixed surface normal"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!(concat!(env!("OUT_DIR"), "/model_crystal.wgsl")),
                r#"
@group(0) @binding(3) var<storage, read> views: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> observed: array<u32>;
@compute @workgroup_size(1)
fn probe(@builtin(global_invocation_id) id: vec3<u32>) {
    let v = normalize(views[id.x].xyz);
    let n = vec3<f32>(0, 1, 0);
    let rgb = crystal_base_color(vec3<f32>(0), v, n, 1.0, vec4<f32>(0., 0., 0., 1.));
    let mip = textureSampleLevel(environment_cube, linear_repeat, reflect(-v,n), 1.0);
    observed[id.x] = pack4x8unorm(vec4<f32>(sqrt(rgb), mip.r));
}"#
            )
            .into(),
        ),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let inputs = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&views),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let outputs = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 96,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let group = |slot, entries: &[wgpu::BindGroupEntry]| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(slot),
            entries,
        })
    };
    let data = group(
        0,
        &[
            wgpu::BindGroupEntry {
                binding: 3,
                resource: inputs.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: outputs.as_entire_binding(),
            },
        ],
    );
    let texture = group(
        1,
        &[
            wgpu::BindGroupEntry {
                binding: 18,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
            wgpu::BindGroupEntry {
                binding: 14,
                resource: wgpu::BindingResource::TextureView(&view),
            },
        ],
    );
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &data, &[]);
        pass.set_bind_group(1, &texture, &[]);
        pass.dispatch_workgroups(24, 1, 1);
    }
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &outputs.slice(..), move |r| {
        tx.send(r.map(|buf| buf.to_vec())).unwrap();
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    assert_eq!(rx.recv()??, bytemuck::cast_slice::<[u8; 4], u8>(&expected));
    Ok(())
}

#[test]
fn model_render_options_default_normal_y_sign_is_positive() {
    let default = ModelRenderOptions::default();
    assert_eq!(
        default.normal_y_sign, 1.0,
        "all 20 normal-mapping retail SHPK families compose tangent-space normals along +B"
    );
    assert_eq!(
        ModelRenderOptions {
            normal_y_sign: -1.0,
            ..default
        }
        .normalized()
        .normal_y_sign,
        -1.0
    );
    assert_eq!(
        ModelRenderOptions {
            normal_y_sign: 0.0,
            ..default
        }
        .normalized()
        .normal_y_sign,
        1.0
    );
}

#[test]
fn model_pipeline_blend_multiply_preserves_dst_alpha_and_disables_depth_write() {
    let multiply = ModelPipelineBlend::Multiply
        .blend_state()
        .expect("multiply pipeline must configure a blend state");
    assert_eq!(multiply.color.src_factor, wgpu::BlendFactor::Zero);
    assert_eq!(multiply.color.dst_factor, wgpu::BlendFactor::Src);
    assert_eq!(multiply.color.operation, wgpu::BlendOperation::Add);
    assert_eq!(multiply.alpha.src_factor, wgpu::BlendFactor::Zero);
    assert_eq!(multiply.alpha.dst_factor, wgpu::BlendFactor::One);
    assert_eq!(multiply.alpha.operation, wgpu::BlendOperation::Add);
    assert!(!ModelPipelineBlend::Multiply.writes_depth());
    assert_eq!(
        ModelPipelineBlend::Multiply.depth_compare(),
        wgpu::CompareFunction::LessEqual
    );
}

#[test]
fn model_shader_skins_bitangent_and_uses_retail_tile_and_multi_formulas() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_bg.wgsl"));
    for required in [
        "skinned_bitangent += w * (linear * bitangent);",
        "out.bitangent = skinned_bitangent;",
        "if joint_data.count > 0u",
        "bitangent = skinned.bitangent;",
        "out.bitangent = vec4<f32>(safe_world_bitangent, input.bitangent.w);",
        "fn blend_rnm_normal",
        "fn blend_legacy_tile_normal",
        "fn soft_light_roughness",
        "surface.tile_specular_scale",
        "if material.bg_alpha_multi.z > 2.5",
        "else if material.bg_alpha_multi.z > 1.5",
        "sampled.y * scale * camera.options.y",
        "tangent_normal.y * camera.options.y",
    ] {
        assert!(
            shader.contains(required)
                || MaterialLayoutKind::CharacterPbr(PbrMap::Multi)
                    .source(false)
                    .contains(required),
            "compiled model.wgsl must include retail DXBC-verified fragment: {required}"
        );
    }
}

#[test]
fn character_subshader_params_and_channels_match_dxbc_contracts() {
    use crate::assets::model::{
        MaterialCharacterScrollVariant, MaterialDecalColorMode, ModelMaterialCharacterColors,
        ModelMeshDrawRole, PreparedAlphaSource, PreparedRenderPass,
        prepare_material_for_draw_role,
    };

    // 1. Vertex alpha remap scope matches DXBC packages with g_VertexAlphaToOne.
    let mut material = fallback_material();
    material.vertex_alpha_to_one = 0.25;
    for pkg in [
        "charactertransparency.shpk",
        "characterstockings.shpk",
        "characterscroll.shpk",
    ] {
        material.shader_package_name = Some(pkg.to_string());
        assert_eq!(
            material_alpha_composition_params(&material),
            [0.25, 1.0, 0.0, 0.0],
            "{pkg} must enable vertex alpha remap"
        );
    }

    // 2. CharacterStockings provides standalone fallback skin and wearer skin override.
    let mut stockings = fallback_material();
    stockings.shader_package_name = Some("characterstockings.shpk".to_string());
    assert_eq!(
        material_character_color_channels(&stockings).skin,
        DEFAULT_STOCKINGS_SKIN_COLOR
    );
    stockings.character_colors = Some(ModelMaterialCharacterColors {
        colors: crate::render::CharacterAppearanceColors {
            skin: [0.3, 0.2, 0.15, 1.0],
            ..Default::default()
        },
        decal_texture: None,
    });
    assert_eq!(
        material_character_color_channels(&stockings).skin,
        [0.3, 0.2, 0.15, 1.0]
    );

    // 3. CharacterTattoo encodes OptionColor, DecalColorMode, and reversed face paint UV.
    let mut tattoo = fallback_material();
    tattoo.shader_package_name = Some("charactertattoo.shpk".to_string());
    tattoo.decal_color_mode = MaterialDecalColorMode::Alpha;
    tattoo.character_colors = Some(ModelMaterialCharacterColors {
        colors: crate::render::CharacterAppearanceColors {
            option: [0.1, 0.6, 0.8, 1.0],
            decal: [0.9, 0.2, 0.3, 0.75],
            face_paint_reversed: true,
            ..Default::default()
        },
        decal_texture: Some(0),
    });
    let tattoo_channels = material_character_color_channels(&tattoo);
    assert_eq!(tattoo_channels.option, [0.1, 0.6, 0.8, 1.0]);
    assert_eq!(tattoo_channels.decal, [0.9, 0.2, 0.3, 0.75]);
    assert_eq!(tattoo_channels.decal_uv, [-1.0, 1.0, 1.0, 1.0]);
    let tattoo_prep = prepare_material_for_draw_role(Some(&tattoo), ModelMeshDrawRole::Normal);
    assert_eq!(tattoo_prep.render_pass, PreparedRenderPass::Transparent);
    assert_eq!(tattoo_prep.alpha_policy.source, PreparedAlphaSource::NormalAlpha);
    assert_eq!(
        material_character_subshader_params(&tattoo, tattoo_prep, false, false),
        [5.0, 1.0, 0.0, 0.0]
    );

    // 4. CharacterOcclusion uses NormalAlpha + Transparent (dispatched to Multiply pipeline).
    let mut occlusion = fallback_material();
    occlusion.shader_package_name = Some("characterocclusion.shpk".to_string());
    let occ_prep = prepare_material_for_draw_role(Some(&occlusion), ModelMeshDrawRole::Normal);
    assert_eq!(occ_prep.render_pass, PreparedRenderPass::Transparent);
    assert_eq!(occ_prep.alpha_policy.source, PreparedAlphaSource::NormalAlpha);
    assert_eq!(
        material_character_subshader_params(&occlusion, occ_prep, false, false),
        [6.0, 0.0, 0.0, 0.0]
    );

    // 5. CharacterReflection stays Opaque even when alpha_threshold > 0.
    let mut refl = fallback_material();
    refl.shader_package_name = Some("characterreflection.shpk".to_string());
    refl.alpha_threshold = 0.5;
    let refl_prep = prepare_material_for_draw_role(Some(&refl), ModelMeshDrawRole::Normal);
    assert_eq!(refl_prep.render_pass, PreparedRenderPass::Opaque);
    assert_eq!(refl_prep.alpha_policy.source, PreparedAlphaSource::Opaque);
    assert_eq!(
        material_character_subshader_params(&refl, refl_prep, false, true),
        [4.0, 1.0, 0.0, 0.0]
    );

    // 6. CharacterScroll encodes all 3 ScrollVariant values and catchlight presence.
    let mut scroll = fallback_material();
    scroll.shader_package_name = Some("characterscroll.shpk".to_string());
    let scroll_prep = prepare_material_for_draw_role(Some(&scroll), ModelMeshDrawRole::Normal);
    for (variant, expected_code) in [
        (MaterialCharacterScrollVariant::Value69eb4ae0, 0.0),
        (MaterialCharacterScrollVariant::ValueD21b9bed, 1.0),
        (MaterialCharacterScrollVariant::Value9a8a46f5, 2.0),
    ] {
        scroll.character_scroll_variant = variant;
        assert_eq!(
            material_character_subshader_params(&scroll, scroll_prep, true, false),
            [3.0, expected_code, 1.0, 0.0]
        );
    }
}

#[test]
fn material_detail_color_strength_and_bguvscroll_uv_scales_preserve_values() {
    let mut material = fallback_material();
    assert_eq!(material_detail_color_strength(&material), [0.3; 4]);

    material.detail_color_strength = [0.6, f32::NAN, 0.25, f32::INFINITY];
    assert_eq!(
        material_detail_color_strength(&material),
        [0.6, 0.3, 0.25, 0.3]
    );

    material.shader_package_name = Some("bguvscroll.shpk".to_string());
    material.color_uv_scale = [2.0, 3.0, 4.0, 5.0];
    material.normal_uv_scale = [1.5, 2.5, 3.5, 4.5];
    material.specular_uv_scale = [0.5, 1.0, 1.5, 2.0];
    material.value_mode = MaterialValueMode::AlphaMulti3;
    let prepared = prepare_material_for_draw_role(Some(&material), ModelMeshDrawRole::Normal);
    assert_eq!(
        material_uv_scales(&material, prepared),
        (
            [2.0, 3.0, 4.0, 5.0],
            [1.5, 2.5, 3.5, 4.5],
            [0.5, 1.0, 1.5, 2.0]
        )
    );
    assert_eq!(material_detail_params(&material, prepared)[2], 1.0);
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn gpu_bitangent_skinning_rotates_tangent_normal_under_large_bone_rotation() -> anyhow::Result<()> {
    use crate::render::{ModelBounds, test_support};
    test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let side = 64u32;
    let target = test_support::create_target_texture(&device, side, side, format)
        .create_view(&Default::default());
    let depth = test_support::create_depth_texture(&device, side, side, 1)
        .create_view(&Default::default());

    // Normal map encodes pure +Y slope: rg = (128, 224) -> xy ~= (0.0039, +0.7569), z ~= +0.6535.
    let mut normal_tex = test_texture(ModelTextureKind::Normal);
    normal_tex.width = 1;
    normal_tex.height = 1;
    normal_tex.rgba = vec![128, 224, 255, 255];

    let mut material = fallback_material();
    material.shader_package_name = Some("characterlegacy.shpk".to_string());
    material.normal_texture = Some(0);

    let mut mesh = test_mesh("skinned_quad", 0.0);
    mesh.bone_table = Some(crate::assets::ModelBoneTable {
        index: 0,
        bone_count: 1,
        bone_indices: vec![0],
        bone_names: vec![Some("n_root".to_string())],
    });
    mesh.vertices = [[-0.8, -0.8], [0.8, -0.8], [0.8, 0.8], [-0.8, 0.8]]
        .map(|[x, y]| {
            let mut v = test_vertex([x, y, 0.0]);
            v.normal = [0.0, 0.0, 1.0];
            v.bitangent = [0.0, 1.0, 0.0, 1.0];
            v.blend_indices = Some(crate::assets::ModelBlendIndices {
                count: 1,
                values: [0; 8],
            });
            v.blend_weights = Some(crate::assets::ModelBlendWeights {
                count: 1,
                values: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            });
            v
        })
        .to_vec();
    mesh.indices = vec![0, 1, 2, 0, 2, 3];

    let model = crate::render::ModelData {
        bounds: ModelBounds {
            min: [-1.0, -1.0, -0.1],
            max: [1.0, 1.0, 0.1],
            center: [0.0; 3],
            radius: 1.5,
        },
        materials: vec![material],
        textures: vec![normal_tex],
        meshes: vec![mesh],
    };
    let skeleton = skinned_test_skeleton();
    let mut renderer = ModelRenderer::new_with_skeleton_and_prepared_options(
        device.clone(),
        queue.clone(),
        format,
        &model,
        PreparedModelOptions::default(),
        Some(&skeleton),
    );
    let options = ModelRenderOptions {
        debug_mode: ModelDebugMode::Normal,
        bloom: false,
        ..Default::default()
    };

    let sample_center_normal = |renderer: &mut ModelRenderer, mat: glam::Mat4| -> anyhow::Result<glam::Vec3> {
        renderer.update_joint_matrices(&[mat.to_cols_array()]);
        renderer.render_to(&target, &depth, [side, side], 0.0, 0.0, 2.2, [0.0; 2], options, None);
        let hdr = test_support::read_texture_rgba16f(
            renderer.context(),
            renderer.hdr_scene_texture().unwrap(),
            side,
            side,
        )?;
        let px = hdr[(side as usize / 2) * side as usize + (side as usize / 2)];
        Ok(glam::Vec3::new(px[0] * 2.0 - 1.0, px[1] * 2.0 - 1.0, px[2] * 2.0 - 1.0).normalize())
    };

    let n_rest = sample_center_normal(&mut renderer, glam::Mat4::IDENTITY)?;
    assert!(
        n_rest.y > 0.65 && n_rest.x.abs() < 0.05 && n_rest.z > 0.55,
        "rest tangent normal must tilt along +B (+Y), got {n_rest:?}"
    );

    // 90° Z rotation keeps geometric N=[0,0,1] unchanged while rotating B=[0,1,0] -> [-1,0,0].
    let rot90 = glam::Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let n_rot90 = sample_center_normal(&mut renderer, rot90)?;
    let expected90 = (rot90.transform_vector3(n_rest)).normalize();
    assert!(
        (n_rot90 - expected90).length() < 0.03,
        "90° Z bone rotation must rotate skinned bitangent TBN: got {n_rot90:?}, expected {expected90:?}"
    );

    // 120° Z rotation (large angle) must match exact analytical rotation too.
    let rot120 = glam::Mat4::from_rotation_z(120.0_f32.to_radians());
    let n_rot120 = sample_center_normal(&mut renderer, rot120)?;
    let expected120 = (rot120.transform_vector3(n_rest)).normalize();
    assert!(
        (n_rot120 - expected120).length() < 0.03,
        "120° Z bone rotation must rotate skinned bitangent TBN: got {n_rot120:?}, expected {expected120:?}"
    );
    Ok(())
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn gpu_mirrored_uv_handedness_preserves_symmetric_normals_static_and_skinned() -> anyhow::Result<()> {
    use crate::render::{ModelBounds, test_support};
    test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let side = 64u32;
    let target = test_support::create_target_texture(&device, side, side, format)
        .create_view(&Default::default());
    let depth = test_support::create_depth_texture(&device, side, side, 1)
        .create_view(&Default::default());

    // Normal map tilts toward both +T (+X) and +B (+Y).
    let mut normal_tex = test_texture(ModelTextureKind::Normal);
    normal_tex.width = 1;
    normal_tex.height = 1;
    normal_tex.rgba = vec![216, 200, 255, 255];

    let mut material = fallback_material();
    material.shader_package_name = Some("character.shpk".to_string());
    material.normal_texture = Some(0);

    let quad = |x0: f32, x1: f32, handedness: f32, skinned: bool| {
        let mut mesh = test_mesh("half", 0.0);
        if skinned {
            mesh.bone_table = Some(crate::assets::ModelBoneTable {
                index: 0,
                bone_count: 1,
                bone_indices: vec![0],
                bone_names: vec![Some("n_root".to_string())],
            });
        }
        mesh.vertices = [[x0, -0.8], [x1, -0.8], [x1, 0.8], [x0, 0.8]]
            .map(|[x, y]| {
                let mut v = test_vertex([x, y, 0.0]);
                v.normal = [0.0, 0.0, 1.0];
                v.bitangent = [0.0, 1.0, 0.0, handedness];
                if skinned {
                    v.blend_indices = Some(crate::assets::ModelBlendIndices {
                        count: 1,
                        values: [0; 8],
                    });
                    v.blend_weights = Some(crate::assets::ModelBlendWeights {
                        count: 1,
                        values: [1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    });
                }
                v
            })
            .to_vec();
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        mesh
    };

    let options = ModelRenderOptions {
        debug_mode: ModelDebugMode::Normal,
        bloom: false,
        ..Default::default()
    };

    // Static mirrored halves: left (+1 handedness) and right (-1 handedness).
    let static_model = crate::render::ModelData {
        bounds: ModelBounds {
            min: [-1.0, -1.0, -0.1],
            max: [1.0, 1.0, 0.1],
            center: [0.0; 3],
            radius: 1.5,
        },
        materials: vec![material.clone()],
        textures: vec![normal_tex.clone()],
        meshes: vec![quad(-0.9, -0.05, 1.0, false), quad(0.05, 0.9, -1.0, false)],
    };
    let mut static_renderer =
        ModelRenderer::new(device.clone(), queue.clone(), format, &static_model);
    static_renderer.render_to(&target, &depth, [side, side], 0.0, 0.0, 2.4, [0.0; 2], options, None);
    let hdr = test_support::read_texture_rgba16f(
        static_renderer.context(),
        static_renderer.hdr_scene_texture().unwrap(),
        side,
        side,
    )?;
    let read_n = |hdr: &[[f32; 4]], x: usize, y: usize| {
        let px = hdr[y * side as usize + x];
        glam::Vec3::new(px[0] * 2.0 - 1.0, px[1] * 2.0 - 1.0, px[2] * 2.0 - 1.0).normalize()
    };
    let left_static = read_n(&hdr, 20, 32);
    let right_static = read_n(&hdr, 44, 32);
    assert!(
        left_static.x > 0.5 && right_static.x < -0.5 && (left_static.x + right_static.x).abs() < 0.03,
        "mirrored handedness must flip tangent X symmetrically: left={left_static:?} right={right_static:?}"
    );
    assert!(
        left_static.y > 0.45 && (left_static.y - right_static.y).abs() < 0.03,
        "mirrored handedness must keep +B (+Y) identical on both halves: left={left_static:?} right={right_static:?}"
    );

    // Skinned mirrored halves under 90° Z bone rotation: left sits at bottom (x=32,y=44), right at top (x=32,y=20).
    let skinned_model = crate::render::ModelData {
        bounds: static_model.bounds,
        materials: vec![material],
        textures: vec![normal_tex],
        meshes: vec![quad(-0.9, -0.05, 1.0, true), quad(0.05, 0.9, -1.0, true)],
    };
    let skeleton = skinned_test_skeleton();
    let mut skinned_renderer = ModelRenderer::new_with_skeleton_and_prepared_options(
        device.clone(),
        queue.clone(),
        format,
        &skinned_model,
        PreparedModelOptions::default(),
        Some(&skeleton),
    );
    let rot90 = glam::Mat4::from_rotation_z(std::f32::consts::FRAC_PI_2);
    skinned_renderer.update_joint_matrices(&[rot90.to_cols_array()]);
    skinned_renderer.render_to(&target, &depth, [side, side], 0.0, 0.0, 2.4, [0.0; 2], options, None);
    let hdr_rot = test_support::read_texture_rgba16f(
        skinned_renderer.context(),
        skinned_renderer.hdr_scene_texture().unwrap(),
        side,
        side,
    )?;
    // Under +90° Z rotation: (-x, y) maps to (0, -x) so left quad (x<0) moves to y<0 (screen bottom),
    // right quad (x>0) moves to y>0 (screen top).
    let left_rot = read_n(&hdr_rot, 32, 44);
    let right_rot = read_n(&hdr_rot, 32, 20);
    let expected_left_rot = rot90.transform_vector3(left_static).normalize();
    let expected_right_rot = rot90.transform_vector3(right_static).normalize();
    assert!(
        (left_rot - expected_left_rot).length() < 0.03
            && (right_rot - expected_right_rot).length() < 0.03,
        "90° Z skinned mirrored halves must preserve exact rotated normals: left={left_rot:?} (exp {expected_left_rot:?}), right={right_rot:?} (exp {expected_right_rot:?})"
    );
    Ok(())
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn gpu_tile_rnm_orb_and_bg_detail_composition_affect_final_render() -> anyhow::Result<()> {
    use crate::render::{ModelBounds, test_support};
    test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let side = 64u32;
    let target = test_support::create_target_texture(&device, side, side, format)
        .create_view(&Default::default());
    let depth = test_support::create_depth_texture(&device, side, side, 1)
        .create_view(&Default::default());

    let make_quad = || {
        let mut mesh = test_mesh("detail_quad", 0.0);
        mesh.vertices = [[-0.8, -0.8], [0.8, -0.8], [0.8, 0.8], [-0.8, 0.8]]
            .map(|[x, y]| {
                let mut v = test_vertex([x, y, 0.0]);
                v.normal = [0.0, 0.0, 1.0];
                v.bitangent = [0.0, 1.0, 0.0, 1.0];
                v.uv0 = [(x + 0.8) / 1.6, (y + 0.8) / 1.6];
                v.uv1 = v.uv0;
                v
            })
            .to_vec();
        mesh.indices = vec![0, 1, 2, 0, 2, 3];
        mesh
    };
    let bounds = ModelBounds {
        min: [-1.0, -1.0, -0.1],
        max: [1.0, 1.0, 0.1],
        center: [0.0; 3],
        radius: 1.5,
    };
    let render_center = |model: &crate::render::ModelData, mode: ModelDebugMode| -> anyhow::Result<[f32; 4]> {
        let mut renderer = ModelRenderer::new(device.clone(), queue.clone(), format, model);
        let options = ModelRenderOptions {
            debug_mode: mode,
            bloom: false,
            ..Default::default()
        };
        renderer.render_to(&target, &depth, [side, side], 0.0, 0.0, 2.2, [0.0; 2], options, None);
        let hdr = test_support::read_texture_rgba16f(
            renderer.context(),
            renderer.hdr_scene_texture().unwrap(),
            side,
            side,
        )?;
        Ok(hdr[(side as usize / 2) * side as usize + (side as usize / 2)])
    };

    // 1. BG Detail Normal (RNM) + Detail Color tint (blue channel mask * detail_color_strength * detail_color).
    let mut base_tex = test_texture(ModelTextureKind::BaseColor);
    base_tex.width = 4;
    base_tex.height = 4;
    base_tex.rgba = vec![220u8; 4 * 4 * 4];
    let mut flat_normal = test_texture(ModelTextureKind::Normal);
    flat_normal.width = 4;
    flat_normal.height = 4;
    flat_normal.rgba = [128u8, 128, 255, 255].repeat(16);

    // 2-layer detail array (layer 0 neutral, layer 1 strong +X/+Y detail normal + blue=1.0 mask).
    let mut detail_diff = test_texture(ModelTextureKind::DetailDiffuseArray);
    detail_diff.width = 2;
    detail_diff.height = 4;
    detail_diff.array_size = 2;
    detail_diff.array_layer_height = 2;
    detail_diff.rgba = [0u8, 0, 0, 255]
        .repeat(4)
        .into_iter()
        .chain([0u8, 0, 255, 255].repeat(4))
        .collect();
    let mut detail_norm = test_texture(ModelTextureKind::DetailNormalArray);
    detail_norm.width = 2;
    detail_norm.height = 4;
    detail_norm.array_size = 2;
    detail_norm.array_layer_height = 2;
    detail_norm.rgba = [128u8, 128, 255, 255]
        .repeat(4)
        .into_iter()
        .chain([230u8, 220, 255, 255].repeat(4))
        .collect();

    let mut bg_mat = fallback_material();
    bg_mat.shader_package_name = Some("bg.shpk".to_string());
    bg_mat.base_color_texture = Some(0);
    bg_mat.normal_texture = Some(1);
    bg_mat.texture_arrays.detail_diffuse = Some(2);
    bg_mat.texture_arrays.detail_normal = Some(3);
    bg_mat.detail_id = 0.0;
    bg_mat.detail_color = [0.2, 0.2, 0.2, 1.0];
    bg_mat.detail_color_strength = [1.0; 4];
    bg_mat.detail_normal_scale = 1.0;

    let bg_off = crate::render::ModelData {
        bounds,
        materials: vec![bg_mat.clone()],
        textures: vec![base_tex.clone(), flat_normal.clone(), detail_diff.clone(), detail_norm.clone()],
        meshes: vec![make_quad()],
    };
    let n_off = render_center(&bg_off, ModelDebugMode::Normal)?;
    let c_off = render_center(&bg_off, ModelDebugMode::BaseColor)?;

    bg_mat.detail_id = 1.0;
    let bg_on = crate::render::ModelData {
        bounds,
        materials: vec![bg_mat],
        textures: vec![base_tex, flat_normal, detail_diff, detail_norm],
        meshes: vec![make_quad()],
    };
    let n_on = render_center(&bg_on, ModelDebugMode::Normal)?;
    let c_on = render_center(&bg_on, ModelDebugMode::BaseColor)?;
    assert!(
        (n_on[0] - n_off[0]).abs() > 0.25 && (n_on[1] - n_off[1]).abs() > 0.20,
        "BG detail normal RNM must perturb normal when detail_id != 0: off={n_off:?} on={n_on:?}"
    );
    assert!(
        c_on[0] < c_off[0] * 0.4,
        "BG detail color blue-channel tint must darken base color when detail_id != 0: off={c_off:?} on={c_on:?}"
    );

    // 2. bguvscroll AlphaMulti2 blends Map0 and Map1 by secondary normal alpha.
    let mut map0 = test_texture(ModelTextureKind::BaseColor);
    map0.width = 1;
    map0.height = 1;
    map0.rgba = vec![255, 0, 0, 255];
    let mut map1 = test_texture(ModelTextureKind::SecondaryBaseColor);
    map1.width = 1;
    map1.height = 1;
    map1.rgba = vec![0, 0, 255, 255];
    let mut sec_norm = test_texture(ModelTextureKind::SecondaryNormal);
    sec_norm.width = 1;
    sec_norm.height = 1;
    sec_norm.rgba = vec![128, 128, 255, 255]; // alpha = 1.0 -> full Map1 (blue)

    let mut scroll_mat = fallback_material();
    scroll_mat.shader_package_name = Some("bguvscroll.shpk".to_string());
    scroll_mat.value_mode = MaterialValueMode::AlphaMulti2;
    scroll_mat.base_color_texture = Some(0);
    scroll_mat.secondary_base_color_texture = Some(1);
    scroll_mat.secondary_normal_texture = Some(2);

    let scroll_model = crate::render::ModelData {
        bounds,
        materials: vec![scroll_mat],
        textures: vec![map0, map1, sec_norm],
        meshes: vec![make_quad()],
    };
    let scroll_base = render_center(&scroll_model, ModelDebugMode::BaseColor)?;
    assert!(
        scroll_base[2] > 0.8 && scroll_base[0] < 0.1,
        "bguvscroll AlphaMulti2 with secondary_normal.a = 1 must select Map1 (blue), got {scroll_base:?}"
    );

    // 3. Modern character.shpk Tile Normal (RNM) + Tile ORB (diffuse .b + roughness Soft Light .g).
    let mut tile_norm = test_texture(ModelTextureKind::TileNormalArray);
    tile_norm.width = 2;
    tile_norm.height = 4;
    tile_norm.array_size = 2;
    tile_norm.array_layer_height = 2;
    tile_norm.rgba = [128u8, 128, 255, 255]
        .repeat(4)
        .into_iter()
        .chain([230u8, 210, 255, 255].repeat(4))
        .collect();
    let mut tile_orb = test_texture(ModelTextureKind::TileOrbArray);
    tile_orb.width = 2;
    tile_orb.height = 4;
    tile_orb.array_size = 2;
    tile_orb.array_layer_height = 2;
    tile_orb.rgba = [255u8, 128, 255, 255]
        .repeat(4)
        .into_iter()
        .chain([255u8, 220, 128, 128].repeat(4)) // g=0.86 (increases roughness via Soft Light), b=0.5 (darkens diffuse), a=0.5
        .collect();

    let mut char_mat = fallback_material();
    char_mat.shader_package_name = Some("character.shpk".to_string());
    char_mat.roughness = 0.5;
    char_mat.texture_arrays.tile_normal = Some(0);
    char_mat.texture_arrays.tile_orb = Some(1);
    char_mat.tile_index = 1.0;
    char_mat.tile_alpha = 0.0;

    let tile_off = crate::render::ModelData {
        bounds,
        materials: vec![char_mat.clone()],
        textures: vec![tile_norm.clone(), tile_orb.clone()],
        meshes: vec![make_quad()],
    };
    let tn_off = render_center(&tile_off, ModelDebugMode::Normal)?;
    let tp_off = render_center(&tile_off, ModelDebugMode::MaterialProperties)?;
    let tc_off = render_center(&tile_off, ModelDebugMode::BaseColor)?;

    char_mat.tile_alpha = 1.0;
    let tile_on = crate::render::ModelData {
        bounds,
        materials: vec![char_mat],
        textures: vec![tile_norm, tile_orb],
        meshes: vec![make_quad()],
    };
    let tn_on = render_center(&tile_on, ModelDebugMode::Normal)?;
    let tp_on = render_center(&tile_on, ModelDebugMode::MaterialProperties)?;
    let tc_on = render_center(&tile_on, ModelDebugMode::BaseColor)?;
    assert!(
        (tn_on[0] - tn_off[0]).abs() > 0.25 && (tn_on[1] - tn_off[1]).abs() > 0.20,
        "Tile normal RNM must perturb character normal: off={tn_off:?} on={tn_on:?}"
    );
    assert!(
        tp_on[1] > tp_off[1] + 0.12,
        "Tile ORB.g Soft Light must increase roughness when orb.g > 0.5: off={tp_off:?} on={tp_on:?}"
    );
    assert!(
        tc_on[0] < tc_off[0] * 0.65,
        "Tile ORB.b must modulate diffuse base color: off={tc_off:?} on={tc_on:?}"
    );
    Ok(())
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "terrain_river_tests.rs"]
mod terrain_river_tests;

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "chara_subshader_tests.rs"]
mod chara_subshader_tests;

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "bg_environment_tests.rs"]
mod bg_environment_tests;

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "material_optics_tests.rs"]
pub(crate) mod material_optics_tests;

#[test]
fn hair_highlight_uses_normal_blue_independently_of_roughness() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_organic.wgsl"));
    let base = shader_fn_body(shader, "resolve_character_family_base");
    assert!(base.contains("saturate((samples.normal.b - 0.015) / 0.985)"));
    assert!(!base.contains("samples.mask.g"));
    assert!(base.contains("samples.mask_alpha * material.shader_diffuse_color.rgb"));
    assert!(shader.contains("surface.mask.r * surface.mask.r"));
}

#[test]
fn point_specular_uses_shadowed_attenuation_and_material_lobes() {
    let shader = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    let body = shader_fn_body(shader, "resolve_surface_output");
    let points = body
        .split_once("var point_specular")
        .unwrap()
        .1
        .split_once("let reflection =")
        .unwrap()
        .0;
    for term in [
        "marschner(",
        "legacy_reflection_lobe(",
        "ggx_dg(normal, half_vector, normal_view, nl, direct_roughness, dual",
        "attenuation * visibility",
        "local_visibility(i, input.world_position, input.normal, l,",
    ] {
        assert!(points.contains(term), "{term}");
    }
}

#[test]
fn v060_static_p1_p2_shader_invariants() {
    // P1-5: SSS bilinear textureSampleLevel + X/Y blend-back.
    let sss = include_str!(concat!(env!("OUT_DIR"), "/sss_1x.wgsl"));
    assert!(sss.contains("textureSampleLevel(source, linear_clamp, uv, 0.0)"));
    assert!(sss.contains("textureSampleLevel(light_depth, linear_clamp, uv, 0.0)"));
    assert!(sss.contains("mix(center, blurred, weight)"));
    assert!(sss.contains("mix(center_x, blurred, weight)"));

    // P1-6: retail -attenuation.tex LUT + 1/d^p + linear spotlight cone + receiver normal shadow bias.
    let pbr = include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl"));
    assert!(pbr.contains("ATTEN_LUT_TAIL"));
    assert!(pbr.contains("attenuation_lut(u)"));
    assert!(pbr.contains("saturate((cos_theta - light.cone.w) / max(light.inner_cos - light.cone.w, 1e-5))"));
    assert!(pbr.contains("let biased_world = world + n_unit * (base_bias * slope);"));

    // P1-7: characterlegacy 4th-power env specular (0.679061115) & HALF 0.04 shadow floor.
    assert!(pbr.contains("0.679061115"));
    assert!(pbr.contains("pow(1.0 - saturate(abs(dot(normal, view))), 4.0)"));
    assert!(pbr.contains("select(key_visibility, max(key_visibility, 0.04), half_type)"));

    // P1-8: GTAO Hilbert/R2 temporal rotation + 5-level depth pyramid + thickness heuristic + High 6x3.
    let ssao = include_str!(concat!(env!("OUT_DIR"), "/ssao.wgsl"));
    assert!(ssao.contains("fn fs_prefilter_depth0"));
    assert!(ssao.contains("fn fs_prefilter_depth_mip"));
    assert!(ssao.contains("fn hilbert64"));
    assert!(ssao.contains("0.754877687"));
    assert!(ssao.contains("0.618034005"));
    assert!(ssao.contains("select(2, 6, high_tier)"));
    assert!(ssao.contains("select(2, 3, high_tier)"));

    // P2-9: g_MaterialParameterDynamic covers source_emissive, unscaled_emissive, and ring_emission.
    assert!(pbr.contains("unscaled_emissive *= joint_data.dynamic_emissive.rgb;"));
    assert!(pbr.contains("ring_emission *= joint_data.dynamic_emissive.rgb;"));
}
