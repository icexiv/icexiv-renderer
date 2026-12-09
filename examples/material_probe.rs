//! Render one retail MDL at a fixed camera and clock for material regression comparisons.
//! Arguments: game directory, output PNG, MDL path, material variant, optional material control (see the match below), optional camera yaw in radians.
use anyhow::{Context, Result};
use icexiv_renderer::assets::model::ModelTextureKind;
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::standalone::StandaloneSpec;
use std::{fs, path::PathBuf, sync::mpsc};
use wgpu as w;

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let root = args.next().context("missing game directory")?;
    let out = args.next().context("missing output PNG")?;
    let model = args
        .next()
        .context("missing MDL path")?
        .to_string_lossy()
        .into_owned();
    let variant = args
        .next()
        .context("missing variant")?
        .to_string_lossy()
        .parse()?;
    let mut source = icexiv_renderer::assets::SqPackResource::from_existing(root);
    let spec = StandaloneSpec::Mesh {
        model,
        materials: Default::default(),
        variant,
        sklb: None,
    };
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: icexiv_renderer::render::Renderer::required_limits(adapter.limits()),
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
    eprintln!("{:?}", adapter.get_info());
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let control = args.next().unwrap_or_default();
    let control = control.to_str().context("invalid control")?;
    let mut bundle = spec.load(&mut source, None)?;
    let disable_sheen = matches!(control, "no-sheen" | "glass-control");
    let disable_sphere = matches!(control, "no-sphere" | "glass-control");
    // Keep both ColorTable rows and their layout. Unbinding a ramp would also
    // change how the base colour, metalness and roughness select their rows.
    for texture in &mut bundle.model.textures {
        let channel = match texture.kind {
            ModelTextureKind::SheenProperties if disable_sheen => 0,
            ModelTextureKind::SphereProperties if disable_sphere => 1,
            _ => continue,
        };
        for pixel in texture.rgba.chunks_exact_mut(4) {
            pixel[channel] = 0;
        }
        if let Some(pixels) = &mut texture.rgba_f32 {
            for pixel in pixels {
                pixel[channel] = 0.0;
            }
        }
    }
    if matches!(control, "tattoo-default" | "tattoo-custom") {
        bundle.options = bundle.options.with_enabled_attribute_mask(u32::MAX);
    }
    let tattoo_decal_index = if control == "tattoo-custom" {
        let size = 64u16;
        let mut rgba = vec![0u8; usize::from(size) * usize::from(size) * 4];
        for y in 0..usize::from(size) {
            for x in 0..usize::from(size) {
                let u = (x as f32 + 0.5) / f32::from(size);
                let v = (y as f32 + 0.5) / f32::from(size);
                let dx = (u - 0.5) * 2.0;
                let dy = (v - 0.5) * 2.0;
                let mask = (1.0 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0);
                let c = (mask * 255.0).round() as u8;
                let o = (y * usize::from(size) + x) * 4;
                rgba[o..o + 4].copy_from_slice(&[c, c, c, c]);
            }
        }
        let idx = bundle.model.textures.len();
        bundle.model.textures.push(icexiv_renderer::assets::model::ModelTexture {
            path: "probe://face_decal".to_string(),
            kind: ModelTextureKind::BaseColor,
            cube_mips: Vec::new(),
            texel_layout: icexiv_renderer::assets::model::ModelTextureTexelLayout::Standard,
            width: size,
            height: size,
            array_size: 1,
            array_layer_height: size,
            rgba,
            rgba_f32: None,
            bc: None,
        });
        Some(idx)
    } else {
        None
    };
    for m in &mut bundle.model.materials {
        eprintln!(
            "{:?} {:?} wind {:?} ssao {} sphere {:?}",
            m.path,
            m.shader_package_name,
            (m.vertex_movement_scale, m.vertex_movement_max_length),
            m.ssao_mask,
            m.texture_arrays.sphere_map
        );
        if control == "toon" || control == "toon-outline" {
            m.toon_bands = 3;
            m.outline_width = if control == "toon-outline" { 0.006 } else { 0. };
            m.outline_color = [0.016, 0.012, 0.024, 1.];
        }
        if control == "pbr" {
            m.toon_ramp_texture = None;
        }
        if control == "retail-outline" && m.toon_ramp_texture.is_some() {
            m.outline_width = 0.006;
        }
        if control == "vertex-mode-off" {
            m.vertex_color_emissive = false;
        }
        if let Some(bg) = &mut m.bg_surface {
            if control == "neutral-specular" {
                bg.specular = [1.; 3];
                bg.multi_specular = [1.; 3];
            }
            if matches!(control, "default-glare" | "default-glare-no-bloom") {
                bg.emissive_glare_power = 1.;
            }
        }
        if control.starts_with("skin-") && m.shader_package_name.as_deref() == Some("skin.shpk") {
            let mut colors = icexiv_renderer::assets::model::ModelMaterialCharacterColors {
                colors: Default::default(),
                decal_texture: None,
            };
            colors.colors.skin = if control.contains("dark") {
                [0.34, 0.19, 0.13, 1.0]
            } else {
                [0.90, 0.66, 0.53, 1.0]
            };
            m.character_colors = Some(colors);
        }
        if matches!(control, "stocking-light" | "stocking-dark")
            && m.shader_package_name.as_deref() == Some("characterstockings.shpk")
        {
            let mut colors = icexiv_renderer::assets::model::ModelMaterialCharacterColors {
                colors: Default::default(),
                decal_texture: None,
            };
            colors.colors.skin = if control == "stocking-dark" {
                [0.22, 0.12, 0.08, 1.0]
            } else {
                [0.92, 0.70, 0.58, 1.0]
            };
            m.character_colors = Some(colors);
        }
        if control == "tattoo-custom"
            && m.shader_package_name.as_deref() == Some("charactertattoo.shpk")
        {
            let mut colors = icexiv_renderer::assets::model::ModelMaterialCharacterColors {
                colors: Default::default(),
                decal_texture: tattoo_decal_index,
            };
            colors.colors.option = [0.06, 0.72, 0.85, 1.0];
            colors.colors.decal = [0.95, 0.18, 0.32, 0.85];
            m.character_colors = Some(colors);
        }
        if disable_sheen {
            m.sheen_rate = 0.;
        }
        if disable_sphere {
            m.sphere_map_index = -1.;
        }
        if control == "ao-off" {
            m.ssao_mask = 0.;
        }
    }
    let equipment_slots: Vec<usize> = bundle
        .model
        .meshes
        .iter()
        .filter(|m| m.path.starts_with("chara/"))
        .map(|m| m.material_slot)
        .collect();
    let entity = scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
    if matches!(control, "crest-a" | "crest-b") {
        use icexiv_renderer::assets::crest::CompanyCrest;
        let tinctures = CompanyCrest::tinctures(&mut source)?;
        let crest = if control == "crest-a" {
            CompanyCrest {
                frame_icon: 90433,
                charge_icon: 92037,
                ordinary: 9,
                field_color: tinctures[13],
                ordinary_color: tinctures[12],
                border_color: tinctures[4],
            }
        } else {
            CompanyCrest {
                frame_icon: 90401,
                charge_icon: 93554,
                ordinary: 21,
                field_color: tinctures[1],
                ordinary_color: tinctures[9],
                border_color: tinctures[3],
            }
        };
        scene.set_company_crest(
            &mut assets,
            entity,
            Some(crest.compose(&mut source)?),
            &equipment_slots,
        )?;
    }
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    let mut frame = RenderFrame {
        viewport: [S; 2],
        camera: Camera {
            yaw: args
                .next()
                .map(|v| v.to_string_lossy().parse::<f32>())
                .transpose()?
                .unwrap_or(0.55),
            pitch: 0.18,
            zoom: 2.7,
            ..Default::default()
        },
        ..Default::default()
    };
    match control {
        "pbr" | "retail-outline" | "toon" | "toon-outline" | "crest-a" | "crest-b" => {}
        "skin-light-front" | "skin-dark-front" => {}
        "skin-light-back" | "skin-dark-back" => frame.options.light_yaw = 2.8,
        "stream" | "stream-later" => frame.camera.pitch = 0.78,
        "wind" => frame.options.material_wind = [0.1, 0., 0.03],
        "ao" | "ao-off" => frame.options.ambient_visibility = 0.35,
        "no-bloom" | "default-glare-no-bloom" => frame.options.bloom = false,
        "" | "vertex-mode-off" | "neutral-specular" | "default-glare" | "no-sheen"
        | "no-sphere" | "glass-control" | "stocking-light"
        | "stocking-dark" | "scroll-later" | "tattoo-default" | "tattoo-custom" => {}
        _ => anyhow::bail!("unknown control: {control}"),
    }
    if matches!(control, "stream-later" | "scroll-later") {
        for _ in 0..20 {
            scene.advance(&assets, 0.1)?;
        }
    }
    renderer.step_and_render(&view, &mut scene, &assets, frame, 0.1)?;
    let pixels = read_pixels(&device, &queue, &texture, size)?;
    save(&out, S, &pixels)?;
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
