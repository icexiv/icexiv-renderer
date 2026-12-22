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
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut ctx = ModelRenderContext::new_with_msaa(device.clone(), queue.clone(), format, 1);
    let output = gpu::create_target_texture(&device, W, H, format);
    let view = output.create_view(&Default::default());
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
    for (name, entry, background_color) in [
        ("gray", "gray", None),
        ("transparent", "bright", Some([0.; 4])),
        ("solid", "bright", Some([0.08, 0.18, 0.32, 1.])),
    ] {
        let options = ModelRenderOptions {
            background_color,
            bloom: entry == "bright",
            ..Default::default()
        };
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
        let pipeline = create_post_pipeline(&device, &shader, &layout, name, entry, POST_FORMAT);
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
            Some(&ctx.pipelines.compose_pipelines[&format].gpu),
            None,
        );
        queue.submit([encoder.raw.finish()]);
        let rgba = gpu::read_texture_rgba(&ctx, &output, W, H)?;
        let pixel = |x: usize| &rgba[4 * (64 * W as usize + x)..][..4];
        if entry == "gray" {
            for (i, v) in steps.iter().enumerate() {
                let p = pixel(i * 32 + 16);
                assert!(p[0] == p[1] && p[1] == p[2] && p[3] == 255);
                eprintln!("GRAY {v} {p:?}");
            }
            assert!(pixel(16)[0] < pixel(208)[0] && pixel(208)[0] < pixel(496)[0]);
        } else {
            eprintln!(
                "CARD {name} {:?} {:?} {:?}",
                pixel(0),
                pixel(128),
                pixel(256)
            );
            assert_eq!(pixel(0)[3], if name == "solid" { 255 } else { 0 });
            assert!(pixel(256)[0] > pixel(128)[0]);
        }
        if let Some(dir) = std::env::var_os("ICEXIV_CARD_DIR") {
            let path = std::path::Path::new(&dir).join(format!("{name}.png"));
            let mut png = png::Encoder::new(std::fs::File::create(path)?, W, H);
            png.set_color(png::ColorType::Rgba);
            png.set_depth(png::BitDepth::Eight);
            png.write_header()?.write_image_data(&rgba)?;
        }
    }
    Ok(())
}
