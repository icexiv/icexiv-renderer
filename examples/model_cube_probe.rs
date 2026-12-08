//! Reproduce the offline crystal controls using the audit's standalone item manifests and CAS.
//! Optionally append game directory, logical LVB path, weather owner ID and game seconds
//! to run the same crystal controls under sampled world lighting. An optional
//! model scale and `--no-fog` switch reproduce the distant fog control.
use anyhow::{Context, Result, ensure};
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::standalone::StandaloneSpec;
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, path::PathBuf, sync::mpsc};
use wgpu as w;

#[derive(serde::Deserialize)]
struct Manifest {
    files: HashMap<String, String>,
    standalone: StandaloneSpec,
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let manifest = args
        .next()
        .context("expected item manifest, CAS directory and output directory")?;
    let desc: Manifest = serde_json::from_slice(&fs::read(manifest)?)?;
    let root = args.next().context("missing CAS directory")?;
    let out = args.next().context("missing output directory")?;
    let mut weather = if let Some(game) = args.next() {
        let layout = args.next().context("missing LVB path")?;
        let weather_id = args.next().context("missing weather owner ID")?;
        let seconds = args.next().context("missing game seconds")?;
        let env = icexiv_renderer::scene::world_environment::WorldEnvironment::from_lvb(
            &mut SqPackResource::from_existing(game),
            layout.to_str().context("invalid LVB path")?,
            0,
            0,
            weather_id.to_string_lossy().parse()?,
        )?;
        Some(env.sample(seconds.to_string_lossy().parse()?)?)
    } else {
        None
    };
    // Distance control for fog: camera framing follows the scaled bounds.
    let scale: f32 = args
        .next()
        .map(|s| s.to_string_lossy().parse())
        .transpose()?
        .unwrap_or(1.);
    ensure!(scale.is_finite() && scale > 0., "invalid model scale");
    if let Some(flag) = args.next() {
        ensure!(flag.as_os_str() == "--no-fog", "expected --no-fog");
        weather
            .as_mut()
            .context("missing weather for fog control")?
            .height_fog = None;
    }
    fs::create_dir_all(&out)?;
    let mut files = HashMap::new();
    for (path, hash) in desc.files {
        ensure!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid CAS hash for {path}"
        );
        files.insert(path, fs::read(root.join(&hash[..2]).join(&hash[2..]))?);
    }
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    eprintln!("{:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    const S: u32 = 512;
    let size = w::Extent3d {
        width: S,
        height: S,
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
    let view = texture.create_view(&Default::default());
    let mut source = icexiv_renderer::assets::MemoryResource::new(files);
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    for enabled in [false, true] {
        let mut bundle = desc.standalone.load(&mut source, None)?;
        for model in std::iter::once(&mut bundle.model)
            .chain(bundle.sub_pieces.iter_mut().map(|p| &mut p.model))
        {
            for m in &mut model.materials {
                let Some(tex) = m.environment_texture.and_then(|i| model.textures.get(i)) else {
                    continue;
                };
                let Some(base) = tex.cube_mips.first() else {
                    continue;
                };
                if !enabled {
                    m.crystal_env_blend = 0.0;
                    continue;
                }
                let meshes: Vec<_> = model
                    .meshes
                    .iter()
                    .filter(|x| x.material_slot == m.slot)
                    .map(|x| (&x.path, x.indices.len()))
                    .collect();
                let faces: Vec<_> = base
                    .chunks_exact(usize::from(tex.width).pow(2) * 4)
                    .map(|face| format!("{:x}", Sha256::digest(face)))
                    .collect();
                println!(
                    "{}",
                    serde_json::json!({
                        "material": m.path, "cube": tex.path, "weight": m.crystal_env_blend,
                        "side": tex.width, "meshIndices": meshes, "faceSha256": faces,
                        "levelBytes": tex.cube_mips.iter().map(Vec::len).collect::<Vec<_>>(),
                    })
                );
            }
        }
        let mut scene = Scene::new();
        scene.set_weather(weather);
        let mut assets = Assets::new();
        scene.spawn(
            &mut assets,
            EntitySpec {
                transform: glam::Mat4::from_scale(glam::Vec3::splat(scale)),
                ..Default::default()
            },
            bundle,
        )?;
        for (i, (yaw, pitch)) in [(0.65, 0.35), (-0.9, 0.12)].into_iter().enumerate() {
            let frame = RenderFrame {
                viewport: [S; 2],
                camera: Camera {
                    yaw,
                    pitch,
                    zoom: 3.2,
                    ..Default::default()
                },
                ..Default::default()
            };
            renderer.step_and_render(&view, &mut scene, &assets, frame, 0.0)?;
            let pixels = read_pixels(&device, &queue, &texture, size)?;
            let mode = if enabled { "on" } else { "off" };
            save(&out.join(format!("{i}-{mode}.png")), S, &pixels)?;
        }
    }
    Ok(())
}
fn read_pixels(
    device: &w::Device,
    queue: &w::Queue,
    texture: &w::Texture,
    size: w::Extent3d,
) -> Result<Vec<u8>> {
    let buffer = device.create_buffer(&w::BufferDescriptor {
        label: None,
        size: u64::from(4 * size.width * size.height),
        usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        texture.as_image_copy(),
        w::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: w::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * size.width),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
    let submission = queue.submit([enc.finish()]);
    let (tx, rx) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(w::MapMode::Read, move |v| tx.send(v).unwrap());
    device.poll(w::PollType::Wait {
        submission_index: Some(submission),
        timeout: None,
    })?;
    rx.recv()??;
    Ok(buffer.slice(..).get_mapped_range().to_vec())
}

fn save(path: &std::path::Path, side: u32, pixels: &[u8]) -> Result<()> {
    let mut png = png::Encoder::new(fs::File::create(path)?, side, side);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(pixels)?;
    Ok(())
}
