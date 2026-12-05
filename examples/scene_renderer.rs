//! Load a weapon and its resident effects from SqPack and render them offscreen.
//!
//! Usage:
//!   cargo run --no-default-features --example scene_renderer -- /path/to/FFXIV 5004 8 4

use std::env;

use icexiv_renderer::scene::prop::PropAssets;
use icexiv_renderer::prelude::*;

fn pack_model_id(model: u16, body: u16, variant: u16) -> u64 {
    u64::from(model) | (u64::from(body) << 16) | (u64::from(variant) << 32)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let game_dir = args
        .next()
        .expect("usage: scene_renderer <game-dir> [model_id] [body_id] [variant_id]");
    let model_id = args.next().and_then(|s| s.parse().ok()).unwrap_or(5004);
    let body_id = args.next().and_then(|s| s.parse().ok()).unwrap_or(8);
    let variant_id = args.next().and_then(|s| s.parse().ok()).unwrap_or(4);

    let mut resource = SqPackResource::from_existing(game_dir);
    let weapon = PropAssets::load(&mut resource, pack_model_id(model_id, body_id, variant_id), true)?;
    let mut assets = Assets::new();
    let mut scene = Scene::new();
    let owner = scene.add_weapon(&mut assets, EntitySpec {
        name: Some("weapon".into()), ..Default::default()
    }, weapon)?;
    println!("Resident effects: {}", scene.resident_mounts(owner).map_or(0, |m| m.attachments.len()));

    // Create a long-lived GPU Renderer and render a frame using schema-driven settings.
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

    let frame = RenderFrame { viewport: [512; 2], ..Default::default() };
    renderer.step_and_render(&view, &mut scene, &assets, frame, 1. / 60.)?;
    renderer.set_setting("msaa", RenderSettingValue::Int(1))?;
    renderer.render(&view, &scene, &assets, frame)?;

    println!("Renderer stats: {:?}", renderer.stats());
    Ok(())
}
