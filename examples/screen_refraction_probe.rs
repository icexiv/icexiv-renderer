//! Render retail `characterglass.shpk` and `water.shpk`/`river.shpk` samples at 1x and 4x MSAA
//! for screen-space background grab-frame refraction verification.
//!
//! Usage:
//!   cargo run --locked --example screen_refraction_probe -- <game_dir> <out_dir> <msaa:1|4>
use anyhow::{Context, Result};
use icexiv_renderer::assets::model::{
    MaterialAlphaMode, MaterialRenderMode, ModelMesh, ModelTexture, ModelTextureKind,
    ModelTextureTexelLayout, ModelVertex,
};
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::standalone::StandaloneSpec;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use wgpu as w;

const SIZE: u32 = 512;

fn mesh_aabb(model: &icexiv_renderer::assets::LoadedModel) -> ([f32; 3], f32) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for mesh in &model.meshes {
        for v in &mesh.vertices {
            for i in 0..3 {
                min[i] = min[i].min(v.position[i]);
                max[i] = max[i].max(v.position[i]);
            }
        }
    }
    if !min[0].is_finite() {
        return ([0.0; 3], 0.5);
    }
    let center = [
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    ];
    let dx = max[0] - min[0];
    let dy = max[1] - min[1];
    let dz = max[2] - min[2];
    let radius = 0.5 * (dx * dx + dy * dy + dz * dz).sqrt().max(0.05);
    (center, radius)
}

