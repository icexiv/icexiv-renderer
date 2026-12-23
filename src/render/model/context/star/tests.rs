use super::*;
use crate::render::test_support as gpu;
use anyhow::Result;

fn context() -> Result<ModelRenderContext> {
    gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    Ok(ModelRenderContext::new_with_msaa(
        device,
        queue,
        wgpu::TextureFormat::Rgba8Unorm,
        1,
    ))
}

fn encoder(ctx: &ModelRenderContext) -> FrameEncoder {
    FrameEncoder {
        raw: ctx.device().create_command_encoder(&Default::default()),
        stats: Default::default(),
        cache: Default::default(),
    }
}

#[test]
fn glare_composite_blend() -> Result<()> {
    let ctx = context()?;
    let device = ctx.device();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("glare equation probe"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!(concat!(env!("OUT_DIR"), "/postprocess.wgsl")),
                r#"
@fragment fn blend_probe(@builtin(position) p:vec4f)->@location(0) vec4f {
    let w=floor(p.x)*0.5;
    let coverage=floor(p.y)*0.5;
    let dst=vec4f(vec3f(0.5,1.,2.)*coverage,coverage);
    return glare_composite(dst,vec3f(0.25,0.5,0.75),w);
}"#
            )
            .into(),
        ),
    });
    let pipeline = create_post_pipeline(
        device,
        &shader,
        &device.create_pipeline_layout(&Default::default()),
        "glare blend",
        "blend_probe",
        POST_FORMAT,
    );
    let texture = gpu::create_target_texture(device, 3, 3, POST_FORMAT);
    let view = texture.create_view(&Default::default());
    let mut encoder = encoder(&ctx);
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("blend probe"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline.gpu);
        pass.draw(0..3, 0..1);
    }
    ctx.queue().submit([encoder.raw.finish()]);
    for (i, p) in gpu::read_texture_rgba16f(&ctx, &texture, 3, 3)?
        .iter()
        .enumerate()
    {
        let w = (i % 3) as f32 * 0.5;
        let alpha = (i / 3) as f32 * 0.5;
        let d = alpha * (1. - w);
        eprintln!("BLEND {w} {alpha} {p:?}");
        assert_eq!(*p, [0.25 + 0.5 * d, 0.5 + d, 0.75 + 2. * d, alpha]);
    }
    Ok(())
}

