use super::{
    ModelSnapshotOptions, create_target_texture, read_texture_rgba,
    render_model_snapshot_with_options,
};
use crate::assets::loaders::load_exact_model;
use crate::prelude::{
    Assets, Camera, EntitySpec, RenderFrame, RenderSettingValue, Renderer, Resource, Scene,
    SqPackResource,
};
use crate::render::prepared::{PreparedRenderPass, prepare_model_for_render_with_options};
use crate::scene::standalone::StandaloneSpec;
use anyhow::{Context, Result, ensure};
use icexiv_data::mdl::{Mdl, MeshRole};
use std::{env, path::PathBuf};

fn output_dir() -> PathBuf {
    env::var_os("XIV_FOG_OUTPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("icexiv-vertical-fog"))
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn retail_vertical_fog() -> Result<()> {
    let _guard = super::SNAPSHOT_RENDER_LOCK
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let instance = super::snapshot_instance().map_err(anyhow::Error::msg)?;
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let mut limits = Renderer::required_limits(adapter.limits());
    // Exercise the WebGPU minimum texture/sampler budget as well as MSAA.
    limits.max_sampled_textures_per_shader_stage = 16;
    limits.max_samplers_per_shader_stage = 16;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: limits,
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = create_target_texture(&device, 384, 384, format);
    let view = target.create_view(&Default::default());
    let mut renderer = Renderer::new(device, queue, format, Default::default())?;
    let mut resources =
        SqPackResource::from_existing(env::var_os("XIV_GAME_DIR").context("XIV_GAME_DIR")?);
    let bytes = resources.read("shader/sm5/shpk/verticalfog.shpk")?;
    let package = icexiv_data::shpk::Shpk::parse(&bytes)?;
    let pass_id = icexiv_data::shpk::name_id(b"PASS_WATER_Z");
    assert_eq!(package.node_count(), 16);
    for i in 0..package.node_count() {
        let node = package.node(i)?;
        assert_eq!(node.pass_count(), 1);
        assert_eq!(node.pass(0)?.id, pass_id);
    }
    for (node, stage) in [(0, 0), (1, 1)] {
        let pass = package.node(node)?.pass(0)?;
        assert_eq!((pass.vertex_shader, pass.pixel_shader), (stage, stage));
    }
    let output = output_dir();
    std::fs::create_dir_all(&output)?;
    let frame = RenderFrame {
        viewport: [384; 2],
        camera: Camera {
            yaw: 0.4,
            pitch: 0.85,
            zoom: 2.6,
            ..Default::default()
        },
        ..Default::default()
    };
    for (plate, samples) in [(98, 1), (98, 4), (50, 1), (111, 1)] {
        let territory = if plate == 50 {
            "ffxiv/wil_w1/dun/w1d4"
        } else {
            "ex1/01_roc_r2/dun/r2d1"
        };
        let path = format!("bg/{territory}/bgplate/{plate:04}.mdl");
        let bytes = resources.read(&path)?;
        let mdl = Mdl::parse(&bytes)?;
        assert_eq!(mdl.header().lod_count, 3);
        for level in 0..3 {
            let range = mdl
                .lod(level)?
                .ranges
                .into_iter()
                .find(|r| r.role == MeshRole::VerticalFog)
                .unwrap();
            assert_eq!(range.count, u16::from(plate != 111));
            for mesh_index in range.start..range.start + range.count {
                let mesh = mdl.mesh_metadata(usize::from(mesh_index))?;
                assert_eq!(mesh.submesh_count, 1);
                let sub = mdl.submesh(usize::from(mesh.submesh_start))?;
                let mat = std::str::from_utf8(mdl.material(usize::from(mesh.material_index))?)?;
                println!(
                    "{plate:04} LOD{level} VerticalFog mesh={mesh_index} vertices={} submesh={} indices={}+{} MTRL={mat}",
                    mesh.vertex_count, mesh.submesh_start, sub.index_offset, sub.index_count
                );
            }
        }
        let spec = StandaloneSpec::Mesh {
            model: path,
            materials: Default::default(),
            variant: 1,
            sklb: None,
        };
        renderer.set_msaa_samples(samples)?;
        renderer.capture_surface_draws(true);
        let mut before = None::<Vec<u8>>;
        for enabled in [false, true] {
            let mut bundle = spec.load(&mut resources, None)?;
            let model = &mut bundle.model;
            ensure!(
                model.materials.iter().all(|m| m.path.is_some()),
                "unresolved plate material"
            );
            let fog: Vec<_> = model
                .meshes
                .iter()
                .enumerate()
                .filter(|(_, m)| m.mesh_category.as_deref() == Some("verticalFog"))
                .map(|(i, m)| {
                    assert_eq!(
                        model.materials[m.material_slot]
                            .shader_package_name
                            .as_deref(),
                        Some("verticalfog.shpk")
                    );
                    i
                })
                .collect();
            assert_eq!(fog.is_empty(), plate == 111);
            // The preview fits all uploaded vertices. Preserve identical bounds on
            // pre-fix / hidden frames without adding any indexed geometry.
            let extents: Vec<_> = fog
                .iter()
                .flat_map(|&i| model.meshes[i].vertices.iter().cloned())
                .collect();
            model.meshes[0].vertices.extend(extents);
            if !enabled {
                bundle.options = bundle.options.with_hidden_mesh_indices(fog);
            }
            let prepared = prepare_model_for_render_with_options(model, bundle.options.clone());
            let fog_batches = prepared
                .meshes
                .iter()
                .filter(|mesh| {
                    !mesh.mesh_hidden
                        && mesh.renders_in_main_pass
                        && mesh.prepared_material.render_pass == PreparedRenderPass::VerticalFog
                })
                .count();
            assert_eq!(fog_batches, if enabled && plate != 111 { 3 } else { 0 });
            let mut assets = Assets::new();
            let mut scene = Scene::new();
            scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
            // Leave LOD0 as the captured pixel baseline after checking the coarser levels.
            for level in [2u8, 1, 0] {
                renderer.set_setting("modelLod", RenderSettingValue::Int(i64::from(level)))?;
                renderer.step_and_render(&view, &mut scene, &assets, frame, 0.)?;
                let fog: Vec<_> = renderer
                    .context()
                    .surface_draws()
                    .iter()
                    .filter(|draw| draw.pipeline.label.starts_with("vertical fog "))
                    .map(|draw| (draw.pipeline.label.as_str(), draw.lod, draw.indices.len()))
                    .collect();
                let range = mdl
                    .lod(usize::from(level))?
                    .ranges
                    .into_iter()
                    .find(|range| range.role == MeshRole::VerticalFog)
                    .unwrap();
                if enabled && range.count != 0 {
                    let mesh = mdl.mesh_metadata(usize::from(range.start))?;
                    let count = mdl.submesh(usize::from(mesh.submesh_start))?.index_count as usize;
                    assert_eq!(
                        fog,
                        [
                            ("vertical fog color", level, count),
                            ("vertical fog depth", level, count)
                        ]
                    );
                } else {
                    assert!(fog.is_empty());
                }
                println!("{plate:04} LOD{level} enabled={enabled} submissions={fog:?}");
            }
            let pixels = read_texture_rgba(renderer.context(), &target, 384, 384)?;
            let name = format!(
                "{plate:04}-{samples}x-{}.png",
                if enabled { "on" } else { "off" }
            );
            image::save_buffer(
                output.join(&name),
                &pixels,
                384,
                384,
                image::ColorType::Rgba8,
            )?;
            if let Some(before) = before.take() {
                let changed = pixels
                    .chunks_exact(4)
                    .zip(before.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count();
                println!(
                    "{name} {} {:?} changed pixels={changed}",
                    adapter.get_info().name,
                    adapter.get_info().backend
                );
                if plate == 111 {
                    assert_eq!(changed, 0);
                } else {
                    assert!(changed > 100);
                }
            } else {
                before = Some(pixels);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn retail_fog_over_controlled_receivers() -> Result<()> {
    let mut resources =
        SqPackResource::from_existing(env::var_os("XIV_GAME_DIR").context("XIV_GAME_DIR")?);
    let mut model = load_exact_model(
        &mut resources,
        "bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl".into(),
        Default::default(),
        1,
    )?;
    let mut layer = model
        .meshes
        .iter()
        .find(|m| m.mesh_category.as_deref() == Some("verticalFog"))
        .unwrap()
        .clone();
    let fog = model.materials[layer.material_slot]
        .vertical_fog
        .clone()
        .unwrap();
    assert!((fog.density - 0.1).abs() < 1e-5);
    // Fit a compact footprint so Depth24Plus resolves the authored density
    // even with the preview camera's 0.01 near plane.
    for v in &mut layer.vertices {
        v.position = [v.position[0] * 0.25, 0., v.position[2] * 0.25];
    }
    let mut receiver = layer.clone();
    receiver.material_slot = model.meshes[0].material_slot;
    receiver.mesh_category = Some("normal".into());
    let output = output_dir();
    for height in [-2.5, -7.5, 1.] {
        for v in &mut receiver.vertices {
            v.position[1] = height;
        }
        model.meshes = vec![receiver.clone(), layer.clone()];
        let mut before = None;
        for enabled in [false, true] {
            let mut options = ModelSnapshotOptions::new(format!("depth-{height}-{enabled}"))
                .with_hdr_scene_capture()
                .with_output_dir(&output)
                .with_viewport(128, 128)
                .with_camera(0.4, 1.3, 2.6, [0., 0.]);
            // Keep both batches in the frame when disabling the fog opacity.
            model.materials[layer.material_slot]
                .vertical_fog
                .as_mut()
                .unwrap()
                .color[3] = if enabled { fog.color[3] } else { 0. };
            options.render_options.bloom_strength = 0.;
            options.render_options.background_color = Some([0.; 4]);
            let pixels = render_model_snapshot_with_options(options, &model)?
                .hdr_scene_rgba
                .unwrap();
            if !enabled {
                before = Some(pixels);
                continue;
            }
            let before: Vec<[f32; 4]> = before.take().unwrap();
            assert!(before.iter().zip(&pixels).all(|(a, b)| a[3] == b[3]));
            let alpha = (-height * fog.density).clamp(0., fog.color[3]);
            let mut covered = 0;
            let mut matches = 0;
            for (i, (old, new)) in before.iter().zip(&pixels).enumerate() {
                if !(45..83).contains(&(i % 128)) || !(45..83).contains(&(i / 128)) {
                    continue;
                }
                if old[..3] == before[0][..3] {
                    continue;
                }
                covered += 1;
                if (0..3).all(|c| ((fog.color[c] - old[c]) * alpha + old[c] - new[c]).abs() < 0.007)
                {
                    matches += 1;
                }
            }
            println!(
                "receiver y={height} alpha={alpha} pixels within HDR tolerance={matches}/{covered}"
            );
            assert!(matches > 1300 && matches * 100 > covered * 99);
        }
    }
    // Transparent receiver behind a zero-opacity fog layer. Only the second
    // native submission can occlude this draw.
    for v in &mut receiver.vertices {
        v.position[1] = -2.5;
    }
    receiver.mesh_category = Some("glass".into());
    receiver.vertices.extend(layer.vertices.iter().cloned());
    model.meshes = vec![receiver, layer.clone()];
    model.materials[layer.material_slot]
        .vertical_fog
        .as_mut()
        .unwrap()
        .color[3] = 0.;
    for enabled in [false, true] {
        let mut options = ModelSnapshotOptions::new(format!("depth-only-{enabled}"))
            .with_hdr_scene_capture()
            .with_output_dir(&output)
            .with_viewport(128, 128)
            .with_camera(0.4, 1.3, 2.6, [0., 0.]);
        if !enabled {
            options.prepared_model_options = options
                .prepared_model_options
                .with_hidden_mesh_indices(vec![1]);
        }
        let pixels = render_model_snapshot_with_options(options, &model)?
            .hdr_scene_rgba
            .unwrap();
        let center = pixels[64 * 128 + 64];
        assert_eq!(
            center == pixels[0],
            enabled,
            "transparent receiver {center:?}"
        );
    }
    Ok(())
}
