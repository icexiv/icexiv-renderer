//! Reproduce the native mesh LOD checks using the audit's standalone item manifests and CAS.
use anyhow::{Context, Result, ensure};
use icexiv_renderer::assets::{Resource, SqPackResource};
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::standalone::{StandaloneAnimation, StandaloneSpec};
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
    fs::create_dir_all(&out)?;
    let mut game = args.next().map(SqPackResource::from_existing);
    let mut files = HashMap::new();
    for (path, hash) in desc.files {
        ensure!(
            hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "invalid CAS hash for {path}"
        );
        let bytes = fs::read(root.join(&hash[..2]).join(&hash[2..]))?;
        if path.ends_with(".mdl") {
            let packed_sha = if let Some(game) = &mut game {
                let original = Resource::read(game, &path)?;
                let original_meshes =
                    icexiv_renderer::assets::loaders::meshes_from_mdl_bytes(&path, &original)?;
                let cas_meshes =
                    icexiv_renderer::assets::loaders::meshes_from_mdl_bytes(&path, &bytes)?;
                ensure!(
                    original_meshes == cas_meshes,
                    "SqPack geometry differs for {path}"
                );
                let original_hash = format!("{:x}", Sha256::digest(&original));
                ensure!(original_hash == hash, "SqPack bytes differ for {path}");
                Some(original_hash)
            } else {
                None
            };
            ensure!(format!("{:x}", Sha256::digest(&bytes)) == hash);
            verify_meshes(&path, &bytes, &hash, packed_sha.as_deref())?;
        }
        files.insert(path, bytes);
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
    let bundle = desc.standalone.load(&mut source, None)?;
    let mut views = vec![
        (2.8, None),
        (5.0, None),
        (8.0, None),
        (32.0, None),
        (128.0, None),
    ];
    // At this single-MDL weapon the scene-fit radius and the mesh bounds agree.
    // Move to both sides of each retail transition using the real scene camera.
    if bundle.model.item_id == 100 {
        let radius = bundle.model.bounds.radius;
        let ranges = bundle.model.meshes[0].lod.ranges;
        for level in 0..2 {
            let transition = (ranges[level].unwrap() + 25.0).sqrt() / radius;
            views.push((transition * 0.999, Some(level as u8)));
            views.push((transition * 1.001, Some(level as u8 + 1)));
        }
    }
    let check_instance_lods = bundle.model.item_id == 100;
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let first = scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
    renderer.capture_surface_draws(true);
    for (zoom, expected) in views {
        let mut controls = Vec::new();
        for level in [Some(0), Some(1), Some(2), None] {
            let setting = level.map_or(
                RenderSettingValue::String("auto".into()),
                RenderSettingValue::Int,
            );
            renderer.set_setting("modelLod", setting.clone())?;
            let frame = RenderFrame {
                viewport: [S; 2],
                camera: Camera {
                    yaw: 0.65,
                    pitch: 0.2,
                    zoom,
                    ..Default::default()
                },
                ..Default::default()
            };
            renderer.step_and_render(&view, &mut scene, &assets, frame, 0.0)?;
            let draws: Vec<_> = renderer
                .context()
                .surface_draws()
                .iter()
                .map(|d| (d.instance, d.batch, d.lod, d.indices.len()))
                .collect();
            ensure!(!draws.is_empty(), "no submitted draws");
            if let (None, Some(expected)) = (level, expected) {
                ensure!(
                    draws.iter().all(|d| d.2 == expected),
                    "unexpected transition at {zoom}: {draws:?}"
                );
            }
            let pixels = read_pixels(&device, &queue, &texture, size)?;
            let digest = format!("{:x}", Sha256::digest(&pixels));
            println!(
                "{}",
                serde_json::json!({"zoom": zoom, "requested": setting, "draws": draws, "rgbaSha256": digest})
            );
            if let Some(level) = level {
                ensure!(draws.iter().all(|d| i64::from(d.2) <= level));
                controls.push((draws, digest));
            } else if draws.iter().all(|d| d.2 == draws[0].2) {
                ensure!(
                    controls[usize::from(draws[0].2)] == (draws, digest),
                    "automatic draw differs from forced control"
                );
            }
            if zoom == 2.8 {
                let mode = level.map_or("auto".into(), |n| n.to_string());
                save(&out.join(format!("lod-{mode}.png")), S, &pixels)?;
            }
        }
    }
    if check_instance_lods {
        let entity = scene.entity(first).context("missing source instance")?;
        scene.add_entity(EntitySpec {
            model: entity.model,
            skeleton: entity.skeleton,
            prepared_options: entity.prepared_options.clone(),
            transform: glam::Mat4::from_translation(glam::vec3(0.0, 0.0, 10.0)),
            ..Default::default()
        })?;
        for (yaw, expected) in [(0.0, [2, 0]), (std::f32::consts::PI, [0, 2])] {
            let frame = RenderFrame {
                viewport: [S; 2],
                camera: Camera {
                    yaw,
                    pitch: 0.0,
                    zoom: 1.15,
                    ..Default::default()
                },
                ..Default::default()
            };
            renderer.step_and_render(&view, &mut scene, &assets, frame, 0.0)?;
            let draws: Vec<_> = renderer
                .context()
                .surface_draws()
                .iter()
                .map(|d| (d.instance, d.lod, d.indices.len()))
                .collect();
            let selected: Vec<_> = draws.iter().map(|d| d.1).collect();
            ensure!(
                selected == expected,
                "shared MDL at opposite camera angles: {draws:?}"
            );
            println!(
                "{}",
                serde_json::json!({"sharedModelInstances": draws, "yaw": yaw})
            );
        }
    }
    if matches!(
        &desc.standalone,
        StandaloneSpec::Chara { model_id: 457, .. }
    ) {
        let animation = StandaloneAnimation {
            pap: "chara/monster/m0457/animation/a0001/bt_common/resident/mount.pap".into(),
            record: "cbnm_fmt_takeoff".into(),
        };
        let bundle = desc.standalone.load(&mut source, Some(&animation))?;
        let mut animated = Scene::new();
        let id = animated.spawn(&mut assets, EntitySpec::default(), bundle)?;
        let mut reference = Vec::new();
        for seconds in [0.0, 0.6] {
            animated.advance(&assets, seconds)?;
            let pose = animated
                .entity(id)
                .and_then(|e| e.pose.as_ref())
                .context("missing PAP pose")?;
            let bones = pose.bone_count();
            for level in 0..=2 {
                renderer.set_setting("modelLod", RenderSettingValue::Int(level))?;
                let frame = RenderFrame {
                    viewport: [S; 2],
                    camera: Camera {
                        yaw: 0.65,
                        pitch: 0.2,
                        zoom: 2.8,
                        ..Default::default()
                    },
                    ..Default::default()
                };
                renderer.render(&view, &animated, &assets, frame)?;
                ensure!(renderer.context().surface_draws().len() == 3);
                ensure!(
                    renderer
                        .context()
                        .surface_draws()
                        .iter()
                        .all(|d| i64::from(d.lod) == level)
                );
                let pixels = read_pixels(&device, &queue, &texture, size)?;
                let hash = format!("{:x}", Sha256::digest(&pixels));
                let changed = if seconds == 0.0 {
                    reference.push(pixels);
                    0
                } else {
                    let count = pixels
                        .chunks_exact(4)
                        .zip(reference[level as usize].chunks_exact(4))
                        .filter(|(current, initial)| current != initial)
                        .count();
                    ensure!(
                        count > 100,
                        "LOD{level} did not follow the PAP pose: {count} pixels"
                    );
                    count
                };
                println!(
                    "{}",
                    serde_json::json!({"record": animation.record, "seconds": seconds,
                    "level": level, "skeletonBones": bones, "changedPixels": changed, "rgbaSha256": hash})
                );
            }
        }
    }
    Ok(())
}