// Start at a single white cell of the reduced glare source to isolate the
// production chromatic kernel from material and Gaussian extraction.
#[test]
fn star_impulse() -> Result<()> {
    let mut ctx = context()?;
    let device = ctx.device().clone();
    let output = gpu::create_target_texture(&device, 1920, 1080, ctx.format())
        .create_view(&Default::default());
    let depth = gpu::create_depth_texture(&device, 1920, 1080, 1).create_view(&Default::default());
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("white impulse"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
@vertex fn vs_main(@builtin(vertex_index) i:u32)->@builtin(position) vec4f {
    return vec4f(array(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[i],0,1);
}
@fragment fn impulse()->@location(0) vec4f { return vec4f(1.); }
"#
            .into(),
        ),
    });
    let pipeline = create_post_pipeline(
        &device,
        &shader,
        &device.create_pipeline_layout(&Default::default()),
        "point",
        "impulse",
        POST_FORMAT,
    );
    let mut draw = |rounds, angle, center: u32, label: &str| -> Result<Vec<[f32; 4]>> {
        let options = ModelRenderOptions {
            star_blur: StarBlurMode::Chromatic,
            star_blur_rounds: rounds,
            star_angle_degrees: angle,
            quality_tier: QualityTier::High,
            output_color_mode: OutputColorMode::GameSqrtUnorm,
            ..Default::default()
        };
        ctx.render_frame(
            &[],
            &output,
            Some(&depth),
            [1920, 1080],
            0.,
            0.,
            2.,
            [0.; 2],
            options,
            &[],
            &[],
            &[],
        )?;
        let ledger = ctx.frame_ledger();
        let bytes = ledger
            .targets
            .iter()
            .filter(|t| t.name.starts_with("star "))
            .map(|t| t.bytes)
            .sum::<u64>();
        assert_eq!(bytes, 777600);
        let post = ctx.targets.post_process.as_ref().unwrap();
        let target = FrameTarget {
            post,
            depth: &depth,
            output: &output,
            clear: wgpu::Color::BLACK,
        };
        let mut encoder = encoder(&ctx);
        {
            let mut pass = target.post_process_write(
                &mut encoder,
                "point",
                &post.scene_view,
                wgpu::Color::TRANSPARENT,
            );
            pass.set_pipeline(&pipeline.gpu);
            pass.set_scissor_rect(center * 8, 67 * 8, 8, 8);
            pass.draw(0..3, 0..1);
        }
        let star = post.stars.as_ref().unwrap();
        star.draw(&target, &mut encoder);
        assert_eq!(encoder.stats.render_passes, 2 + usize::from(rounds) * 4);
        ctx.queue().submit([encoder.raw.finish()]);
        let values = gpu::read_texture_rgba16f(&ctx, star.sum.texture(), 240, 135)?;
        let mut sum = [0.; 3];
        for p in &values {
            assert_eq!(p[3], 0.);
            for i in 0..3 {
                sum[i] += p[i];
            }
        }
        eprintln!("STAR {label} {rounds} {angle} {bytes} {sum:?}");
        if let Some(dir) = std::env::var_os("ICEXIV_CARD_DIR") {
            let path = std::path::Path::new(&dir).join(format!("star_{label}"));
            std::fs::write(path.with_extension("f32"), bytemuck::cast_slice(&values))?;
            let preview: Vec<u8> = values
                .iter()
                .flat_map(|p| [0, 1, 2].map(|c| (p[c].sqrt() * 1020.).round() as u8))
                .collect();
            image::save_buffer(
                path.with_extension("png"),
                &preview,
                240,
                135,
                image::ColorType::Rgb8,
            )?;
        }
        Ok(values)
    };
    let aligned = draw(3, 0., 120, "aligned")?;
    // On a cardinal ray, each distance has a unique base-8 tap path.
    let palette = [
        [0.5, 0.5, 0.5],
        [0.5, 0.2, 0.6],
        [0.2, 0.2, 1.],
        [0.2, 0.3, 0.7],
        [0.2, 0.6, 0.2],
        [0.6, 0.6, 0.2],
        [0.7, 0.5, 0.2],
        [1., 0.2, 0.2],
    ];
    for d in [1, 8, 16, 24, 32, 40, 48, 56, 64] {
        let p = aligned[67 * 240 + 120 - d];
        eprintln!("TAP {d} {p:?}");
        for c in 0..3 {
            let mut expected = 1.;
            for (j, gain) in [0.5, 1., 0.375].into_iter().enumerate() {
                let i = (d >> (3 * j)) % 8;
                expected *= gain * (0.63 + (palette[i][c] - 0.63) * j as f32 / 6.);
            }
            expected *= 0.95_f32.powf(d as f32 * std::f32::consts::FRAC_PI_8.atan());
            assert!((p[c] - expected).abs() < 0.0006, "{d} {c} {p:?} {expected}");
        }
    }
    let short = draw(2, 25., 120, "light")?;
    let full = draw(3, 25., 120, "full")?;
    for i in 0..4 {
        let theta = (25. + i as f32 * 90.).to_radians();
        // The last light tap is at 63. Bilinear support reaches 64.
        let x = (120. - theta.sin() * 68.).round() as usize;
        let y = (67. - theta.cos() * 68.).round() as usize;
        let k = y * 240 + x;
        eprintln!("RAY {i} {x} {y} {:?} {:?}", short[k], full[k]);
        assert!(full[k][2] > 0.0005 && short[k][2] < 0.0001);
    }
    let edge = draw(3, 25., 0, "edge")?;
    assert!(edge.chunks_exact(240).all(|row| row[239] == [0.; 4]));
    for (tier, mode, bloom) in [
        (QualityTier::Low, StarBlurMode::Chromatic, true),
        (QualityTier::High, StarBlurMode::Off, true),
        (QualityTier::Medium, StarBlurMode::Chromatic, false),
    ] {
        let o = ModelRenderOptions {
            quality_tier: tier,
            star_blur: mode,
            bloom,
            ..Default::default()
        };
        ctx.render_frame(
            &[],
            &output,
            Some(&depth),
            [1920, 1080],
            0.,
            0.,
            2.,
            [0.; 2],
            o,
            &[],
            &[],
            &[],
        )?;
        assert!(ctx.targets.post_process.as_ref().unwrap().stars.is_none());
        assert!(
            !ctx.frame_ledger()
                .targets
                .iter()
                .any(|t| t.name.starts_with("star "))
        );
    }
    Ok(())
}

