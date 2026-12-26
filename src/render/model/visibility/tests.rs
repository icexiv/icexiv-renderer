use super::*;

#[test]
fn cascades_cover_both_sides_of_the_split_even_for_vertical_sun() {
    let center = Vec3::new(2., -1., 3.);
    let radius = 2.;
    let mut c = camera_uniform(
        center.into(),
        radius,
        [600, 400],
        0.6,
        0.25,
        2.,
        [0.; 2],
        Default::default(),
    );
    for light in [Vec3::Y, Vec3::NEG_Y, Vec3::new(-1., 0.5, 0.25).normalize()] {
        c.light_dir = light.extend(0.).to_array();
        fit_cascades(&mut c, center, radius, Default::default());
        let eye = Vec3::from_slice(&c.camera_position);
        let direction = -Vec3::from_slice(&c.view_dir);
        let split = c.cascade_splits[0];
        let overlap = c.cascade_params[1];
        let [near_texel, far_texel, ..] = c.cascade_texels;
        assert!(overlap > 0. && split - overlap > 0. && near_texel > 0. && far_texel > 0.);
        for matrix in c.cascade_projection.into_iter().take(2) {
            let vp = Mat4::from_cols_array_2d(&matrix);
            for depth in [split - overlap, split, split + overlap] {
                let p = vp.transform_point3(eye + direction * depth);
                assert!(p.x.abs() < 1. && p.y.abs() < 1. && (0.0..1.0).contains(&p.z));
            }
        }
        assert_ne!(c.cascade_projection[0], c.cascade_projection[1]);
    }
}

#[test]
fn visibility_targets_preserve_aspect_ratio_and_bound_resolution() {
    let off = ModelRenderOptions::default().normalized();
    assert!(!off.shadows_enabled && off.ao_mode == AoMode::Off);
    assert_eq!(Targets::new([64; 2], off).ao, None);
    let on = ModelRenderOptions {
        shadows_enabled: true,
        ao_mode: AoMode::Ssao,
        ..off
    }
    .normalized();
    for (quality_tier, expected) in [
        (QualityTier::High, [66, 50]),
        (QualityTier::Medium, [33, 25]),
    ] {
        let o = ModelRenderOptions {
            quality_tier,
            ao_mode: AoMode::Gtao,
            ..on
        };
        assert_eq!(ao_size([131, 99], o), Some(expected));
    }
    for (size, expected) in [
        ([0, 0], [1, 1]),
        ([131, 99], [131, 99]),
        ([3840, 2160], [1280, 720]),
    ] {
        let targets = Targets::new(size, on);
        assert_eq!(targets.ao, Some(expected));
        assert!(targets.shadows.is_some());
    }
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]