fn verify_meshes(path: &str, bytes: &[u8], hash: &str, sqpack_hash: Option<&str>) -> Result<()> {
    let mdl = icexiv_data::mdl::Mdl::parse(bytes)?;
    let meshes = icexiv_renderer::assets::loaders::meshes_from_mdl_bytes(path, bytes)?;
    let mut records = Vec::new();
    for mesh in meshes {
        let geom = mdl.geometry(mesh.lod.level.into(), mesh.part_index as usize)?;
        let meta = geom.metadata();
        ensure!(mesh.material_index == meta.material_index);
        ensure!(mesh.material_name.as_bytes() == mdl.material(meta.material_index.into())?);
        let source_indices: Vec<_> = geom.indices()?.collect();
        let (start, count) = if let Some(ref part) = mesh.submesh {
            let range = mdl.submesh(part.table_index)?;
            (
                (range.index_offset - meta.start_index) as usize,
                range.index_count as usize,
            )
        } else {
            (0, source_indices.len())
        };
        ensure!(count == mesh.indices.len());
        let bone_names = if let Some(table) = &mesh.bone_table {
            ensure!(table.index == usize::from(meta.bone_table_index));
            let expected: Vec<_> = mdl.bone_table(table.index)?.collect();
            ensure!(expected == table.bone_indices);
            for (&bone, name) in expected.iter().zip(&table.bone_names) {
                ensure!(
                    name.as_ref().context("missing bone")?.as_bytes()
                        == mdl.bone_name(bone.into())?
                );
            }
            table.bone_indices.len()
        } else {
            ensure!(mdl.bone_table_count() == 0 || meta.bone_table_index == u16::MAX);
            0
        };
        for (&src, &dst) in source_indices[start..start + count]
            .iter()
            .zip(&mesh.indices)
        {
            let v = &mesh.vertices[dst as usize];
            let pos = geom
                .attribute(src.into(), 0, 0)?
                .context("missing position")?;
            ensure!(v.position == pos[..3]);
            if let Some(skin) = geom.skin_influences(src.into())? {
                let indices = v.blend_indices.context("missing joint indices")?;
                let weights = v.blend_weights.context("missing joint weights")?;
                ensure!(indices.count == skin.count && weights.count == skin.count);
                for i in 0..usize::from(indices.count) {
                    ensure!(u16::from(indices.values[i]) == skin.indices[i]);
                    ensure!(weights.values[i] == skin.weights[i]);
                }
            }
        }
        records.push(serde_json::json!({"level":mesh.lod.level,"part":mesh.part_index,
            "submesh":mesh.submesh.map(|s| s.table_index),"indexStart":meta.start_index as usize+start,
            "indexCount":count,"vertices":mesh.vertices.len(),"material":mesh.material_index,
            "boneTable":mesh.bone_table.map(|b| b.index),"boneCount":bone_names}));
    }
    let ranges: Vec<_> = (0..mdl.header().lod_count)
        .map(|l| mdl.lod(l.into()).unwrap().model_range)
        .collect();
    println!(
        "{}",
        serde_json::json!({"mdl":path,"sha256":hash,"sqpackSha256":sqpack_hash,"modelRanges":ranges,"geometry":records})
    );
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