/// Regression for P0-3: verify GameSqrtUnorm composites sqrt-space glare in sqrt
/// space (no ~2.2x dark-background double-sqrt brightening), applies glaremerge.0
/// desaturation, and extracts sub-1.0 highlights above 2.5/255 without peak - 1 cutoff.
#[test]
fn game_sqrt_glare_space_and_threshold() -> Result<()> {
    let ctx = context()?;
    let device = ctx.device();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("game sqrt glare probe"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!(concat!(env!("OUT_DIR"), "/postprocess.wgsl")),
                r#"
@fragment fn sqrt_glare_probe(@builtin(position) p: vec4f) -> @location(0) vec4f {
    let idx = u32(floor(p.x));
    if idx == 0u {
        // Dark background (scene = 0) + dim neutral sqrt glare g = 0.2.
        // glare_merge(0.2, 1.0): s = 0.6, w = 0.2 -> mix(0.3, 0.2, 0.2) = 0.28.
        // Squaring back to linear then sqrt output must NOT double-sqrt to sqrt(0.28)=0.53.
        let g = glare_merge(vec3f(0.2), 1.0);
        let linear = g * g;
        let out = game_signal(tonemap_lut(linear));
        return vec4f(out, g.r);
    }
    if idx == 1u {
        // Chromatic dim glare (0.3, 0.0, 0.0): glare_merge desaturates toward 0.5*0.3=0.15.
        let g = glare_merge(vec3f(0.3, 0.0, 0.0), 1.0);
        return vec4f(g, 1.0);
    }
    if idx == 2u {
        // Bright chromatic glare (3.0, 0.0, 0.0): s*1/3 = 1.0 -> preserves full chroma.
        let g = glare_merge(vec3f(3.0, 0.0, 0.0), 1.0);
        return vec4f(g, 1.0);
    }
    // Sub-1.0 scene radiance (0.25) with post.mask.y = 1.0 (GameSqrtUnorm) must
    // extract sqrt(0.25) = 0.5 without the legacy peak - 1 cutoff.
    return vec4f(bloom_tap(vec2f(0.5)), 1.0);
}"#
            )
            .into(),
        ),
    });
    let pipeline = create_post_pipeline(
        device,
        &shader,
        &ctx.gpu.post_pipeline_layout,
        "sqrt glare probe",
        "sqrt_glare_probe",
        POST_FORMAT,
    );
    let src_view = create_post_texture_view(device, "sqrt glare src", 1, 1);
    let delta_view = create_post_texture_view(device, "sqrt glare delta", 1, 1);
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("sqrt glare probe uniform"),
        contents: bytemuck::bytes_of(&PostUniform {
            params: [1., 1., BLOOM_THRESHOLD, 2.],
            mask: [1., 1., 0., 0.],
            filter: [0., 1., 0., 0.],
        }),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let bind_group = create_post_bind_group(
        device,
        &ctx.gpu.post_bind_group_layout,
        &src_view,
        &ctx.gpu.post_sampler,
        &uniform,
        &delta_view,
        &src_view,
        "sqrt glare probe group",
    );
    let texture = gpu::create_target_texture(device, 4, 1, POST_FORMAT);
    let view = texture.create_view(&Default::default());
    let mut encoder = encoder(&ctx);
    {
        // Clear src_tex to linear 0.25 and delta_tex to 0.0 for pixel 3 bloom_tap check.
        let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear src"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &src_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.25,
                        g: 0.25,
                        b: 0.25,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear delta"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &delta_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sqrt glare probe"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline.gpu);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    ctx.queue().submit([encoder.raw.finish()]);
    let px = gpu::read_texture_rgba16f(&ctx, &texture, 4, 1)?;
    // Pixel 0: g = 0.28; linear = 0.0784; tonemapped sqrt stays ~0.276 (far below old sqrt(0.28)=0.529).
    assert!((px[0][3] - 0.28).abs() < 0.002, "glare_merge(0.2)={:?}", px[0]);
    assert!(
        (px[0][0] - 0.276).abs() < 0.01,
        "GameSqrtUnorm dark-bg glare must stay in sqrt space: {:?}",
        px[0]
    );
    // Pixel 1: (0.3, 0, 0) -> s=0.3, w=0.1 -> mix(0.15, v, 0.1) = (0.165, 0.135, 0.135).
    assert!((px[1][0] - 0.165).abs() < 0.002 && (px[1][1] - 0.135).abs() < 0.002);
    // Pixel 2: (3.0, 0, 0) -> s=3.0, w=1.0 -> exact (3.0, 0, 0).
    assert!((px[2][0] - 3.0).abs() < 0.005 && px[2][1].abs() < 0.001);
    // Pixel 3: sub-1.0 scene radiance (0.25) extracts sqrt(0.25) = 0.5 in GameSqrtUnorm.
    assert!(
        (px[3][0] - 0.5).abs() < 0.005,
        "GameSqrtUnorm bloom_tap must extract sub-1.0 highlights: {:?}",
        px[3]
    );
    Ok(())
}
