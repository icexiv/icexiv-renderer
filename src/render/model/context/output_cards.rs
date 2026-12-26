//! Feed known linear HDR values directly to the production blur/compose chain.
use super::*;
use crate::render::test_support as gpu;

#[test]
fn linear_and_translucent_output_cards() -> anyhow::Result<()> {
    gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    const W: u32 = 512;
    const H: u32 = 128;
    eprintln!("ADAPTER {:?}", adapter.get_info());
    let depth = gpu::create_depth_texture(&device, W, H, 1).create_view(&Default::default());
    let steps = [
        0., 0.01, 0.025, 0.05, 0.1, 0.15, 0.18, 0.2, 0.25, 0.3, 0.4, 0.5, 0.6, 0.75, 0.9, 1.,
    ];
    let source = format!(
        r#"
        @vertex fn vs_main(@builtin(vertex_index) i:u32) -> @builtin(position) vec4f {{
            return vec4f(array(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[i],0,1);
        }}
        @fragment fn gray(@builtin(position) p:vec4f) -> @location(0) vec4f {{
            let levels=array<f32,16>({values});
            return vec4f(vec3f(levels[u32(p.x)/32u]),1);
        }}
        @fragment fn bright(@builtin(position) p:vec4f) -> @location(0) vec4f {{
            let d=distance(p.xy,vec2f(256,64));
            if d<24. {{return vec4f(6,2,0.5,1);}}
            if abs(p.y-64.)<42. && p.x>80. && p.x<432. {{return vec4f(0.04,0.08,0.15,0.5);}}
            return vec4f(0);
        }}
    "#,
        values = steps.map(|v| format!("{v:?}")).join(",")
    );
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("linear cards"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout = device.create_pipeline_layout(&Default::default());
    let mut reference = Vec::<Vec<u8>>::new();
    for format in [
        wgpu::TextureFormat::Rgba8UnormSrgb,
        wgpu::TextureFormat::Rgba8Unorm,
    ] {
        let mut ctx = ModelRenderContext::new_with_msaa(device.clone(), queue.clone(), format, 1);
        let output = gpu::create_target_texture(&device, W, H, format);
        let view = output.create_view(&Default::default());
        let suffix = if format.is_srgb() { "srgb" } else { "unorm" };
        let mut draw =
            |name: &str, entry: &str, options: ModelRenderOptions| -> anyhow::Result<Vec<u8>> {
                let grade = options.color_grade_strength > 0.;
                if grade {
                    ctx.set_color_lut(Some(Arc::new(ColorLut::new(2, vec![[12, 153, 255]; 8])?)));
                }
                ctx.render_scene(
                    &[],
                    &view,
                    &depth,
                    [W, H],
                    0.,
                    0.,
                    2.,
                    [0.; 2],
                    options,
                    None,
                    &[],
                    &[],
                );
                let post = ctx.targets.post_process.as_ref().unwrap();
                let mut encoder = FrameEncoder {
                    raw: device.create_command_encoder(&Default::default()),
                    stats: Default::default(),
                    cache: Default::default(),
                };
                let target = FrameTarget {
                    post,
                    depth: &depth,
                    output: &view,
                    clear: wgpu::Color::TRANSPARENT,
                };
                let pipeline =
                    create_post_pipeline(&device, &shader, &layout, name, entry, POST_FORMAT);
                {
                    let mut pass = target.post_process_write(
                        &mut encoder,
                        name,
                        &post.scene_view,
                        wgpu::Color::TRANSPARENT,
                    );
                    pass.set_pipeline(&pipeline.gpu);
                    pass.draw(0..3, 0..1);
                }
                target.finish_post(
                    &mut encoder,
                    ctx.pipelines.blur_pipeline.as_ref().map(|p| &p.gpu),
                    ctx.pipelines.compose_pipelines.get(&format).map(|p| &p.gpu),
                    ctx.targets
                        .grade
                        .as_ref()
                        .filter(|_| grade)
                        .map(|g| (g, &ctx.pipelines.grade_pipelines, format)),
                );
                queue.submit([encoder.raw.finish()]);
                let rgba = gpu::read_texture_rgba(&ctx, &output, W, H)?;
                if let Some(dir) = std::env::var_os("ICEXIV_CARD_DIR") {
                    let path = std::path::Path::new(&dir).join(format!("{name}_{suffix}"));
                    let mut png =
                        png::Encoder::new(std::fs::File::create(path.with_extension("png"))?, W, H);
                    png.set_color(png::ColorType::Rgba);
                    png.set_depth(png::BitDepth::Eight);
                    png.write_header()?.write_image_data(&rgba)?;
                    std::fs::write(path.with_extension("rgba"), &rgba)?;
                }
                Ok(rgba)
            };
        let pixel = |rgba: &[u8], x: usize| -> [u8; 4] {
            rgba[4 * (64 * W as usize + x)..][..4].try_into().unwrap()
        };
        let legacy = ModelRenderOptions {
            bloom: false,
            ..Default::default()
        };
        let game = ModelRenderOptions {
            output_color_mode: OutputColorMode::GameSqrtUnorm,
            ..legacy
        };
        for (j, (name, options)) in [
            ("legacy", legacy),
            ("g50", game),
            (
                "g60",
                ModelRenderOptions {
                    gamma_slider: 60,
                    ..game
                },
            ),
            (
                "g0",
                ModelRenderOptions {
                    gamma_slider: 0,
                    ..game
                },
            ),
            (
                "g100",
                ModelRenderOptions {
                    gamma_slider: 100,
                    ..game
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let rgba = draw(&format!("gray_{name}"), "gray", options)?;
            for (i, v) in steps.iter().enumerate() {
                let p = pixel(&rgba, i * 32 + 16);
                assert!(p[0] == p[1] && p[1] == p[2] && p[3] == 255);
                eprintln!("GRAY {suffix} {name} {v} {}", p[0]);
                if j > 0 {
                    let x = half::f16::from_f32(*v).to_f32();
                    let linear = 1. - (1. - x / 4.).powi(4);
                    let expected = 255. * linear.sqrt().powf([0., 1., 0.96, 1.2, 0.8][j]);
                    assert!(
                        (p[0] as f32 - expected).abs() <= 1.,
                        "{v} {p:?} vs {expected}"
                    );
                }
            }
            if j < 2 {
                assert_eq!(pixel(&rgba, 208)[0], if j == 0 { 102 } else { 105 });
            }
            if format.is_srgb() {
                reference.push(rgba);
            } else {
                let max = reference[j]
                    .iter()
                    .zip(&rgba)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap();
                eprintln!("TARGET {name} {max}");
                assert!(max <= 1);
            }
        }
        let lut = draw(
            "lut50",
            "gray",
            ModelRenderOptions {
                color_grade_strength: 1.,
                ..game
            },
        )?;
        for x in [16, 208, 496] {
            assert!(
                pixel(&lut, x)
                    .iter()
                    .zip([12, 153, 255, 255])
                    .all(|(a, b)| a.abs_diff(b) <= 1)
            );
        }
        for (name, base) in [("legacy", legacy), ("game", game)] {
            let transparent = ModelRenderOptions {
                bloom: true,
                background_color: Some([0.; 4]),
                ..base
            };
            let png = draw(
                &format!("{name}_transparent"),
                "bright",
                ModelRenderOptions {
                    straight_alpha: true,
                    ..transparent
                },
            )?;
            let canvas = draw(&format!("{name}_canvas"), "bright", transparent)?;
            let solid = draw(
                &format!("{name}_solid"),
                "bright",
                ModelRenderOptions {
                    background_color: Some([0.08, 0.18, 0.32, 1.]),
                    ..transparent
                },
            )?;
            for (kind, img) in [("png", &png), ("canvas", &canvas), ("solid", &solid)] {
                eprintln!(
                    "CARD {suffix} {name} {kind} {:?} {:?} {:?}",
                    pixel(img, 0),
                    pixel(img, 128),
                    pixel(img, 256)
                );
                assert_eq!(pixel(img, 0)[3], if kind == "solid" { 255 } else { 0 });
                assert!(pixel(img, 256)[0] > pixel(img, 128)[0]);
            }
            if name == "game" {
                for weight in [0.5, 1.] {
                    for (kind, reference, bg) in [
                        ("png", &png, [0.; 4]),
                        ("solid", &solid, [0.08, 0.18, 0.32, 1.]),
                    ] {
                        let focus = draw(
                            &format!("focus_{}_{}", (weight * 100.) as u32, kind),
                            "bright",
                            ModelRenderOptions {
                                straight_alpha: true,
                                soft_focus_weight: weight,
                                background_color: Some(bg),
                                ..transparent
                            },
                        )?;
                        eprintln!(
                            "FOCUS {suffix} {weight} {kind} {:?} {:?} {:?}",
                            pixel(&focus, 0),
                            pixel(&focus, 128),
                            pixel(&focus, 256)
                        );
                        assert!(
                            reference
                                .chunks_exact(4)
                                .zip(focus.chunks_exact(4))
                                .all(|(a, b)| a[3] == b[3])
                        );
                        assert!(pixel(&focus, 128)[1] < pixel(reference, 128)[1]);
                    }
                }
                let bg = pixel(&solid, 0);
                let mut max = [0i32; 2];
                for ((a, b), c) in png
                    .chunks_exact(4)
                    .zip(canvas.chunks_exact(4))
                    .zip(solid.chunks_exact(4))
                {
                    assert_eq!(a[3], b[3]);
                    assert_eq!(c[3], 255);
                    let alpha = a[3] as f32 / 255.;
                    for i in 0..3 {
                        assert!(b[i] <= b[3].saturating_add(1));
                        max[0] =
                            max[0].max((a[i] as f32 * alpha - b[i] as f32).abs().round() as i32);
                        max[1] = max[1].max(
                            (b[i] as f32 + bg[i] as f32 * (1. - alpha) - c[i] as f32)
                                .abs()
                                .round() as i32,
                        );
                    }
                }
                eprintln!("COMPOSITE {suffix} {max:?}");
                assert!(max.into_iter().all(|v| v <= 2));
            }
        }
    }
    Ok(())
}
