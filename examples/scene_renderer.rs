//! Native example using only `icexiv_renderer::prelude::*` (`Assets` + `Scene` + `Renderer`).
//!
//! Usage:
//!   cargo run --no-default-features --example scene_renderer -- /path/to/FFXIV 201 1 1

use std::env;

use icexiv_renderer::assets::load::load_weapon_model;
use icexiv_renderer::assets::loaders::WeaponModelLoadRequest;
use icexiv_renderer::prelude::*;

fn pack_model_id(model: u16, body: u16, variant: u16) -> u64 {
    u64::from(model) | (u64::from(body) << 16) | (u64::from(variant) << 32)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let game_dir = args
        .next()
        .expect("usage: scene_renderer <game-dir> [model_id] [body_id] [variant_id]");
    let model_id = args.next().and_then(|s| s.parse().ok()).unwrap_or(201);
    let body_id = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let variant_id = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);

    // 1. Load CPU assets through the unified AsyncResource interface (wrapping SqPackResource).
    let resource = SqPackResource::from_existing(game_dir).into_async();
    let request = WeaponModelLoadRequest {
        item_id: 0,
        item_name: format!("w{model_id:04}b{body_id:04}v{variant_id:04}"),
        model_main: pack_model_id(model_id, body_id, variant_id),
        model_sub: 0,
        stain_ids: [0, 0],
    };
    let loaded = pollster::block_on(load_weapon_model(&resource, &request))?;

    let mut assets = Assets::new();
    let (asset_id, diagnostics) = assets.insert_loaded_model(loaded);
    for event in &diagnostics {
        eprintln!("[{:?}/{:?}] {}", event.domain, event.code, event.message);
    }

    // 2. Construct and advance a renderer-independent CPU Scene.
    let mut scene = Scene::new();
    scene.add_entity(EntitySpec {
        name: Some("weapon".into()),
        model: asset_id,
        ..Default::default()
    })?;
    scene.advance(&assets, 1.0 / 60.0)?;

    // 3. Create a long-lived GPU Renderer and render a frame using schema-driven settings.
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;

    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(
        device.clone(),
        queue,
        format,
        RendererOptions {
            msaa_samples: 4,
            ..Default::default()
        },
    )?;

    println!(
        "Capabilities v{}, settings: {:?}",
        Renderer::capabilities().version,
        Renderer::capabilities()
            .settings
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>()
    );

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene_renderer_target"),
        size: wgpu::Extent3d {
            width: 512,
            height: 512,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());

    renderer.render(
        &view,
        &scene,
        &assets,
        RenderFrame {
            viewport: [512, 512],
            ..Default::default()
        },
    )?;

    // Switch MSAA at runtime through the unified settings API.
    renderer.set_setting("msaa", RenderSettingValue::Int(1))?;
    renderer.render(
        &view,
        &scene,
        &assets,
        RenderFrame {
            viewport: [512, 512],
            ..Default::default()
        },
    )?;

    println!("Renderer stats: {:?}", renderer.stats());
    Ok(())
}
