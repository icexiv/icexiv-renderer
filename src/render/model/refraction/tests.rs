use super::*;
use crate::render::{
    PreparedMaterialFeatureFlags, PreparedMaterialResourceAvailability,
    PreparedMaterialRuntimeFallbacks, PreparedMaterialRuntimeInputRequirements,
    PreparedMaterialUvSources, PreparedTextureBindings, PreparedTextureSamplingSet,
};

fn test_draw_batch(
    family: MaterialShaderFamily,
    pass: PreparedRenderPass,
    draw_role: ModelMeshDrawRole,
) -> DrawBatch {
    DrawBatch {
        scattering: Default::default(),
        lod: 0,
        lod_group: 0,
        model_path: "test.mdl".to_string(),
        visor_part: false,
        material_slot: 0,
        layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
        material_bind_group_index: 0,
        character_alpha_split: false,
        aura_surface_compatible: false,
        dissolve_surface_compatible: false,
        aura_parts: 0,
        draw_role,
        index_start: 0,
        index_count: 6,
        prepared_material: PreparedMaterial {
            render_pass: pass,
            shader_family: family,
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
        transparent_triangles: Vec::new(),
    }
}

#[test]
fn refraction_gate_matches_only_glass_and_water_in_final_pass() {
    let final_opts = ModelRenderOptions::default();
    let glass = test_draw_batch(
        MaterialShaderFamily::CharacterGlass,
        PreparedRenderPass::Glass,
        ModelMeshDrawRole::Glass,
    );
    let water = test_draw_batch(
        MaterialShaderFamily::Water,
        PreparedRenderPass::Transparent,
        ModelMeshDrawRole::Normal,
    );
    assert!(uses_screen_refraction(&glass, final_opts));
    assert!(uses_screen_refraction(&water, final_opts));

    // Additive glass blend mode must not write opaque-composited background.
    let additive_opts = ModelRenderOptions {
        glass_blend_mode: ModelGlassBlendMode::Additive,
        ..final_opts
    };
    assert!(!uses_screen_refraction(&glass, additive_opts));

    // Non-Final debug modes bypass refraction.
    let debug_opts = ModelRenderOptions {
        debug_mode: ModelDebugMode::Normal,
        ..final_opts
    };
    assert!(!uses_screen_refraction(&glass, debug_opts));
    assert!(!uses_screen_refraction(&water, debug_opts));

    // Non-refracting families never trigger the snapshot pass.
    for (family, pass) in [
        (MaterialShaderFamily::Character, PreparedRenderPass::Opaque),
        (MaterialShaderFamily::Bg, PreparedRenderPass::Opaque),
        (
            MaterialShaderFamily::CharacterTransparency,
            PreparedRenderPass::Transparent,
        ),
        (
            MaterialShaderFamily::VerticalFog,
            PreparedRenderPass::VerticalFog,
        ),
        (
            MaterialShaderFamily::LightShaft,
            PreparedRenderPass::AdditiveLightShaft,
        ),
    ] {
        let batch = test_draw_batch(family, pass, ModelMeshDrawRole::Normal);
        assert!(
            !uses_screen_refraction(&batch, final_opts),
            "{family:?} ({pass:?}) must not trigger screen refraction"
        );
    }

    // Empty batches never trigger the snapshot pass.
    let mut empty_glass = glass;
    empty_glass.index_count = 0;
    assert!(!uses_screen_refraction(&empty_glass, final_opts));
}

#[test]
fn refraction_shaders_stay_within_webgpu_resource_and_interstage_limits() {
    for kind in [
        MaterialLayoutKind::OpticalWater,
        MaterialLayoutKind::OpticalGlass,
    ] {
        let model_wgsl = kind.source(false);
        let module = wgpu::naga::front::wgsl::parse_str(model_wgsl).expect("parse model.wgsl");

        let mut sampled_textures = 0u32;
        let mut samplers = 0u32;
        let mut storage_textures = 0u32;
        let mut max_group = 0u32;
        for (_, var) in module.global_variables.iter() {
            let Some(binding) = &var.binding else {
                continue;
            };
            max_group = max_group.max(binding.group);
            match module.types[var.ty].inner {
                wgpu::naga::TypeInner::Image {
                    class: wgpu::naga::ImageClass::Storage { .. },
                    ..
                } => storage_textures += 1,
                wgpu::naga::TypeInner::Image { .. } => sampled_textures += 1,
                wgpu::naga::TypeInner::Sampler { .. } => samplers += 1,
                _ => {}
            }
        }
        assert!(
            max_group < 4,
            "WebGPU maxBindGroups is 4; highest group index was {max_group}"
        );
        assert!(
            sampled_textures <= 16,
            "model.wgsl sampled texture count {sampled_textures} exceeds WebGPU limit 16"
        );
        assert!(
            samplers <= 16,
            "model.wgsl sampler count {samplers} exceeds WebGPU limit 16"
        );
        // Refract uses one packed storage texture and decal lighting uses a separate one.
        assert!(
            storage_textures <= 2,
            "model.wgsl storage texture count {storage_textures} exceeds requested limit 2"
        );

        let fs_refract = module
            .entry_points
            .iter()
            .find(|ep| ep.name == "fs_refract")
            .expect("fs_refract entry point must exist in model.wgsl");
        assert_eq!(fs_refract.stage, wgpu::naga::ShaderStage::Fragment);

        let vs_main = module
            .entry_points
            .iter()
            .find(|ep| ep.name == "vs_main")
            .expect("vs_main entry point must exist");
        if let Some(res) = &vs_main.function.result
            && let wgpu::naga::TypeInner::Struct { members, .. } = &module.types[res.ty].inner
        {
            let location_count = members
                .iter()
                .filter(|m| matches!(m.binding, Some(wgpu::naga::Binding::Location { .. })))
                .count();
            assert!(
                location_count <= 14,
                "inter-stage location count {location_count} exceeds renderer limit 14"
            );
        }
    }
    let depth_wgsl = include_str!(concat!(env!("OUT_DIR"), "/refraction_depth.wgsl"));
    let depth_module =
        wgpu::naga::front::wgsl::parse_str(depth_wgsl).expect("parse refraction_depth.wgsl");
    for expected in ["vs_main", "fs_depth_1x", "fs_depth_4x"] {
        assert!(
            depth_module.entry_points.iter().any(|ep| ep.name == expected),
            "refraction_depth.wgsl missing entry point {expected}"
        );
    }
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
mod gpu_tests {
    use super::*;
    use crate::assets::model::{WaterColorMode, WaterOptics};
    use crate::render::{
        MaterialAlphaMode, MaterialRenderMode, ModelBounds, ModelData, ModelMaterial, ModelMesh,
        ModelTexture, ModelTextureKind, ModelVertex,
        model::tests::test_texture,
        test_support,
    };

    fn strict_webgpu_context(msaa_samples: u32) -> anyhow::Result<ModelRenderContext> {
        test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let mut limits = ModelRenderContext::required_limits(adapter.limits());
        limits.max_sampled_textures_per_shader_stage = 16;
        limits.max_samplers_per_shader_stage = 16;
        assert!(limits.max_storage_textures_per_shader_stage <= 2);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        }))?;
        Ok(ModelRenderContext::new_with_msaa(
            device,
            queue,
            wgpu::TextureFormat::Rgba8UnormSrgb,
            msaa_samples,
        ))
    }

    fn quad_mesh(
        positions: [[f32; 3]; 4],
        normal: [f32; 3],
        uvs: [[f32; 2]; 4],
        material_slot: usize,
        category: &str,
    ) -> ModelMesh {
        let bitangent = if normal[1].abs() > 0.9 {
            [0.0, 0.0, 1.0, 1.0]
        } else {
            [0.0, 1.0, 0.0, 1.0]
        };
        let vertices = (0..4)
            .map(|i| ModelVertex {
                position: positions[i],
                blend_weights: None,
                blend_indices: None,
                normal,
                uv0: uvs[i],
                uv1: [0.0, 0.0],
                uv2: [0.0, 0.0],
                uv3: [0.0, 0.0],
                texcoord2: None,
                texcoord5: None,
                bitangent,
                normal1: None,
                bitangent1: None,
                color: [1.0, 1.0, 1.0, 1.0],
                color1: None,
                flow0: None,
                flow1: None,
            })
            .collect();
        ModelMesh {
            lod: Default::default(),
            path: format!("test/{category}.mdl"),
            part_index: 0,
            mesh_category: Some(category.to_owned()),
            submesh: None,
            shape_influences: Vec::new(),
            shape_targets: Vec::new(),
            material_index: material_slot as u16,
            material_slot,
            material_name: category.to_owned(),
            color: [1.0, 1.0, 1.0],
            bone_table: None,
            vertices,
            indices: vec![0, 1, 2, 0, 2, 3],
        }
    }

    fn flat_material(shpk: &str, color: [f32; 3]) -> ModelMaterial {
        let mut mat = fallback_material();
        mat.path = Some(format!("test/{shpk}.mtrl"));
        mat.shader_package_name = Some(shpk.to_owned());
        mat.diffuse_color = color;
        mat.opacity = 1.0;
        mat.alpha_mode = MaterialAlphaMode::Opaque;
        mat.render_mode = MaterialRenderMode::Opaque;
        mat
    }

    fn make_texture(width: u16, height: u16, rgba: Vec<u8>, kind: ModelTextureKind) -> ModelTexture {
        let mut tex = test_texture(kind);
        tex.width = width;
        tex.height = height;
        tex.array_layer_height = height;
        tex.rgba = rgba;
        tex
    }

    fn solid_texture(rgba: [u8; 4], kind: ModelTextureKind) -> ModelTexture {
        make_texture(4, 4, rgba.repeat(16), kind)
    }

    fn split_red_blue_texture() -> ModelTexture {
        let w = 64u16;
        let h = 64u16;
        let mut rgba = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        for _y in 0..h {
            for x in 0..w {
                if x < w / 2 {
                    rgba.extend_from_slice(&[240, 20, 20, 255]);
                } else {
                    rgba.extend_from_slice(&[20, 20, 240, 255]);
                }
            }
        }
        make_texture(w, h, rgba, ModelTextureKind::BaseColor)
    }

    fn checker_texture() -> ModelTexture {
        let w = 64u16;
        let h = 64u16;
        let mut rgba = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        for y in 0..h {
            for x in 0..w {
                let dark = ((x / 8) + (y / 8)) % 2 == 0;
                let c = if dark {
                    [230, 50, 30, 255]
                } else {
                    [30, 220, 230, 255]
                };
                rgba.extend_from_slice(&c);
            }
        }
        make_texture(w, h, rgba, ModelTextureKind::BaseColor)
    }

    fn wavy_normal_texture() -> ModelTexture {
        let w = 64u16;
        let h = 64u16;
        let mut rgba = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        for y in 0..h {
            for x in 0..w {
                let u = f32::from(x) / f32::from(w) * std::f32::consts::TAU;
                let v = f32::from(y) / f32::from(h) * std::f32::consts::TAU;
                let nx = (u * 2.0).sin() * 0.45 + 0.5;
                let ny = (v * 2.0).cos() * 0.45 + 0.5;
                rgba.extend_from_slice(&[
                    (nx.clamp(0.0, 1.0) * 255.0) as u8,
                    (ny.clamp(0.0, 1.0) * 255.0) as u8,
                    255,
                    255,
                ]);
            }
        }
        make_texture(w, h, rgba, ModelTextureKind::WaterWave)
    }

    fn render_rgba(
        ctx: &mut ModelRenderContext,
        instances: &[&ModelInstance],
        size: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        options: ModelRenderOptions,
    ) -> anyhow::Result<Vec<u8>> {
        let target = test_support::create_target_texture(
            ctx.device(),
            size[0],
            size[1],
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        let view = target.create_view(&Default::default());
        let depth = test_support::create_depth_texture(
            ctx.device(),
            size[0],
            size[1],
            ctx.msaa_samples(),
        )
        .create_view(&Default::default());
        ctx.render_scene(
            instances,
            &view,
            &depth,
            size,
            yaw,
            pitch,
            zoom,
            [0.0, 0.0],
            options,
            None,
            &[],
            &[],
        );
        test_support::read_texture_rgba(ctx, &target, size[0], size[1])
            .map_err(|e| anyhow::anyhow!(e))
    }

    fn build_glass_scene(ior: f32, thickness: f32) -> ModelData {
        let mut backdrop_mat = flat_material("bg.shpk", [1.0, 1.0, 1.0]);
        backdrop_mat.base_color_texture = Some(0);

        let mut glass_mat = fallback_material();
        glass_mat.path = Some("test/glass.mtrl".to_owned());
        glass_mat.shader_package_name = Some("characterglass.shpk".to_owned());
        glass_mat.diffuse_color = [0.95, 0.98, 1.0];
        glass_mat.opacity = 0.15;
        glass_mat.transparency = 0.15;
        glass_mat.alpha_mode = MaterialAlphaMode::Glass;
        glass_mat.render_mode = MaterialRenderMode::Glass;
        glass_mat.glass_ior = ior;
        glass_mat.glass_thickness_max = thickness;
        glass_mat.normal_texture = Some(1);
        glass_mat.apply_vertex_color = false;

        // Bright green foreground pillar standing in front of the glass on the right side.
        let fg_mat = flat_material("bg.shpk", [0.02, 1.0, 0.02]);

        let backdrop = quad_mesh(
            [
                [-1.0, -1.0, -0.4],
                [1.0, -1.0, -0.4],
                [1.0, 1.0, -0.4],
                [-1.0, 1.0, -0.4],
            ],
            [0.0, 0.0, 1.0],
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            0,
            "normal",
        );
        // Angled glass pane centered over the red/blue seam.
        let n = glam::Vec3::new(0.6, 0.0, 0.8).normalize().to_array();
        let glass = quad_mesh(
            [
                [-0.55, -0.55, 0.0],
                [0.55, -0.55, 0.0],
                [0.55, 0.55, 0.0],
                [-0.55, 0.55, 0.0],
            ],
            n,
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            1,
            "glass",
        );
        // Foreground green occluder at z = +0.25 just to the right of center.
        let fg_bar = quad_mesh(
            [
                [0.25, -0.6, 0.25],
                [0.55, -0.6, 0.25],
                [0.55, 0.6, 0.25],
                [0.25, 0.6, 0.25],
            ],
            [0.0, 0.0, 1.0],
            [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            2,
            "normal",
        );

        ModelData {
            meshes: vec![backdrop, glass, fg_bar],
            materials: vec![backdrop_mat, glass_mat, fg_mat],
            textures: vec![
                split_red_blue_texture(),
                solid_texture([128, 128, 255, 255], ModelTextureKind::Normal),
            ],
            bounds: ModelBounds::default(),
        }
    }

    fn build_water_scene(normal_scale: f32) -> ModelData {
        let mut bed_mat = flat_material("bg.shpk", [1.0, 1.0, 1.0]);
        bed_mat.base_color_texture = Some(0);

        let mut water_mat = fallback_material();
        water_mat.path = Some("test/water.mtrl".to_owned());
        water_mat.shader_package_name = Some("water.shpk".to_owned());
        water_mat.diffuse_color = [1.0, 1.0, 1.0];
        water_mat.opacity = 1.0;
        water_mat.transparency = 1.0;
        water_mat.normal_scale = normal_scale;
        water_mat.alpha_mode = MaterialAlphaMode::Blend;
        water_mat.render_mode = MaterialRenderMode::Transparent;
        water_mat.water_deep_color = [0.02, 0.08, 0.12, 1.0];
        water_mat.water_refraction_color = [0.65, 0.85, 0.95, 1.0];
        water_mat.water_wave_texture = Some(1);
        water_mat.water_optics = Some(WaterOptics {
            color_mode: WaterColorMode::Depth,
            depth_rate: 0.4,
            reflection_power: 0.15,
            shore_rate: 3.0,
            sea_wave_scale: 0.5,
            wave_time: [0.25, 0.15],
            ..WaterOptics::package_default(false)
        });

        // Bright magenta foreground pillar rising above the water.
        let pillar_mat = flat_material("bg.shpk", [1.0, 0.02, 1.0]);

        let bed = quad_mesh(
            [
                [-1.0, -0.35, -1.0],
                [1.0, -0.35, -1.0],
                [1.0, -0.35, 1.0],
                [-1.0, -0.35, 1.0],
            ],
            [0.0, 1.0, 0.0],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            0,
            "normal",
        );
        let water = quad_mesh(
            [
                [-0.95, 0.0, -0.95],
                [0.95, 0.0, -0.95],
                [0.95, 0.0, 0.95],
                [-0.95, 0.0, 0.95],
            ],
            [0.0, 1.0, 0.0],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            1,
            "normal",
        );
        let pillar = quad_mesh(
            [
                [0.35, -0.35, 0.15],
                [0.65, -0.35, 0.15],
                [0.65, 0.45, 0.15],
                [0.35, 0.45, 0.15],
            ],
            [0.0, 0.0, 1.0],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            2,
            "normal",
        );

        ModelData {
            meshes: vec![bed, water, pillar],
            materials: vec![bed_mat, water_mat, pillar_mat],
            textures: vec![checker_texture(), wavy_normal_texture()],
            bounds: ModelBounds::default(),
        }
    }

    #[test]
    fn retail_gauze_and_avfx_planar_clipping_1x_4x() -> anyhow::Result<()> {
        use crate::assets::{
            Resource, SqPackResource,
            avfx::{AvfxFile, ParticleType, decode_atex_rgba},
            avfx_sim::VfxRuntime,
        };
        use crate::render::model::tests::material_optics_tests::compare;
        use crate::scene::standalone::StandaloneSpec;
        use glam::{Mat4, Vec3};
        let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
        let mut gauze = StandaloneSpec::Equipment {
            model_main: (6242 | (1 << 16)).to_string(),
            model_sub: None,
            equip_slot_category: 4,
            race_id: 101,
            stain_ids: [0; 2],
            item_id: 0,
        }
        .load(&mut game, None)?;
        gauze.model.meshes.retain(|m| {
            gauze.model.materials[m.material_slot]
                .shader_package_name
                .as_deref()
                == Some("charactertransparency.shpk")
        });
        assert!(!gauze.model.meshes.is_empty());
        let file = AvfxFile::parse(&game.read("vfx/ws/wax_ws_s15/eff/wax_ws_s15c3x.avfx")?)?;
        let mut quads = Vec::new();
        VfxRuntime::new(&file).sample(1., &mut quads);
        let mut glow = quads
            .into_iter()
            .find(|q| q.particle_type == Some(ParticleType::Powder))
            .unwrap();
        let textures = file
            .texture_paths
            .iter()
            .map(|p| {
                game.read(p)
                    .ok()
                    .and_then(|b| decode_atex_rgba(&b))
                    .as_ref()
                    .map(VfxTextureInput::from)
            })
            .collect::<Vec<_>>();
        assert!(textures[glow.texture_indexes[0] as usize].is_some());
        glow.size = [0.15; 2];
        glow.parent_basis = crate::assets::VFX_IDENTITY_BASIS;
        for samples in [1, 4] {
            let mut ctx = strict_webgpu_context(samples)?;
            let mut scene = build_water_scene(0.12);
            scene.materials[0] = flat_material("bg.shpk", [0.015, 0.02, 0.03]);
            scene.meshes.pop();
            scene.materials[1]
                .water_optics
                .as_mut()
                .unwrap()
                .reflection_power = 1.;
            let mut pool = ctx.create_model(&scene, Default::default());
            pool.set_bounds_sphere([0.; 3], 1.);
            let mut veil = ctx.create_model(&gauze.model, gauze.options.clone());
            let (center, radius) = veil.bounds_sphere();
            veil.set_bounds_sphere([0.; 3], 1.);
            let mut particles = ctx.create_vfx_particles(&textures, &[]);
            let target = test_support::create_target_texture(
                ctx.device(),
                384,
                384,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            );
            let depth = test_support::create_depth_texture(ctx.device(), 384, 384, samples)
                .create_view(&Default::default());
            let draw = |ctx: &mut ModelRenderContext,
                        models: &[&ModelInstance],
                        vfx: Option<&VfxParticles>,
                        enabled| {
                ctx.render_scene(
                    models,
                    &target.create_view(&Default::default()),
                    &depth,
                    [384; 2],
                    0.,
                    0.47,
                    1.6,
                    [0.; 2],
                    ModelRenderOptions {
                        water_planar_reflections: enabled,
                        bloom: false,
                        ..Default::default()
                    },
                    vfx,
                    &[],
                    &[],
                );
                test_support::read_texture_rgba(ctx, &target, 384, 384).map_err(anyhow::Error::msg)
            };
            let empty = draw(&mut ctx, &[&pool], None, true)?;
            for y in [1.05, -0.65] {
                let world = Mat4::from_translation(Vec3::new(-0.15, y, -0.85))
                    * Mat4::from_scale(Vec3::splat(0.18 / radius))
                    * Mat4::from_translation(-Vec3::from(center));
                veil.set_world(&ctx, &world.to_cols_array());
                // Keep the particle's authored color, depth bias, blend mode and ATEX.
                let cluster: Vec<_> = (0..12)
                    .map(|i| {
                        let mut q = glow.clone();
                        let angle = i as f32 * std::f32::consts::TAU / 12.;
                        q.position = [0.15 + 0.055 * angle.cos(), y + 0.055 * angle.sin(), -0.85];
                        q
                    })
                    .collect();
                particles.update(&ctx, &cluster);
                let models = [&pool, &veil];
                let control = draw(&mut ctx, &[&pool], None, false)?;
                let hidden = draw(&mut ctx, &models, Some(&particles), false)?;
                assert!(control == hidden, "main camera sees source at {y}");
                let cloth = draw(&mut ctx, &models, None, true)?;
                let both = draw(&mut ctx, &models, Some(&particles), true)?;
                if y > 0. {
                    compare(&format!("gauze-{samples}x"), &empty, &cloth)?;
                    compare(&format!("avfx-{samples}x"), &cloth, &both)?;
                } else {
                    assert!(empty == cloth && cloth == both, "submerged mirror leak");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn mirror_never_advances_main_view_history() -> anyhow::Result<()> {
        let mut ctx = strict_webgpu_context(4)?;
        let model = ctx.create_model(&build_water_scene(1.), Default::default());
        let o = ModelRenderOptions {
            taa_enabled: true,
            ao_mode: AoMode::Gtao,
            ao_temporal: true,
            auto_exposure: true,
            ..Default::default()
        };
        for i in 1..=2 {
            render_rgba(&mut ctx, &[&model], [96, 96], 0., 0.65, 1.6, o)?;
            assert!(
                ctx.frame_ledger()
                    .passes
                    .iter()
                    .any(|p| p.phase == "Mirror")
            );
            assert_eq!(ctx.frame_ledger().effective_samples, 1);
            assert_eq!(ctx.targets.temporal.samples(), i);
        }
        Ok(())
    }

    #[test]
    fn planar_recovers_offscreen_and_occluded_objects_1x_4x() -> anyhow::Result<()> {
        use crate::render::model::tests::material_optics_tests::compare;
        let quad = |y: f32, top: f32, z: f32, half: f32, slot| {
            quad_mesh(
                [[-half, y, z], [half, y, z], [half, top, z], [-half, top, z]],
                [0., 0., 1.],
                [[0., 0.]; 4],
                slot,
                "normal",
            )
        };
        for msaa in [1, 4] {
            let mut ctx = strict_webgpu_context(msaa)?;
            for (name, lo, hi) in [("offscreen", 0.82, 1.14), ("occluded", 0.24, 0.4)] {
                let mut scene = build_water_scene(1.);
                scene.materials[1]
                    .water_optics
                    .as_mut()
                    .unwrap()
                    .reflection_power = 1.;
                scene.meshes.pop();
                if name == "occluded" {
                    scene.meshes.push(quad(0.34, 0.7, 0., 0.27, 0));
                }
                let make = |ctx: &ModelRenderContext, scene: &ModelData| {
                    let mut instance = ctx.create_model(scene, Default::default());
                    instance.set_bounds_sphere([0.; 3], 1.);
                    instance
                };
                let control = make(&ctx, &scene);
                scene.meshes.push(quad(lo, hi, -0.55, 0.2, 2));
                let object = make(&ctx, &scene);
                let mut previous = None;
                for (i, uv_scroll_time) in [0.35, 1.75].into_iter().enumerate() {
                    let mut draw = |instance: &ModelInstance, water_planar_reflections| {
                        render_rgba(
                            &mut ctx,
                            &[instance],
                            [384; 2],
                            0.,
                            0.65,
                            1.6,
                            ModelRenderOptions {
                                water_planar_reflections,
                                uv_scroll_time,
                                bloom: false,
                                ..Default::default()
                            },
                        )
                    };
                    let absent = draw(&control, false)?;
                    let hidden = draw(&object, false)?;
                    assert!(
                        absent == hidden,
                        "{name} source is visible in the main camera"
                    );
                    let before = draw(&control, true)?;
                    let after = draw(&object, true)?;
                    compare(&format!("{name}-{msaa}x-{i}"), &before, &after)?;
                    let delta = before
                        .iter()
                        .zip(after)
                        .map(|(a, b)| a.abs_diff(b))
                        .collect::<Vec<_>>();
                    if let Some(first) = previous.replace(delta.clone()) {
                        assert!(first != delta, "stationary reflection");
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn hidden_optical_batches_allocate_nothing_1x_4x() -> anyhow::Result<()> {
        let mut scene = build_water_scene(1.);
        scene.materials[2] = flat_material("skin.shpk", [0.8, 0.4, 0.2]);
        for msaa in [1, 4] {
            let mut ctx = strict_webgpu_context(msaa)?;
            let mut hidden = ctx.create_model(&scene, Default::default());
            hidden.set_surfaces_visible(false);
            render_rgba(
                &mut ctx,
                &[&hidden],
                [128; 2],
                0.,
                0.65,
                1.6,
                Default::default(),
            )?;
            assert_eq!(ctx.optical_passes(), (false, false));
            assert_eq!(ctx.refraction_capture_count(), 0);
            assert_eq!(ctx.cached_model_pipeline_count(), 0);
        }
        Ok(())
    }

    #[test]
    fn water_reflection_rejects_submerged_receivers_in_1x_and_4x() -> anyhow::Result<()> {
        let mut scene = build_water_scene(1.);
        scene.meshes.pop(); // The opaque checker bed is the only possible receiver.
        for msaa in [1, 4] {
            let mut ctx = strict_webgpu_context(msaa)?;
            let instance = ctx.create_model(&scene, PreparedModelOptions::default());
            let mut options = ModelRenderOptions { bloom: false, ..Default::default() };
            let on = render_rgba(&mut ctx, &[&instance], [128; 2], 0.3, 0.65, 2.2, options)?;
            options.water_screen_reflections = false;
            let off = render_rgba(&mut ctx, &[&instance], [128; 2], 0.3, 0.65, 2.2, options)?;
            assert!(on == off, "the submerged checker leaked into the reflected ray");
        }
        Ok(())
    }

    #[test]
    fn screen_refraction_zero_overhead_for_non_refractive_scenes() -> anyhow::Result<()> {
        for msaa in [1, 4] {
            let mut ctx = strict_webgpu_context(msaa)?;
            let opaque_model = ModelData {
                meshes: vec![quad_mesh(
                    [
                        [-0.5, -0.5, 0.0],
                        [0.5, -0.5, 0.0],
                        [0.5, 0.5, 0.0],
                        [-0.5, 0.5, 0.0],
                    ],
                    [0.0, 0.0, 1.0],
                    [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
                    0,
                    "normal",
                )],
                materials: vec![flat_material("bg.shpk", [0.8, 0.3, 0.2])],
                textures: Vec::new(),
                bounds: ModelBounds::default(),
            };
            let opaque = ctx.create_model(&opaque_model, PreparedModelOptions::default());
            let _ = render_rgba(
                &mut ctx,
                &[&opaque],
                [96, 96],
                0.0,
                0.0,
                2.5,
                ModelRenderOptions::default(),
            )?;
            assert_eq!(
                ctx.refraction_capture_count(),
                0,
                "MSAA {msaa}: opaque scene must not trigger refraction capture"
            );
            assert_eq!(
                ctx.refraction_viewport(),
                None,
                "MSAA {msaa}: refraction pass must stay unallocated without refracting meshes"
            );

            // Render one refracting glass scene -> exactly 1 capture.
            let glass_model = build_glass_scene(1.5, 0.08);
            let glass = ctx.create_model(&glass_model, PreparedModelOptions::default());
            let _ = render_rgba(
                &mut ctx,
                &[&glass],
                [96, 96],
                0.0,
                0.0,
                2.5,
                ModelRenderOptions::default(),
            )?;
            assert_eq!(ctx.refraction_capture_count(), 1);
            assert_eq!(ctx.refraction_viewport(), Some([96, 96]));

            // Subsequent opaque-only frame must not execute another capture.
            let _ = render_rgba(
                &mut ctx,
                &[&opaque],
                [96, 96],
                0.0,
                0.0,
                2.5,
                ModelRenderOptions::default(),
            )?;
            assert_eq!(
                ctx.refraction_capture_count(),
                1,
                "MSAA {msaa}: subsequent opaque frame must skip refraction capture"
            );
        }
        Ok(())
    }

    #[test]
    fn screen_refraction_glass_distorts_background_and_rejects_foreground_in_1x_and_4x_msaa()
    -> anyhow::Result<()> {
        for msaa in [1, 4] {
            let mut ctx = strict_webgpu_context(msaa)?;
            let neutral = ctx.create_model(
                &build_glass_scene(1.0, 0.08),
                PreparedModelOptions::default(),
            );
            let refractive = ctx.create_model(
                &build_glass_scene(1.5, 0.08),
                PreparedModelOptions::default(),
            );
            let opts = ModelRenderOptions::default();
            let img_neutral = render_rgba(&mut ctx, &[&neutral], [128, 128], 0.0, 0.0, 2.2, opts)?;
            let img_refract =
                render_rgba(&mut ctx, &[&refractive], [128, 128], 0.0, 0.0, 2.2, opts)?;

            if let Some(dir) = std::env::var_os("XIV_FRAME_IMAGES") {
                let rgba = render_rgba(&mut ctx, &[&refractive], [384; 2], 0., 0., 2.2, opts)?;
                std::fs::write(std::path::Path::new(&dir).join(format!("glass-edge-{msaa}.rgba")), rgba)?;
            }
            // Refracted IOR=1.5 shifts the red/blue backdrop seam across the center glass strip.
            let mut shifted_seam_pixels = 0usize;
            for y in 44..84 {
                for x in 56..72 {
                    let idx = (y * 128 + x) * 4;
                    let dr = img_neutral[idx].abs_diff(img_refract[idx]);
                    let db = img_neutral[idx + 2].abs_diff(img_refract[idx + 2]);
                    if dr > 20 || db > 20 {
                        shifted_seam_pixels += 1;
                    }
                }
            }
            assert!(
                shifted_seam_pixels > 80,
                "MSAA {msaa}: expected significant glass refraction shift across seam, got {shifted_seam_pixels}"
            );

            // Pixels on the glass immediately to the left of the foreground green bar must not
            // bleed bright green from the foreground bar (depth anti-bleeding check).
            let mut green_bleed_pixels = 0usize;
            for y in 48..80 {
                for x in 68..76 {
                    let idx = (y * 128 + x) * 4;
                    let r = img_refract[idx] as i32;
                    let g = img_refract[idx + 1] as i32;
                    let b = img_refract[idx + 2] as i32;
                    if g > r + 40 && g > b + 40 {
                        green_bleed_pixels += 1;
                    }
                }
            }
            assert_eq!(
                green_bleed_pixels, 0,
                "MSAA {msaa}: foreground green bar leaked into glass refraction ({green_bleed_pixels} px)"
            );

            // Verify multi-size resize stability with odd & even dimensions.
            for dims in [[193, 111], [96, 144], [128, 128]] {
                let resized =
                    render_rgba(&mut ctx, &[&refractive], dims, 0.0, 0.0, 2.2, opts)?;
                assert_eq!(resized.len(), (dims[0] * dims[1] * 4) as usize);
                assert_eq!(ctx.refraction_viewport(), Some(dims));
            }
        }
        Ok(())
    }

    #[test]
    fn screen_refraction_water_ripples_underwater_backdrop_and_handles_resize_in_1x_and_4x_msaa()
    -> anyhow::Result<()> {
        for msaa in [1, 4] {
            let mut ctx = strict_webgpu_context(msaa)?;
            let calm = ctx.create_model(&build_water_scene(0.0), PreparedModelOptions::default());
            let wavy = ctx.create_model(&build_water_scene(2.0), PreparedModelOptions::default());

            let opts_t0 = ModelRenderOptions {
                uv_scroll_time: 0.0,
                ..Default::default()
            };
            let opts_t1 = ModelRenderOptions {
                uv_scroll_time: 1.5,
                ..Default::default()
            };

            let img_calm = render_rgba(&mut ctx, &[&calm], [128, 128], 0.3, 0.85, 2.2, opts_t0)?;
            let img_wavy_t0 =
                render_rgba(&mut ctx, &[&wavy], [128, 128], 0.3, 0.85, 2.2, opts_t0)?;
            let img_wavy_t1 =
                render_rgba(&mut ctx, &[&wavy], [128, 128], 0.3, 0.85, 2.2, opts_t1)?;

            let diff = |a: &[u8], b: &[u8]| -> usize {
                a.chunks_exact(4)
                    .zip(b.chunks_exact(4))
                    .filter(|(pa, pb)| {
                        pa[0].abs_diff(pb[0]) > 4
                            || pa[1].abs_diff(pb[1]) > 4
                            || pa[2].abs_diff(pb[2]) > 4
                    })
                    .count()
            };
            if let Some(dir) = std::env::var_os("XIV_FRAME_IMAGES") {
                let rgba = render_rgba(&mut ctx, &[&wavy], [384; 2], 0.3, 0.85, 2.2, opts_t1)?;
                std::fs::write(std::path::Path::new(&dir).join(format!("water-checker-{msaa}.rgba")), rgba)?;
            }
            let calm_vs_wavy = diff(&img_calm, &img_wavy_t0);
            let time_delta = diff(&img_wavy_t0, &img_wavy_t1);
            assert!(
                calm_vs_wavy > 300,
                "MSAA {msaa}: wavy water refraction must distort submerged checker (changed={calm_vs_wavy})"
            );
            assert!(
                time_delta > 200,
                "MSAA {msaa}: animated water clock must shift refracted underwater pattern (changed={time_delta})"
            );

            // Resize and rebind the visibility textures (enabling shadows + SSAO mid-session).
            let opts_vis = ModelRenderOptions {
                shadows_enabled: true,
                ao_mode: AoMode::Ssao,
                uv_scroll_time: 1.5,
                ..Default::default()
            };
            for dims in [[177, 105], [64, 64]] {
                let frame = render_rgba(&mut ctx, &[&wavy], dims, 0.3, 0.85, 2.2, opts_vis)?;
                assert_eq!(frame.len(), (dims[0] * dims[1] * 4) as usize);
                assert_eq!(ctx.refraction_viewport(), Some(dims));
            }
        }
        Ok(())
    }

    #[test]
    fn multi_height_water_pools_reflect_independent_heights() -> anyhow::Result<()> {
        let mut ctx = strict_webgpu_context(1)?;

        let make_water_mat = || {
            let mut m = fallback_material();
            m.path = Some("test/stepped_water.mtrl".to_owned());
            m.shader_package_name = Some("water.shpk".to_owned());
            m.diffuse_color = [1.0, 1.0, 1.0];
            m.opacity = 1.0;
            m.transparency = 1.0;
            m.normal_scale = 0.0; // flat mirror for crisp deterministic reflection verification
            m.alpha_mode = MaterialAlphaMode::Blend;
            m.render_mode = MaterialRenderMode::Transparent;
            m.water_deep_color = [0.01, 0.02, 0.04, 1.0];
            m.water_refraction_color = [0.05, 0.08, 0.12, 1.0];
            m.water_optics = Some(WaterOptics {
                color_mode: WaterColorMode::Depth,
                depth_rate: 4.0,
                reflection_power: 1.0,
                shore_rate: 8.0,
                sea_wave_scale: 0.5,
                wave_time: [0.0, 0.0],
                ..WaterOptics::package_default(false)
            });
            m
        };

        // Two-tier stepped water scene:
        // - Lower pool at y = -0.4 (left: x in [-2.5, -0.15], z in [-1.6, 1.6]) with a bright RED wall
        // - Upper pool at y = +0.4 (right: x in [0.15, 2.5], z in [-1.6, 1.6]) with a bright GREEN wall
        // - Vertical step = 0.8m (> 0.25m clustering threshold) -> 2 independent planar mirror layers.
        let dark_bed = flat_material("bg.shpk", [0.02, 0.02, 0.03]);
        let mut red_wall = flat_material("bg.shpk", [1.0, 0.04, 0.04]);
        red_wall.emissive_color = [1.5, 0.04, 0.04];
        let mut green_wall = flat_material("bg.shpk", [0.04, 1.0, 0.12]);
        green_wall.emissive_color = [0.04, 1.5, 0.12];
        let water_mat = make_water_mat();

        let make_pool = |x0: f32, x1: f32, y: f32, z0: f32, z1: f32, wall_mat: usize| -> Vec<ModelMesh> {
            let bed = quad_mesh(
                [[x0, y - 0.6, z0], [x1, y - 0.6, z0], [x1, y - 0.6, z1], [x0, y - 0.6, z1]],
                [0.0, 1.0, 0.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                0,
                "normal",
            );
            let water = quad_mesh(
                [[x0, y, z0], [x1, y, z0], [x1, y, z1], [x0, y, z1]],
                [0.0, 1.0, 0.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                3,
                "normal",
            );
            // Bright wall behind a dark lintel/bridge:
            // Main camera looking down is occluded by the dark lintel (so SSR cannot see the colored wall),
            // while each pool's independent planar mirror camera looks UP under the lintel and reflects
            // its own colored wall cleanly.
            let wall = quad_mesh(
                [
                    [x0 + 0.05, y, z0 + 0.15],
                    [x1 - 0.05, y, z0 + 0.15],
                    [x1 - 0.05, y + 0.72, z0 + 0.15],
                    [x0 + 0.05, y + 0.72, z0 + 0.15],
                ],
                [0.0, 0.0, 1.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                wall_mat,
                "normal",
            );
            let lintel = quad_mesh(
                [
                    [x0 + 0.05, y + 0.42, -0.35],
                    [x1 - 0.05, y + 0.42, -0.35],
                    [x1 - 0.05, y + 1.45, -0.35],
                    [x0 + 0.05, y + 1.45, -0.35],
                ],
                [0.0, 0.0, 1.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                0,
                "normal",
            );
            vec![bed, water, wall, lintel]
        };

        let mut meshes = make_pool(-2.5, -0.15, -0.4, -1.6, 1.6, 1);
        meshes.extend(make_pool(0.15, 2.5, 0.4, -1.6, 1.6, 2));

        let data = ModelData {
            meshes,
            materials: vec![dark_bed, red_wall, green_wall, water_mat],
            textures: Vec::new(),
            bounds: ModelBounds {
                min: [-2.6, -1.1, -1.7],
                max: [2.6, 2.3, 1.7],
                center: [0.0, 0.25, 0.0],
                radius: 3.1,
            },
        };
        let model = ctx.create_model(&data, PreparedModelOptions::default());

        let base_opts = ModelRenderOptions {
            bloom: false,
            water_screen_reflections: true,
            water_planar_reflections: false,
            ..Default::default()
        };
        let multi_opts = ModelRenderOptions {
            water_planar_reflections: true,
            ..base_opts
        };

        // Low grazing pitch so Fresnel reflection is strong on both stepped water tiers.
        const W: u32 = 256;
        const H: u32 = 256;
        let img_no_planar = render_rgba(&mut ctx, &[&model], [W, H], 0.0, 0.20, 2.1, base_opts)?;
        let img_multi = render_rgba(&mut ctx, &[&model], [W, H], 0.0, 0.20, 2.1, multi_opts)?;

        // Confirm frame ledger allocated 1 scene + 2 mirror layers (= 3 layers total) and stays well under 256 MiB.
        let refl_cost = ctx
            .frame_ledger()
            .targets
            .iter()
            .find(|t| t.name == "refraction + mirror")
            .expect("refraction + mirror target");
        assert_eq!(refl_cost.layers, 3, "expected 1 scene + 2 independent mirror layers");

        // Measure planar reflection gain independently on the left half (lower red pool)
        // and right half (upper green pool).
        let mut left_red_gain = 0usize;
        let mut right_green_gain = 0usize;
        for y in 0..H as usize {
            for x in 0..W as usize {
                let idx = (y * W as usize + x) * 4;
                let dr = img_multi[idx].saturating_sub(img_no_planar[idx]);
                let dg = img_multi[idx + 1].saturating_sub(img_no_planar[idx + 1]);
                if x < (W as usize) / 2 && dr > 20 && img_multi[idx] > img_multi[idx + 1].saturating_add(15) {
                    left_red_gain += 1;
                }
                if x >= (W as usize) / 2 && dg > 20 && img_multi[idx + 1] > img_multi[idx].saturating_add(15) {
                    right_green_gain += 1;
                }
            }
        }
        eprintln!(
            "MULTI_HEIGHT_WATER layers={} left_red_refl_px={left_red_gain} right_green_refl_px={right_green_gain}",
            refl_cost.layers
        );
        assert!(
            left_red_gain > 150,
            "lower water pool (y=0.0) must reflect its red wall: {left_red_gain}"
        );
        assert!(
            right_green_gain > 150,
            "upper water pool (y=1.5) must independently reflect its green wall: {right_green_gain}"
        );

        if let Some(dir) = std::env::var_os("XIV_WORLD_VERIFY_DIR") {
            let dir = std::path::Path::new(&dir);
            std::fs::create_dir_all(dir)?;
            image::save_buffer(
                dir.join("d4_water_before_no_planar.png"),
                &img_no_planar,
                W,
                H,
                image::ColorType::Rgba8,
            )?;
            image::save_buffer(
                dir.join("d4_water_after_multi_height.png"),
                &img_multi,
                W,
                H,
                image::ColorType::Rgba8,
            )?;
        }
        Ok(())
    }

    #[test]
    fn park_releases_track_d_transients_preserves_track_b_pipelines_zero_diff() -> anyhow::Result<()> {
        let mut ctx = strict_webgpu_context(1)?;

        // Combined world + character scene exercising all cross-track subsystems:
        // - Track D: 2 stepped water planes (multi-height planar mirror + refraction),
        //   bgprop dynamic wave (`prev_wave` in MotionPass), terrain.shpk bg surface.
        // - Track B: SSS (`skin.shpk`), OIT (`charactertransparency.shpk`),
        //   visibility (shadows + temporal GTAO), motion, lens (TAA + DoF), mirror, refraction.
        let mut terrain_mat = flat_material("terrain.shpk", [0.35, 0.42, 0.28]);
        terrain_mat.render_backfaces = true;

        let mut skin_mat = flat_material("skin.shpk", [0.82, 0.62, 0.52]);
        skin_mat.render_backfaces = false;

        let mut oit_mat = fallback_material();
        oit_mat.path = Some("test/oit_cloth.mtrl".to_owned());
        oit_mat.shader_package_name = Some("charactertransparency.shpk".to_owned());
        oit_mat.diffuse_color = [0.2, 0.65, 0.9];
        oit_mat.opacity = 0.45;
        oit_mat.transparency = 0.45;
        oit_mat.alpha_mode = MaterialAlphaMode::Blend;
        oit_mat.render_mode = MaterialRenderMode::Transparent;
        oit_mat.render_backfaces = true;

        let mut water_mat = fallback_material();
        water_mat.path = Some("test/park_water.mtrl".to_owned());
        water_mat.shader_package_name = Some("water.shpk".to_owned());
        water_mat.diffuse_color = [1.0, 1.0, 1.0];
        water_mat.opacity = 1.0;
        water_mat.transparency = 1.0;
        water_mat.normal_scale = 0.0;
        water_mat.alpha_mode = MaterialAlphaMode::Blend;
        water_mat.render_mode = MaterialRenderMode::Transparent;
        water_mat.water_deep_color = [0.02, 0.06, 0.10, 1.0];
        water_mat.water_refraction_color = [0.15, 0.25, 0.35, 1.0];
        water_mat.water_optics = Some(WaterOptics {
            color_mode: WaterColorMode::Depth,
            depth_rate: 2.0,
            reflection_power: 0.9,
            shore_rate: 5.0,
            sea_wave_scale: 0.5,
            wave_time: [0.0, 0.0],
            ..WaterOptics::package_default(false)
        });

        let mut foliage_mat = flat_material("bgprop.shpk", [0.22, 0.72, 0.28]);
        foliage_mat.render_backfaces = true;

        let meshes = vec![
            // Terrain bed
            quad_mesh(
                [[-2.0, -0.7, -1.5], [2.0, -0.7, -1.5], [2.0, -0.7, 1.5], [-2.0, -0.7, 1.5]],
                [0.0, 1.0, 0.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                0,
                "normal",
            ),
            // Skin quad (triggers SSS ScatterMrt + Diffusion)
            quad_mesh(
                [[-0.5, 0.0, -0.3], [0.1, 0.0, -0.3], [0.1, 0.8, -0.3], [-0.5, 0.8, -0.3]],
                [0.0, 0.0, 1.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                1,
                "normal",
            ),
            // Transparent cloth quad (triggers weighted OIT)
            quad_mesh(
                [[0.15, 0.1, -0.15], [0.75, 0.1, -0.15], [0.75, 0.85, -0.15], [0.15, 0.85, -0.15]],
                [0.0, 0.0, 1.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                2,
                "normal",
            ),
            // Lower water pool at y = -0.3
            quad_mesh(
                [[-1.8, -0.3, -1.2], [-0.1, -0.3, -1.2], [-0.1, -0.3, 1.2], [-1.8, -0.3, 1.2]],
                [0.0, 1.0, 0.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                3,
                "normal",
            ),
            // Upper water pool at y = +0.35 (distinct height -> 2 mirror layers)
            quad_mesh(
                [[0.1, 0.35, -1.2], [1.8, 0.35, -1.2], [1.8, 0.35, 1.2], [0.1, 0.35, 1.2]],
                [0.0, 1.0, 0.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                3,
                "normal",
            ),
            // bgprop foliage card (uses dynamic wave field)
            quad_mesh(
                [[-1.1, -0.2, 0.2], [-0.6, -0.2, 0.2], [-0.6, 0.6, 0.2], [-1.1, 0.6, 0.2]],
                [0.0, 0.0, 1.0],
                [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
                4,
                "normal",
            ),
        ];

        let data = ModelData {
            meshes,
            materials: vec![terrain_mat, skin_mat, oit_mat, water_mat, foliage_mat],
            textures: Vec::new(),
            bounds: ModelBounds {
                min: [-2.0, -0.8, -1.5],
                max: [2.0, 1.0, 1.5],
                center: [0.0, 0.1, 0.0],
                radius: 2.6,
            },
        };
        let model = ctx.create_model(&data, PreparedModelOptions::default());

        // Populate dynamic wave field so MotionPass allocates Track D's prev_wave texture.
        let wave_rg = vec![[0.25f32, -0.15]; 16 * 16];
        ctx.set_dynamic_wave(16, [0.0, 0.0], 8.0, 1.0, 1.0, 0.35, &wave_rg)?;

        let full_opts = ModelRenderOptions {
            bloom: false,
            shadows_enabled: true,
            ao_mode: AoMode::Gtao,
            ao_temporal: true,
            taa_enabled: true,
            taa_camera_only: false,
            depth_of_field: Some(crate::render::DepthOfField::default()),
            skin_screen_diffusion: true,
            weighted_oit: true,
            water_screen_reflections: true,
            water_planar_reflections: true,
            ..Default::default()
        };

        let snapshot_pipelines = |ctx: &ModelRenderContext| -> Vec<String> {
            let mut ids = Vec::new();
            ids.extend(ctx.pipelines.scatter_pipelines.pipeline_ids());
            if let Some(p) = &ctx.pipelines.oit_pipeline {
                ids.push(format!("oit:{p:?}"));
            }
            if let Some(v) = &ctx.targets.visibility {
                ids.extend(v.pipeline_ids());
            }
            ids.extend(ctx.pipelines.motion_pipelines.pipeline_ids());
            if let Some(l) = &ctx.targets.lens {
                ids.extend(l.pipeline_ids());
            }
            ids.extend(ctx.pipelines.mirror_pipelines.pipeline_ids());
            ids.extend(ctx.pipelines.refraction_pipelines.pipeline_ids());
            ids.extend(ctx.pipelines.grade_pipelines.pipeline_ids());
            ids.sort();
            ids
        };

        // 1) Warm all Track B & Track D passes and pipelines.
        let pre_park_taa = render_rgba(&mut ctx, &[&model], [192, 192], 0.15, 0.32, 2.2, full_opts)?;
        assert!(ctx.frame_ledger().peak_bytes > 0);
        assert!(ctx.targets.motion.is_some());
        assert!(ctx.targets.mirror.is_some());
        assert!(ctx.targets.refraction.is_some());
        assert!(ctx.targets.scattering.is_some());
        assert!(ctx.targets.oit.is_some());
        assert!(ctx.targets.lens.as_ref().is_some_and(lens::LensPass::has_history));
        assert!(
            ctx.targets
                .visibility
                .as_ref()
                .is_some_and(visibility::VisibilityPass::has_transient_targets)
        );
        let pipes_before = snapshot_pipelines(&ctx);
        assert!(pipes_before.iter().any(|s| s.starts_with("sss_")), "missing SSS pipelines");
        assert!(pipes_before.iter().any(|s| s.starts_with("oit:")), "missing OIT pipeline");
        assert!(pipes_before.iter().any(|s| s.starts_with("vis_depth_")), "missing visibility pipelines");
        assert!(pipes_before.iter().any(|s| s.starts_with("ao_temp:")), "missing temporal AO pipeline");
        assert!(pipes_before.iter().any(|s| s.starts_with("motion_")), "missing motion pipelines");
        assert!(pipes_before.iter().any(|s| s.starts_with("lens_taa:")), "missing lens TAA pipeline");
        assert!(pipes_before.iter().any(|s| s.starts_with("lens_dof:")), "missing lens DoF pipeline");
        assert!(pipes_before.iter().any(|s| s.starts_with("mirror_opaque_")), "missing mirror pipelines");
        assert!(pipes_before.iter().any(|s| s.starts_with("refract_")), "missing refraction pipelines");

        // 2) park(): release all transient targets (including Track D prev_wave & multi-plane mirror/refraction)
        //    while keeping every compiled pipeline handle alive.
        let peak_before = ctx.frame_ledger().peak_bytes;
        let released = ctx.release_transient_targets();
        assert_eq!(released, peak_before);
        assert_eq!(ctx.frame_ledger().peak_bytes, 0);
        assert!(ctx.depth.is_none());
        assert!(ctx.targets.post_process.is_none());
        assert!(ctx.targets.motion.is_none(), "park() must release MotionPass (including prev_wave)");
        assert!(ctx.targets.mirror.is_none(), "park() must release Mirror targets");
        assert!(ctx.targets.refraction.is_none(), "park() must release Refraction color array & depth");
        assert!(ctx.targets.scattering.is_none(), "park() must release ScatterPass targets");
        assert!(ctx.targets.oit.is_none(), "park() must release OIT targets");
        assert!(
            !ctx.targets.lens.as_ref().is_some_and(lens::LensPass::has_history),
            "park() must release LensPass history texture"
        );
        assert!(
            !ctx.targets
                .visibility
                .as_ref()
                .is_some_and(visibility::VisibilityPass::has_transient_targets),
            "park() must release VisibilityPass shadow & AO targets"
        );
        let pipes_parked = snapshot_pipelines(&ctx);
        assert_eq!(
            pipes_parked, pipes_before,
            "park() must retain every compiled pipeline handle across sss/oit/visibility/motion/lens/mirror/refraction"
        );

        // 3) Resume with identical full_opts (fresh temporal sequence, same Halton sample 1 as pre_park_taa):
        //    Must reuse EVERY pipeline handle (0 recompilations) and reproduce pixel-exact frame!
        let post_resume_taa =
            render_rgba(&mut ctx, &[&model], [192, 192], 0.15, 0.32, 2.2, full_opts)?;
        let pipes_after = snapshot_pipelines(&ctx);
        assert_eq!(
            pipes_after, pipes_before,
            "resume() must incur 0 pipeline recompilations across all Track B/D caches"
        );
        assert_eq!(ctx.frame_ledger().peak_bytes, peak_before);
        let diff = pre_park_taa
            .chunks_exact(4)
            .zip(post_resume_taa.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        eprintln!(
            "PARK_RESUME_CROSS_TRACK pipelines={} peak_before={}B released={}B resumed={}B diff_px={diff}",
            pipes_after.len(),
            peak_before,
            released,
            ctx.frame_ledger().peak_bytes,
        );
        assert_eq!(
            diff, 0,
            "water+terrain+SSS+OIT+TAA+GTAO+prev_wave frame must match pre-park pixel-for-pixel after resume"
        );
        Ok(())
    }
}
