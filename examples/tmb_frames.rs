//! Capture isolated visual command frames from decoded retail manifests.
use anyhow::{Result, ensure};
use icexiv_renderer::assets::storage::resource::SqPackResource;
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::{standalone::StandaloneSpec, timeline::ActionPlayer};
use std::{fs, path::PathBuf, sync::mpsc};
use wgpu as w;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    ensure!(
        args.len() == 3,
        "usage: tmb_frames MANIFEST_DIRECTORY OUTPUT_DIRECTORY"
    );
    let src = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    fs::create_dir_all(&out)?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let load_commands = |code: &str| -> Result<_> {
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(src.join(format!("{code}.json")))?)?;
        let preview = serde_json::from_value(serde_json::json!({
            "units_per_second":30,"bindings":[],"visualCommands":manifest["visualCommands"]
        }))?;
        ActionPlayer::load(vec![], preview, |_| unreachable!())
    };
    let (killshot, _) = load_commands("C031")?;
    for (frame, expected) in [(0, None), (1, Some(0.)), (16, Some(0.5)), (0, None)] {
        let mut events = Vec::new();
        killshot.visit_weapon_animations(frame as f64 / 30., |event| {
            events.push((event.target, event.animation, event.local_seconds))
        });
        ensure!(
            events
                == expected
                    .map(|age| (0, 17, age))
                    .into_iter()
                    .collect::<Vec<_>>(),
            "unexpected KillShot child animation at frame {frame}"
        );
    }
    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::VULKAN,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    println!("{:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    const S: u32 = 384;
    let size = w::Extent3d {
        width: S,
        height: S,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&w::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    for (code, id, frames) in [
        ("C094", 237, [15, 19, 22]),
        ("C093", 237, [41, 46, 57]),
        ("C117", 49, [2, 12, 22]),
        ("C177", 49, [0, 11, 21]),
        ("C202", 899, [24, 25, 52]),
    ] {
        let spec: StandaloneSpec =
            serde_json::from_value(serde_json::json!({"kind":"chara","modelId":id,"baseId":1}))?;
        let bundle = if matches!(code, "C093" | "C177") {
            use icexiv_renderer::assets::{
                chara::assemble::CharacterCustomize, loaders::DressedCharacterLoadRequest,
            };
            let customize = CharacterCustomize {
                race: 1,
                gender: 0,
                age: 1,
                height: 50,
                tribe: 1,
                head: 1,
                hair: 1,
                ..Default::default()
            };
            icexiv_renderer::scene::actor::ActorAssets::load(
                &mut game,
                &DressedCharacterLoadRequest::new(customize, "c0101"),
            )?
            .into()
        } else {
            spec.load(&mut game, None)?
        };
        println!(
            "{code} {:?}",
            bundle
                .model
                .meshes
                .iter()
                .flat_map(|m| m.submesh.as_ref())
                .flat_map(|s| &s.attribute_names)
                .collect::<std::collections::BTreeSet<_>>()
        );
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let owner = scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        let (p, draw) = load_commands(code)?;
        scene.play_action(owner, p, draw)?;
        let mut initial = None;
        let mut previous: Option<Vec<u8>> = None;
        for (i, frame) in frames.into_iter().chain([frames[0]]).enumerate() {
            scene.seek_action(&assets, owner, frame as f64 / 30.)?;
            let options = ModelRenderOptions {
                vfx_enabled: false,
                ..Default::default()
            };
            let cam = Camera {
                yaw: 1.3,
                pitch: 0.15,
                zoom: if code == "C177" { 3.7 } else { 2.8 },
                ..Default::default()
            };
            renderer.render(
                &view,
                &scene,
                &assets,
                RenderFrame {
                    viewport: [S; 2],
                    camera: cam,
                    options,
                },
            )?;
            let pixels = read_pixels(&device, &queue, &tex, size)?;
            if i == frames.len() {
                ensure!(initial.as_ref() == Some(&pixels), "{code} rewind differs");
                continue;
            }
            if let Some(prior) = &previous {
                let changed = prior
                    .chunks_exact(4)
                    .zip(pixels.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count();
                ensure!(changed > 0, "{code} frame {frame} did not change");
                println!("{code} frame {frame}: {changed} changed pixels");
            } else {
                initial = Some(pixels.clone());
            }
            save(&out.join(format!("{code}-{frame}.png")), S, &pixels)?;
            previous = Some(pixels);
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