fn resize_visibility_targets_at_webgpu_binding_limits() -> anyhow::Result<()> {
    crate::render::test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let limits = ModelRenderContext::required_limits(adapter.limits());
    assert!(
        limits.max_sampled_textures_per_shader_stage <= 16
            && limits.max_samplers_per_shader_stage <= 16
    );
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: limits,
        ..Default::default()
    }))?;
    let mut ctx = ModelRenderContext::new_with_msaa(device, queue, Format::Rgba8UnormSrgb, 4);
    let mut c = camera_uniform(
        [0.; 3],
        1.,
        [99, 75],
        0.,
        0.,
        2.,
        [0.; 2],
        Default::default(),
    );
    assert!(ctx.targets.visibility.is_none());
    for (view, shadows, ao) in [
        ([91, 73], true, false),
        ([91, 73], true, true),
        ([213, 99], false, true),
        ([1, 1], true, true),
    ] {
        let options = ModelRenderOptions {
            shadows_enabled: shadows,
            ao_mode: if ao { AoMode::Ssao } else { AoMode::Off },
            ..Default::default()
        };
        prepare(&mut ctx, &mut c, view, [0.; 3], 1., options);
        let pass = ctx.targets.visibility.as_ref().unwrap();
        assert_eq!(pass.ao_pipelines.is_some(), ao);
        assert_eq!(
            pass.ambient
                .as_ref()
                .map(|a| [a.output.texture().width(), a.output.texture().height()]),
            ao.then_some(view)
        );
        assert_eq!(ctx.targets.maps.ao.texture().format(), Format::Rg16Float);
        assert_eq!(
            ctx.targets
                .maps
                .directional
                .texture()
                .depth_or_array_layers(),
            2
        );
        assert_eq!(
            ctx.targets.maps.directional.texture().format(),
            Format::Depth32Float
        );
    }
    // Test hair and skin endpoints plus the inclusive skin cutoff despite a divergent authored shadow threshold.
    // Read back depth only in this test, after the forward frame.
    use crate::render::{
        model::tests::{test_mesh, test_texture},
        test_support,
    };
    let format = Format::Rgba8UnormSrgb;
    let target = test_support::create_target_texture(ctx.device(), 91, 73, format)
        .create_view(&Default::default());
    let depth = test_support::create_depth_texture(ctx.device(), 91, 73, 4)
        .create_view(&Default::default());
    for (skin, alpha) in [
        (false, 0),
        (false, 255),
        (true, 0),
        (true, 128),
        (true, 255),
    ] {
        let mut material = fallback_material();
        material.alpha_mode = MaterialAlphaMode::Mask;
        material.alpha_threshold = 128. / 255.;
        material.shadow_alpha_threshold = 0.75;
        let mut texture = if skin {
            material.shader_package_name = Some("skin.shpk".into());
            material.base_color_texture = Some(0);
            test_texture(crate::render::ModelTextureKind::BaseColor)
        } else {
            material.shader_package_name = Some("hair.shpk".into());
            material.normal_texture = Some(0);
            test_texture(crate::render::ModelTextureKind::Normal)
        };
        texture.rgba = vec![128, 128, 255, alpha];
        let data = crate::render::ModelData {
            bounds: Default::default(),
            meshes: vec![test_mesh("normal", 0.)],
            materials: vec![material],
            textures: vec![texture],
        };
        let model = ctx.create_model(&data, Default::default());
        let options = ModelRenderOptions {
            shadows_enabled: true,
            ao_mode: AoMode::Ssao,
            ..Default::default()
        };
        ctx.render_scene(
            &[&model],
            &target,
            &depth,
            [91, 73],
            0.,
            0.,
            2.,
            [0.; 2],
            options,
            None,
            &[],
            &[],
        );
        let visibility = ctx.targets.visibility.as_ref().unwrap();
        for (map, expected) in [
            (ctx.targets.maps.directional.texture(), alpha >= 128),
            (
                visibility.ambient.as_ref().unwrap().depth.texture(),
                alpha >= 128,
            ),
        ] {
            let bytes = test_support::read_texture_rgba(&ctx, map, map.width(), map.height())?;
            let coverage = bytes
                .chunks_exact(4)
                .filter(|p| f32::from_le_bytes((*p).try_into().unwrap()) < 1.)
                .count();
            assert_eq!(
                coverage > 0,
                expected,
                "skin={skin} alpha={alpha} width={}",
                map.width()
            );
        }
    }
    Ok(())
}

#[test]
fn focus_preserves_frustum_slices_and_snaps_to_texels() {
    let mut c = camera_uniform(
        [0.; 3],
        15.,
        [1920, 1080],
        0.,
        0.,
        2.,
        [0.; 2],
        Default::default(),
    );
    let options = |shadow_cascades| ModelRenderOptions {
        shadow_cascades,
        ..Default::default()
    };
    fit_cascades(&mut c, Vec3::ZERO, 15., options(ShadowCascades::Three));
    let slices = c.cascade_projection;
    let focus = |x| {
        options(ShadowCascades::Focus {
            center: [x, 0., 0.],
            radius: 0.25,
        })
    };
    fit_cascades(&mut c, Vec3::ZERO, 15., focus(0.));
    assert_eq!(&slices[..3], &c.cascade_projection[..3]);
    assert!(c.cascade_texels[3] < c.cascade_texels[0] / 10.);
    let matrix = c.cascade_projection[3];
    fit_cascades(&mut c, Vec3::ZERO, 15., focus(1e-5));
    assert_eq!(matrix, c.cascade_projection[3]);
    fit_cascades(&mut c, Vec3::ZERO, 15., options(ShadowCascades::Four));
    assert_eq!(c.cascade_params[0], 4.);
    assert!(c.cascade_splits.windows(2).all(|s| s[1] > s[0]));
}

