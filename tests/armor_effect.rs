//! Optional real-data GPU acceptance for equipment-owned resident VFX.
//! Set XIV_GAME_DIR to the client directory and run with --ignored.
use anyhow::{Context, Result, ensure};
use icexiv_renderer::assets::chara::assemble::CharacterCustomize;
use icexiv_renderer::assets::loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece};
use icexiv_renderer::assets::SqPackResource;
use icexiv_renderer::prelude::{Assets, EntitySpec, RenderFrame, Renderer, Scene};
use icexiv_renderer::scene::actor::ActorAssets;
use std::path::PathBuf;

#[test]
#[ignore = "needs XIV_GAME_DIR and a GPU adapter"]
fn armor_resident_effect_is_visible() -> Result<()> {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run)?
        .join()
        .expect("armor effect acceptance thread panicked")
}

fn run() -> Result<()> {
    let dir = std::env::var("XIV_GAME_DIR")?;
    let out = std::env::var_os("ARMOR_FIXTURE_OUT").map(PathBuf::from);
    if let Some(out) = &out {
        std::fs::create_dir_all(out)?;
    }
    let mut source = SqPackResource::from_existing(&dir);
    // Datamining-cn CharaMakeType default for 人族/女性. The minimal struct
    // above selects the e0001 body fallback, which this client does not ship.
    let customize = CharacterCustomize::from_bytes(&[
        1, 1, 1, 50, 1, 0, 6, 0, 1, 37, 54, 0, 0, 2, 0, 0, 0, 0, 0, 0, 44, 50, 0, 50, 0, 0,
    ])
    .map_err(anyhow::Error::msg)?;
    // 37877 Cleansing Chestguard of Fending: e0806 subset 1 part 1, vfx 2.
    let req = DressedCharacterLoadRequest::new(customize, "actor").with_equipment(vec![
        DressedEquipmentPiece {
            item_id: 37877,
            item_name: "Cleansing Chestguard of Fending".into(),
            model_main: 66342,
            model_sub: 0,
            equip_slot_category: 4,
            stain_ids: [0; 2],
        },
    ]);
    let actor = ActorAssets::load(&mut source, &req)?;
    let mounts = actor.vfx_mounts();
    let attachment = mounts
        .attachments
        .iter()
        .find(|attachment| attachment.model_path.contains("e0806"))
        .context("equipment VFX was not mounted on the actor")?;
    ensure!(
        attachment
            .data
            .bind_points
            .iter()
            .any(|point| point.id == 28 && point.parent_bone.as_deref() == Some("j_sebo_c")),
        "equipment EID bind point 28 was not resolved"
    );

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: icexiv_renderer::render::Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    const SIDE: u32 = 256;
    let size = wgpu::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        format,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let actor = scene.add_actor(&mut assets, EntitySpec::default(), actor)?;
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    let frame = RenderFrame {
        viewport: [SIDE; 2],
        camera: icexiv_renderer::render::Camera { zoom: 2.2, ..Default::default() },
        ..Default::default()
    };

    let pixels = || -> Result<Vec<u8>> {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(SIDE * SIDE * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * SIDE),
                    rows_per_image: Some(SIDE),
                },
            },
            size,
        );
        let index = queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        device.poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })?;
        rx.recv()??;
        Ok(buffer.slice(..).get_mapped_range().to_vec())
    };
    scene.step_ticks(&assets, 48)?;
    renderer.render(&view, &scene, &assets, frame)?;
    let with_effect = pixels()?;
    scene.set_resident_enabled(actor, false)?;
    renderer.render(&view, &scene, &assets, frame)?;
    let without_effect = pixels()?;
    let changed = with_effect
        .chunks_exact(4)
        .zip(without_effect.chunks_exact(4))
        .filter(|(a, b)| a[..3] != b[..3])
        .count();
    ensure!(changed > 8, "equipment resident effect was not visible");
    if let Some(out) = out {
        save(&out.join("with-effect.png"), &with_effect)?;
        save(&out.join("without-effect.png"), &without_effect)?;
    }
    Ok(())
}

fn save(path: &std::path::Path, pixels: &[u8]) -> Result<()> {
    let mut png = png::Encoder::new(std::fs::File::create(path)?, 256, 256);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(pixels)?;
    Ok(())
}