fn append_checker_backdrop(
    model: &mut icexiv_renderer::assets::LoadedModel,
    center: [f32; 3],
    z_offset: f32,
    half_extent: f32,
) {
    let w = 256u16;
    let h = 256u16;
    let mut rgba = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
    for y in 0..h {
        for x in 0..w {
            let cx = (x / 16) % 2;
            let cy = (y / 16) % 2;
            let color = match (cx, cy) {
                (0, 0) => [235u8, 65, 45, 255],
                (1, 1) => [45, 135, 230, 255],
                (1, 0) => [242, 228, 198, 255],
                _ => [35, 48, 62, 255],
            };
            rgba.extend_from_slice(&color);
        }
    }
    let tex_index = model.textures.len();
    model.textures.push(ModelTexture {
        path: "probe/backdrop_checker.tex".to_owned(),
        kind: ModelTextureKind::BaseColor,
        cube_mips: Vec::new(),
        texel_layout: ModelTextureTexelLayout::Standard,
        width: w,
        height: h,
        array_size: 1,
        array_layer_height: h,
        rgba,
        rgba_f32: None,
        bc: None,
    });
    let mut material = model.materials[0].clone();
    material.slot = model.materials.len();
    material.name = "backdrop".to_owned();
    material.path = Some("probe/backdrop.mtrl".to_owned());
    material.shader_package_name = Some("bg.shpk".to_owned());
    material.base_color_texture = Some(tex_index);
    material.normal_texture = None;
    material.mask_texture = None;
    material.specular_texture = None;
    material.emissive_texture = None;
    material.material_properties_texture = None;
    material.tile_properties_texture = None;
    material.sheen_properties_texture = None;
    material.sphere_properties_texture = None;
    material.tile_matrix_texture = None;
    material.index_texture = None;
    material.multi_map_texture = None;
    material.colorset_diffuse_texture = None;
    material.toon_ramp_texture = None;
    material.crest_texture = None;
    material.environment_texture = None;
    material.water_wave_texture = None;
    material.water_wave1_texture = None;
    material.water_whitecap_texture = None;
    material.water_optics = None;
    material.river_whitecap = None;
    material.character_colors = None;
    material.bg_surface = None;
    material.diffuse_color = [1.0, 1.0, 1.0];
    material.emissive_color = [0.0, 0.0, 0.0];
    material.opacity = 1.0;
    material.transparency = 1.0;
    material.alpha_mode = MaterialAlphaMode::Opaque;
    material.render_mode = MaterialRenderMode::Opaque;
    material.apply_vertex_color = false;
    material.color_uv_scale = [1.0; 4];
    material.normal_uv_scale = [1.0; 4];
    material.specular_uv_scale = [1.0; 4];
    let mat_slot = model.materials.len();
    model.materials.push(material);

    let [cx, cy, cz] = center;
    let z = cz + z_offset;
    let positions = [
        [cx - half_extent, cy - half_extent, z],
        [cx + half_extent, cy - half_extent, z],
        [cx + half_extent, cy + half_extent, z],
        [cx - half_extent, cy + half_extent, z],
    ];
    let uvs = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let vertices = (0..4)
        .map(|i| ModelVertex {
            position: positions[i],
            blend_weights: None,
            blend_indices: None,
            normal: [0.0, 0.0, 1.0],
            uv0: uvs[i],
            uv1: [0.0, 0.0],
            uv2: [0.0, 0.0],
            uv3: [0.0, 0.0],
            texcoord2: None,
            texcoord5: None,
            bitangent: [0.0, 1.0, 0.0, 1.0],
            normal1: None,
            bitangent1: None,
            color: [1.0, 1.0, 1.0, 1.0],
            color1: None,
            flow0: None,
            flow1: None,
        })
        .collect();
    model.meshes.push(ModelMesh {
        lod: Default::default(),
        path: "probe/backdrop.mdl".to_owned(),
        part_index: 0,
        mesh_category: Some("normal".to_owned()),
        submesh: None,
        shape_influences: Vec::new(),
        shape_targets: Vec::new(),
        material_index: mat_slot as u16,
        material_slot: mat_slot,
        material_name: "backdrop".to_owned(),
        color: [1.0, 1.0, 1.0],
        bone_table: None,
        vertices,
        indices: vec![0, 1, 2, 0, 2, 3],
    });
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

fn save_png(path: &Path, side: u32, pixels: &[u8]) -> Result<()> {
    let mut png = png::Encoder::new(fs::File::create(path)?, side, side);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    png.write_header()?.write_image_data(pixels)?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let game_dir = args.next().context("missing game_dir")?;
    let out_dir = args.next().context("missing out_dir")?;
    let msaa: u32 = args
        .next()
        .context("missing msaa (1 or 4)")?
        .to_string_lossy()
        .parse()?;
    fs::create_dir_all(&out_dir)?;

    let mut source = icexiv_renderer::assets::SqPackResource::from_existing(game_dir);
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    eprintln!("Adapter: {:?} (MSAA={msaa})", adapter.get_info());
    let mut limits = Renderer::required_limits(adapter.limits());
    limits.max_sampled_textures_per_shader_stage = 16;
    limits.max_samplers_per_shader_stage = 16;
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: limits,
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    let size = w::Extent3d {
        width: SIZE,
        height: SIZE,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&w::TextureDescriptor {
        label: Some("refraction probe target"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut renderer = Renderer::new(
        device.clone(),
        queue.clone(),
        format,
        RendererOptions {
            msaa_samples: msaa,
            ..Default::default()
        },
    )?;

    let mut render_one = |name: &str,
                          mut scene: Scene,
                          assets: Assets,
                          yaw: f32,
                          pitch: f32,
                          zoom: f32,
                          pan: [f32; 2],
                          dt: f64|
     -> Result<()> {
        let frame = RenderFrame {
            viewport: [SIZE, SIZE],
            camera: Camera {
                yaw,
                pitch,
                zoom,
                pan,
                ..Default::default()
            },
            ..Default::default()
        };
        renderer.step_and_render(&view, &mut scene, &assets, frame, dt)?;
        let pixels = read_pixels(&device, &queue, &target, size)?;
        save_png(&out_dir.join(format!("{name}.png")), SIZE, &pixels)?;
        eprintln!("Saved {name}.png (MSAA {msaa}x)");
        Ok(())
    };

    let load_face = |source: &mut icexiv_renderer::assets::SqPackResource| -> Result<_> {
        let mut face = StandaloneSpec::Mesh {
            model: "chara/human/c0101/obj/face/f0001/model/c0101f0001_fac.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: None,
        }
        .load(source, None)?;
        for m in &mut face.model.materials {
            if m.shader_package_name.as_deref() == Some("skin.shpk") {
                let mut colors = icexiv_renderer::assets::model::ModelMaterialCharacterColors {
                    colors: Default::default(),
                    decal_texture: None,
                };
                colors.colors.skin = [0.86, 0.64, 0.52, 1.0];
                m.character_colors = Some(colors);
            }
        }
        Ok(face)
    };

    // 1. characterglass: e6259_met glasses (IOR=1.5, thick=0.01) over high-contrast checker
    {
        let mut glass = StandaloneSpec::Mesh {
            model: "chara/equipment/e6259/model/c0101e6259_met.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: None,
        }
        .load(&mut source, None)?;
        let (center, radius) = mesh_aabb(&glass.model);
        append_checker_backdrop(&mut glass.model, center, -radius * 0.85, radius * 1.15);
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), glass)?;
        render_one("glass_e6259_checker", scene, assets, 0.35, 0.05, 1.75, [0.0, 0.0], 0.1)?;
    }

    // 2. characterglass: e6259_met glasses worn over Midlander character face
    {
        let glass = StandaloneSpec::Mesh {
            model: "chara/equipment/e6259/model/c0101e6259_met.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: None,
        }
        .load(&mut source, None)?;
        let face = load_face(&mut source)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), face)?;
        scene.spawn(&mut assets, EntitySpec::default(), glass)?;
        render_one("glass_e6259_face", scene, assets, 0.40, 0.05, 1.75, [0.0, 0.02], 0.1)?;
    }

    // 3. characterglass: e0133_met round spectacles + scholar hat (IOR=1.5, thick=0.01) over checker
    {
        let mut glass = StandaloneSpec::Mesh {
            model: "chara/equipment/e0133/model/c0101e0133_met.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: None,
        }
        .load(&mut source, None)?;
        let (center, radius) = mesh_aabb(&glass.model);
        append_checker_backdrop(&mut glass.model, center, -radius * 0.85, radius * 1.15);
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), glass)?;
        render_one("glass_e0133_checker", scene, assets, 0.35, 0.05, 1.75, [0.0, 0.0], 0.1)?;
    }

    // 4. water + river: gar_b0_m0289 (庭院小溪 #40675)
    {
        let bundle = StandaloneSpec::Mesh {
            model: "bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: None,
        }
        .load(&mut source, None)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        render_one("water_stream", scene, assets, 0.55, 0.78, 1.85, [0.0, 0.0], 0.35)?;
    }

    // 5. water (Depth mode + submerged tiled floor & foreground columns): r2d2_a0_stc58
    {
        let bundle = StandaloneSpec::Mesh {
            model: "bg/ex1/01_roc_r2/dun/r2d2/bgparts/r2d2_a0_stc58.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: None,
        }
        .load(&mut source, None)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        render_one("water_r2d2", scene, assets, 0.55, 0.72, 1.45, [0.0, -0.42], 0.35)?;
    }

    Ok(())
}
