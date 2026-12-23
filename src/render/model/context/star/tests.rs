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
        {
            // Mark the impulse as a weighted emissive surface (delta = (0,0,0,1) -> o0.w = 1)
            // so star_source_fs extracts the unit impulse directly via BrightPass + GlareSource.
            let _ = target.post_process_write(
                &mut encoder,
                "point glare mask",
                &post.glare_delta,
                wgpu::Color {
                    r: 0.,
                    g: 0.,
                    b: 0.,
                    a: 1.,
                },
            );
        }
        let star = post.stars.as_ref().unwrap();
        star.draw(&target, &mut encoder);
        assert_eq!(encoder.stats.render_passes, 3 + usize::from(rounds) * 4);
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
/// space (no ~2.2x dark-background double-sqrt brightening), applies retail glaremerge.0
/// with cMergeWeight.z = 10.0, squares BrightPass via glaresource.0:31, extracts sub-1.0
/// weighted emissive surfaces without peak - 1 cutoff, and outputs zero bloom on matte
/// diffuse surfaces (weight = 0) and unweighted dim backgrounds (delta == 0, peak < 1).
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
        // Retail glare_merge(0.2, 10.0): s = 0.6, w = sat(0.6*10/3) = 1.0 -> exact 0.2.
        // Squaring back to linear then sqrt output must NOT double-sqrt to sqrt(0.2)=0.447.
        let g = glare_merge(vec3f(0.2), 10.0);
        let linear = g * g;
        let out = game_signal(tonemap_lut(linear));
        return vec4f(out, g.r);
    }
    if idx == 1u {
        // Ultra-dim chromatic glare (0.03, 0, 0) with retail z = 10.0:
        // s = 0.03, w = sat(0.03*10/3) = 0.1 -> mix(0.015, v, 0.1) = (0.0165, 0.0135, 0.0135).
        let g = glare_merge(vec3f(0.03, 0.0, 0.0), 10.0);
        return vec4f(g, 1.0);
    }
    if idx == 2u {
        // Bright chromatic glare (0.5, 0, 0) with retail z = 10.0: s*10/3 >= 1 -> exact (0.5, 0, 0).
        let g = glare_merge(vec3f(0.5, 0.0, 0.0), 10.0);
        return vec4f(g, 1.0);
    }
    // Sample bloom_tap at the corresponding column of the 3x1 test scene/delta strip:
    // col 0 (idx 3): weighted sub-1.0 emissive (0.25, delta=(0,0,0,1)) -> sqrt(0.25)*1^2 = 0.5
    // col 1 (idx 4): weighted matte diffuse (0.25, delta=(-0.25,-0.25,-0.25,1)) -> 0.0
    // col 2 (idx 5): unweighted dim blue card ((0.04,0.08,0.15), delta=(0,0,0,0)) -> 0.0
    let col = f32(idx - 3u);
    return vec4f(bloom_tap(vec2f((col + 0.5) / 3.0, 0.5)), 1.0);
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
    let src_view = create_post_texture_view(device, "sqrt glare src", 3, 1);
    let delta_view = create_post_texture_view(device, "sqrt glare delta", 3, 1);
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
    let texture = gpu::create_target_texture(device, 6, 1, POST_FORMAT);
    let view = texture.create_view(&Default::default());
    let mut encoder = encoder(&ctx);
    {
        for (x, src, delta) in [
            (
                0u32,
                wgpu::Color {
                    r: 0.25,
                    g: 0.25,
                    b: 0.25,
                    a: 1.0,
                },
                wgpu::Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 1.0,
                },
            ),
            (
                1u32,
                wgpu::Color {
                    r: 0.25,
                    g: 0.25,
                    b: 0.25,
                    a: 1.0,
                },
                wgpu::Color {
                    r: -0.25,
                    g: -0.25,
                    b: -0.25,
                    a: 1.0,
                },
            ),
            (
                2u32,
                wgpu::Color {
                    r: 0.04,
                    g: 0.08,
                    b: 0.15,
                    a: 0.5,
                },
                wgpu::Color::TRANSPARENT,
            ),
        ] {
            let load = if x == 0 {
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
            } else {
                wgpu::LoadOp::Load
            };
            let fill_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("fill"),
                source: wgpu::ShaderSource::Wgsl(
                    format!(
                        r#"
@vertex fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
    return vec4f(array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3))[i], 0, 1);
}}
@fragment fn fs_src() -> @location(0) vec4f {{ return vec4f({},{},{},{}); }}
@fragment fn fs_delta() -> @location(0) vec4f {{ return vec4f({},{},{},{}); }}
"#,
                        src.r, src.g, src.b, src.a, delta.r, delta.g, delta.b, delta.a
                    )
                    .into(),
                ),
            });
            let empty_layout = device.create_pipeline_layout(&Default::default());
            for (entry, target_view) in [("fs_src", &src_view), ("fs_delta", &delta_view)] {
                let p = create_post_pipeline(
                    device,
                    &fill_shader,
                    &empty_layout,
                    entry,
                    entry,
                    POST_FORMAT,
                );
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(entry),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: target_view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&p.gpu);
                pass.set_scissor_rect(x, 0, 1, 1);
                pass.draw(0..3, 0..1);
            }
        }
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
    let px = gpu::read_texture_rgba16f(&ctx, &texture, 6, 1)?;
    // Pixel 0: g = 0.2; linear = 0.04; tonemapped sqrt stays ~0.198 (not double-sqrt 0.447).
    assert!((px[0][3] - 0.2).abs() < 0.002, "glare_merge(0.2, 10)={:?}", px[0]);
    assert!(
        (px[0][0] - 0.198).abs() < 0.01,
        "GameSqrtUnorm dark-bg glare must stay in sqrt space: {:?}",
        px[0]
    );
    // Pixel 1: (0.03, 0, 0) -> s=0.03, w=0.1 -> (0.0165, 0.0135, 0.0135).
    assert!((px[1][0] - 0.0165).abs() < 0.001 && (px[1][1] - 0.0135).abs() < 0.001);
    // Pixel 2: (0.5, 0, 0) -> s*10/3 >= 1 -> exact (0.5, 0, 0).
    assert!((px[2][0] - 0.5).abs() < 0.002 && px[2][1].abs() < 0.001);
    // Pixel 3: weighted sub-1.0 emissive (0.25, weight=1) -> sqrt(0.25)*1^2 = 0.5.
    assert!(
        (px[3][0] - 0.5).abs() < 0.005,
        "GameSqrtUnorm bloom_tap must extract weighted sub-1.0 emissives: {:?}",
        px[3]
    );
    // Pixel 4: weighted matte diffuse (0.25, weight=0) -> exact 0.0 (no milky fog).
    assert!(
        px[4][0].abs() < 1e-4 && px[4][1].abs() < 1e-4 && px[4][2].abs() < 1e-4,
        "Matte diffuse surface (weight=0) must produce zero bloom: {:?}",
        px[4]
    );
    // Pixel 5: unweighted dim blue backdrop ((0.04,0.08,0.15), delta=0) -> exact 0.0.
    assert!(
        px[5][0].abs() < 1e-4 && px[5][1].abs() < 1e-4 && px[5][2].abs() < 1e-4,
        "Unweighted dim background (peak<1, delta=0) must produce zero bloom: {:?}",
        px[5]
    );
    Ok(())
}