#[test]
fn gtao_depth_pyramid_levels_and_byte_budget() {
    assert_eq!(depth_pyramid_levels([1, 1]), 1);
    assert_eq!(depth_pyramid_levels([4, 4]), 3);
    assert_eq!(depth_pyramid_levels([960, 540]), 5);
    assert_eq!(depth_pyramid_bytes([960, 540]), 1_380_840);
    assert_eq!(depth_pyramid_bytes([480, 270]), 345_000);
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
impl ModelRenderContext {
    pub(crate) fn ao_depth(&self) -> &wgpu::Texture {
        self.targets
            .visibility
            .as_ref()
            .unwrap()
            .ambient
            .as_ref()
            .unwrap()
            .depth
            .texture()
    }

    pub(crate) fn caster_coverage(&self) -> anyhow::Result<[usize; 2]> {
        let t = &self.targets;
        let coverage = |map: &wgpu::Texture| -> anyhow::Result<usize> {
            let bytes = crate::render::test_support::read_texture_rgba(
                self,
                map,
                map.width(),
                map.height(),
            )?;
            Ok(bytes
                .chunks_exact(4)
                .filter(|p| f32::from_le_bytes((*p).try_into().unwrap()) < 1.)
                .count())
        };
        Ok([
            coverage(t.maps.directional.texture())?,
            coverage(self.ao_depth())?,
        ])
    }
}

#[test]
fn shadow_bias_defaults_and_sp_shadow_map_resolution_tiers() {
    let bias = ShadowBiasParams::default();
    assert_eq!(bias.local_chara_normal_bias, 0.0);
    assert_eq!(bias.normal_bias, 0.05);
    assert_eq!(bias.grazing_cos_threshold, 1.0);
    assert_eq!(bias.ortho_depth_bias, 0.007);
    assert_eq!(bias.perspective_depth_bias, [0.01, 0.01, 0.02, 0.04]);

    let c = camera_uniform(
        [0.; 3],
        1.5,
        [1920, 1080],
        0.,
        0.,
        2.,
        [0.; 2],
        ModelRenderOptions::default(),
    );
    assert_eq!(c.directional_vector[0][3], 0.0);
    assert_eq!(c.directional_vector[1][3], 0.05);
    assert_eq!(c.directional_color[0][3], 1.0);
    assert_eq!(c.directional_color[1][3], 0.007);
    assert_eq!(std::mem::size_of::<CameraUniform>(), 3232);

    // sSpShadowMap (ShadowCascades::Focus) follows ShadowTextureSizeType_DX11 (512^2 / 1024^2 / 2048^2).
    let focus = ShadowCascades::Focus {
        center: [0., 1., 0.],
        radius: 1.0,
    };
    for (res, expected_high, expected_med) in [
        (ShadowResolution::Low512, 512, 512),
        (ShadowResolution::Normal1024, 1024, 512),
        (ShadowResolution::High2048, 2048, 1024),
        (ShadowResolution::Auto, 1024, 512),
    ] {
        let high = cascade_size(ModelRenderOptions {
            shadow_cascades: focus,
            shadow_resolution: res,
            quality_tier: QualityTier::High,
            ..Default::default()
        });
        let med = cascade_size(ModelRenderOptions {
            shadow_cascades: focus,
            shadow_resolution: res,
            quality_tier: QualityTier::Medium,
            ..Default::default()
        });
        assert_eq!((high.side, high.layers), (expected_high, 4));
        assert_eq!((med.side, med.layers), (expected_med, 4));
    }

    // 1080p ledger stays <= 256 MiB across all ShadowResolution tiers (including 4-plane water).
    let caps = DeviceCapabilities::new(
        ModelRenderContext::required_limits(wgpu::Limits::default()),
        wgpu::Features::empty(),
    );
    for res in [
        ShadowResolution::Low512,
        ShadowResolution::Normal1024,
        ShadowResolution::High2048,
    ] {
        for mirrors in [0u32, 4u32] {
            let requested = ModelRenderOptions {
                msaa_samples: 4,
                shadows_enabled: true,
                shadow_cascades: focus,
                shadow_resolution: res,
                ao_mode: AoMode::Gtao,
                ao_temporal: true,
                taa_enabled: true,
                bloom: true,
                water_planar_reflections: mirrors > 0,
                offscreen_budget_bytes: 256 << 20,
                ..Default::default()
            };
            let (effective, _, ledger) =
                crate::render::model::context::frame_plan::solve(&caps, requested, |o| {
                    let active_mirrors = if !o.water_planar_reflections {
                        0
                    } else if o.quality_tier == QualityTier::Medium {
                        mirrors.min(2)
                    } else {
                        mirrors
                    };
                    let mut p = crate::render::model::context::frame_plan::FramePlan {
                        mirror_layers: active_mirrors,
                        ..Default::default()
                    };
                    if o.shadows_enabled {
                        p.add(crate::render::model::context::frame_plan::Phase::Shadow, &[], &[]);
                    }
                    if o.needs_motion() {
                        p.add(crate::render::model::context::frame_plan::Phase::Motion, &[], &[]);
                    }
                    if o.ao_mode != AoMode::Off {
                        p.add(
                            crate::render::model::context::frame_plan::Phase::AmbientOcclusion,
                            &[],
                            &[],
                        );
                    }
                    if active_mirrors > 0 {
                        p.add(crate::render::model::context::frame_plan::Phase::Mirror, &[], &[]);
                    }
                    p.add(crate::render::model::context::frame_plan::Phase::Opaque, &[], &[]);
                    if active_mirrors > 0 {
                        p.add(
                            crate::render::model::context::frame_plan::Phase::Refraction,
                            &[],
                            &[],
                        );
                    }
                    if o.bloom {
                        p.add(crate::render::model::context::frame_plan::Phase::Bloom, &[], &[]);
                    }
                    if o.taa_enabled {
                        p.add(crate::render::model::context::frame_plan::Phase::Lens, &[], &[]);
                    }
                    p.add(crate::render::model::context::frame_plan::Phase::Compose, &[], &[]);
                    let l = p.ledger(o, [1920, 1080], Format::Rgba8UnormSrgb, false);
                    (p, l)
                })
                .unwrap();
            eprintln!(
                "R6_LEDGER_1080P res={res:?} mirrors={mirrors} tier={:?} side={} peak={:.2} MiB",
                effective.quality_tier,
                shadow_side(effective),
                ledger.peak_mib()
            );
            assert!(
                ledger.peak_bytes <= 256 << 20,
                "1080p ledger exceeded 256 MiB for {res:?} mirrors={mirrors}: {:.2} MiB",
                ledger.peak_mib()
            );
        }
    }
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
fn gpu_r6_sp_shadow_map_resolution_bias_and_park() -> anyhow::Result<()> {
    use crate::render::test_support as gpu;
    gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    const SIDE: u32 = 160;
    let format = Format::Rgba8UnormSrgb;
    let mut ctx = ModelRenderContext::new_with_msaa(device.clone(), queue.clone(), format, 1);
    let target = gpu::create_target_texture(&device, SIDE, SIDE, format);
    let view = target.create_view(&Default::default());

    let mut mat = fallback_material();
    mat.diffuse_color = [0.85, 0.85, 0.85];
    mat.roughness = 0.7;
    let quad = |name: &str, half: f32, z: f32| {
        let mut m = crate::render::model::tests::test_mesh(name, 0.0);
        let template = m.vertices[0].clone();
        m.vertices = [
            [-half, -half, z],
            [half, -half, z],
            [half, half, z],
            [-half, half, z],
        ]
        .into_iter()
        .map(|position| crate::render::ModelVertex {
            position,
            normal: [0.0, 0.0, 1.0],
            ..template.clone()
        })
        .collect();
        m.indices = vec![0, 1, 2, 0, 2, 3];
        m
    };
    let receiver = quad("receiver", 1.2, 0.0);
    let caster = quad("caster", 0.35, 0.55);
    let data = crate::render::ModelData {
        bounds: Default::default(),
        meshes: vec![receiver, caster],
        materials: vec![mat],
        textures: Vec::new(),
    };
    let model = ctx.create_model(&data, Default::default());
    let focus = ShadowCascades::Focus {
        center: [0., 0., 0.25],
        radius: 1.2,
    };

    let mut images = Vec::new();
    for (res, expected_side) in [
        (ShadowResolution::Low512, 512u32),
        (ShadowResolution::Normal1024, 1024),
        (ShadowResolution::High2048, 2048),
    ] {
        let opts = ModelRenderOptions {
            bloom: false,
            shadows_enabled: true,
            shadow_cascades: focus,
            shadow_resolution: res,
            light_yaw: 0.9,
            ..Default::default()
        };
        ctx.render_frame(
            &[&model],
            &view,
            None,
            [SIDE, SIDE],
            0.0,
            0.0,
            2.4,
            [0.0; 2],
            opts,
            &[],
            &[],
            &[],
        )?;
        let tex = ctx.targets.maps.directional.texture();
        assert_eq!(
            (tex.width(), tex.height(), tex.depth_or_array_layers()),
            (expected_side, expected_side, 4),
            "sSpShadowMap must follow {res:?} = {expected_side}x{expected_side}"
        );
        let rgba = gpu::read_texture_rgba(&ctx, &target, SIDE, SIDE)?;
        images.push((expected_side, rgba));
    }

    // Compare against unshadowed to confirm crisp shadow casting with zero peter-panning.
    ctx.render_frame(
        &[&model],
        &view,
        None,
        [SIDE, SIDE],
        0.0,
        0.0,
        2.4,
        [0.0; 2],
        ModelRenderOptions {
            bloom: false,
            shadows_enabled: false,
            light_yaw: 0.9,
            ..Default::default()
        },
        &[],
        &[],
        &[],
    )?;
    let unshadowed = gpu::read_texture_rgba(&ctx, &target, SIDE, SIDE)?;
    let shadow_px = unshadowed
        .chunks_exact(4)
        .zip(images[2].1.chunks_exact(4))
        .filter(|(a, b)| a[0] > b[0].saturating_add(4))
        .count();
    eprintln!("R6_SP_SHADOW_MAP 512/1024/2048 verified shadowed_px={shadow_px}");
    assert!(shadow_px > 200, "expected crisp cast shadow with retail ShadowBiasParams");

    // park() must drop sSpShadowMap + CSM peak bytes to 0 B.
    let _ = ctx.release_transient_targets();
    assert_eq!(ctx.frame_ledger().peak_bytes, 0);
    assert!(
        !ctx.targets
            .visibility
            .as_ref()
            .is_some_and(VisibilityPass::has_transient_targets)
    );

    if let Some(dir) = std::env::var_os("XIV_TRACK_C_VERIFY_DIR") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir)?;
        image::save_buffer(
            dir.join("r6_shadow_unshadowed.png"),
            &unshadowed,
            SIDE,
            SIDE,
            image::ColorType::Rgba8,
        )?;
        image::save_buffer(
            dir.join("r6_shadow_sp2048_retail_bias.png"),
            &images[2].1,
            SIDE,
            SIDE,
            image::ColorType::Rgba8,
        )?;
    }
    Ok(())
}
