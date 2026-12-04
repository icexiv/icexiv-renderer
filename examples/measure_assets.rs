//! Measure per-item CPU texture estimates and actual uploaded geometry bytes.
//!
//! Usage:
//!   cargo run --example measure_assets -- /path/to/game \
//!     100:201:1:1 2064:901:2:1 51778:5004:8:1

use anyhow::Result;
use icexiv_renderer::{
    assets::{
        WeaponModelData, WeaponModelLoadRequest, load_weapon_model_from_resource_request,
        resource::SqPackResource,
    },
    render::{ModelRenderContext, RenderFrame, Renderer, RendererOptions},
    scene::{EntitySpec, Scene},
};

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let game = args.next().expect("game directory");
    let specs = args.collect::<Vec<_>>();
    if specs.is_empty() {
        anyhow::bail!("provide at least one item_id:model:body:variant");
    }

    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("asset measurement target"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let target_view = target.create_view(&Default::default());
    let mut renderer = Renderer::new(device, queue, format, RendererOptions::default())?;
    let mut source = SqPackResource::from_existing(game);
    let mut assets = icexiv_renderer::assets::Assets::default();

    println!(
        "item_id,model,meshes,vertices,indices,textures,geometry_bytes,texture_estimate_bytes,renderer_estimated_bytes"
    );
    for spec in specs {
        let fields = spec.split(':').collect::<Vec<_>>();
        anyhow::ensure!(fields.len() == 4, "invalid item spec: {spec}");
        let item_id = fields[0].parse::<u32>()?;
        let model_id = fields[1].parse::<u16>()?;
        let body_id = fields[2].parse::<u16>()?;
        let variant_id = fields[3].parse::<u16>()?;
        let model = load_weapon_model_from_resource_request(
            &mut source,
            &WeaponModelLoadRequest {
                item_id,
                item_name: String::new(),
                model_main: (u64::from(variant_id) << 32)
                    | (u64::from(body_id) << 16)
                    | u64::from(model_id),
                model_sub: 0,
                stain_ids: [0; 2],
            },
        )?;
        let model_path = model
            .loaded_paths
            .iter()
            .find(|path| path.ends_with(".mdl"))
            .cloned()
            .unwrap_or_default();
        let meshes = model.meshes.len();
        let vertices = model
            .meshes
            .iter()
            .map(|mesh| mesh.vertices.len())
            .sum::<usize>();
        let indices = model
            .meshes
            .iter()
            .map(|mesh| mesh.indices.len())
            .sum::<usize>();
        let textures = model.textures.len();
        let texture_bytes = estimate_texture_bytes(&model);
        let model_asset = assets.insert_model(model);
        let mut scene = Scene::new();
        scene.add_entity(EntitySpec {
            model: model_asset,
            ..Default::default()
        })?;
        let before = renderer.stats();
        renderer.render(
            &target_view,
            &scene,
            &assets,
            RenderFrame {
                viewport: [64, 64],
                ..Default::default()
            },
        )?;
        let after = renderer.stats();
        let renderer_bytes = after.uploaded_bytes.saturating_sub(before.uploaded_bytes);
        let geometry_bytes = renderer_bytes.saturating_sub(texture_bytes);
        println!(
            "{item_id},{model_path},{meshes},{vertices},{indices},{textures},{geometry_bytes},{texture_bytes},{renderer_bytes}"
        );
    }
    Ok(())
}

fn estimate_texture_bytes(model: &WeaponModelData) -> u64 {
    model
        .textures
        .iter()
        .map(|texture| {
            let layers = u64::from(texture.array_size.max(1));
            if let Some(bc) = &texture.bc {
                return bc.mips.iter().map(|mip| mip.data.len() as u64).sum::<u64>() * layers;
            }
            let base = u64::from(texture.width)
                * u64::from(texture.height)
                * layers
                * if texture.rgba_f32.is_some() { 16 } else { 4 };
            base + base / 3
        })
        .sum()
}
