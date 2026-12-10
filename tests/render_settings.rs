#![cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]

use anyhow::{Result, ensure};
use icexiv_renderer::{assets::SqPackResource, prelude::*, scene::standalone::StandaloneSpec};
use wgpu as w;
#[path = "../examples/support/snapshot_pixels.rs"]
mod pixels;

#[test]
fn retail_runtime_msaa_resolves_edges_and_lod_changes_submissions() -> Result<()> {
    icexiv_renderer::render::test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let game = std::env::var("XIV_GAME_DIR")?;
    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::VULKAN,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    eprintln!("settings adapter {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    let size = w::Extent3d {
        width: 512,
        height: 512,
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&w::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target = texture.create_view(&Default::default());
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    renderer.capture_surface_draws(true);
    let spec = StandaloneSpec::Equipment {
        model_main: "131744".into(),
        model_sub: None,
        equip_slot_category: 4,
        race_id: 101,
        stain_ids: [0, 0],
        item_id: 30690,
    };
    let bundle = spec.load(&mut SqPackResource::from_existing(game), None)?;
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
    let mut frames = Vec::new();
    for (msaa, lod) in [(1, 0), (4, 0), (4, 1), (4, 2)] {
        renderer.set_setting("msaa", RenderSettingValue::Int(msaa))?;
        renderer.set_setting("modelLod", RenderSettingValue::Int(lod))?;
        renderer.render(
            &target,
            &scene,
            &assets,
            RenderFrame {
                options: ModelRenderOptions {
                    background_color: Some([0.; 4]),
                    ..Default::default()
                },
                viewport: [512; 2],
                camera: Camera {
                    yaw: 0.65,
                    pitch: 0.2,
                    zoom: 2.9,
                    ..Default::default()
                },
                ..Default::default()
            },
        )?;
        let draws = renderer.context().surface_draws();
        assert_eq!(draws.len(), 3);
        assert!(draws.iter().all(|d| i64::from(d.lod) == lod));
        assert_eq!(
            draws.iter().map(|d| d.indices.len()).sum::<usize>(),
            [4938, 2523, 1188][lod as usize]
        );
        let frame = pixels::read_pixels(&device, &queue, &texture, size)?;
        ensure!(frame.chunks_exact(4).filter(|p| *p != &frame[..4]).count() > 5000);
        if let Ok(dir) = std::env::var("XIV_PARITY_FRAMES") {
            pixels::save(
                &std::path::Path::new(&dir).join(format!("msaa{msaa}-lod{lod}.png")),
                512,
                &frame,
            )?;
        }
        frames.push(frame);
    }
    for pair in frames.windows(2) {
        assert!(
            pair[0]
                .chunks_exact(4)
                .zip(pair[1].chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
                > 500
        );
    }
    // A background sample adjacent to the 1x silhouette acquires coverage in the resolved image.
    let alpha = |frame: usize, pixel: usize| frames[frame][pixel * 4 + 3];
    assert!(frames[0].chunks_exact(4).all(|p| matches!(p[3], 0 | 255)));
    let gained = (513..512 * 511 - 1)
        .filter(|&i| {
            i % 512 != 0
                && i % 512 != 511
                && alpha(0, i) == 0
                && (1..255).contains(&alpha(1, i))
                && [i - 1, i + 1, i - 512, i + 512]
                    .iter()
                    .any(|&j| alpha(0, j) == 255)
        })
        .count();
    eprintln!("resolved silhouette pixels {gained}");
    assert!(gained > 30);
    Ok(())
}
