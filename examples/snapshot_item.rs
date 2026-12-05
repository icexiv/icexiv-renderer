//! Offline acceptance for non-weapon resident effects.
//! Args: export JSON, CAS directory, PNG output directory, optional yaw/pitch.
use anyhow::Result;
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::standalone::StandaloneSpec;
use std::{collections::HashMap, fs, path::PathBuf, sync::mpsc};
use wgpu as w;

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let desc: serde_json::Value = serde_json::from_slice(&fs::read(args.next().unwrap())?)?;
    let root = args.next().unwrap();
    let out = args.next().unwrap();
    let angle = |arg: Option<PathBuf>, default: f32| -> Result<f32> {
        Ok(match arg {
            Some(value) => value.to_string_lossy().parse()?,
            None => default,
        })
    };
    let yaw = angle(args.next(), 0.65)?;
    let pitch = angle(args.next(), 0.35)?;
    fs::create_dir_all(&out)?;
    let mut files = HashMap::new();
    for (path, h) in desc["files"].as_object().unwrap() {
        let h = h.as_str().unwrap();
        files.insert(path.clone(), fs::read(root.join(&h[..2]).join(&h[2..]))?);
    }
    let spec: StandaloneSpec = serde_json::from_value(desc["standalone"].clone())?;
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: icexiv_renderer::render::Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    const S: u32 = 256;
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
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let bundle = spec.load(&mut source, None)?;
    let owner = scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    let mut frame = RenderFrame {
        viewport: [S; 2],
        camera: Camera { yaw, pitch, zoom: 3.2, ..Default::default() },
        ..Default::default()
    };
    eprintln!("resident mounts: {}", scene.resident_mounts(owner).map_or(0, |m| m.attachments.len()));
    let mut contributions = Vec::new();
    for tick in -1..=240 {
        let delta = if tick <= 0 { 0. } else { 1. / 60. };
        let enabled = tick >= 0;
        frame.options.vfx_enabled = enabled;
        renderer.step_and_render(&view, &mut scene, &assets, frame, delta)?;
        if tick < 0 {
            continue;
        }
        let pixels = read_pixels(&device, &queue, &texture, size)?;
        let capture = matches!(tick, 48 | 240);
        if capture {
            save(&out.join(format!("frame-{tick}.png")), S, &pixels)?;
            let reference = {
                frame.options.vfx_enabled = false;
                renderer.render(&view, &scene, &assets, frame)?;
                let p = read_pixels(&device, &queue, &texture, size)?;
                frame.options.vfx_enabled = true;
                renderer.render(&view, &scene, &assets, frame)?;
                p
            };
            let changed = pixels
                .chunks_exact(4)
                .zip(reference.chunks_exact(4))
                .filter(|(a, b)| a[..3] != b[..3])
                .count();
            println!("tick {tick}: {changed} pixels differ with resident effects");
            contributions.push((tick, changed));
        }
        for warning in scene.diagnostics() {
            eprintln!("tick {tick}: {}", warning.message);
        }
    }
    if contributions.iter().all(|(_, changed)| *changed == 0) {
        anyhow::bail!("mounted effect not visible");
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
