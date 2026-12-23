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
