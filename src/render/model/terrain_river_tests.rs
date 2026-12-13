use super::*;
use crate::assets::{
    loaders::load_exact_model,
    resource::{Resource, SqPackResource},
};
use crate::render::test_support;
use anyhow::Result;

const STREAM: &str = "bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl";
const PLATE: &str = "bg/ex1/01_roc_r2/fld/r2f1/bgplate/0186.mdl";

fn load_fixture(game: &mut SqPackResource, path: &str) -> Result<crate::assets::LoadedModel> {
    let bytes = game.read(path)?;
    let mdl = icexiv_data::mdl::Mdl::parse(&bytes)?;
    let (lod, mesh, vertex, index, expected_declaration, expected_bytes) = match path {
        STREAM => (0, 1, 0, 2, (1, 40, 13), [0x94, 0x38, 0x7e, 0xc2]),
        PLATE => (1, 9, 12, 5, (2, 0, 8), [255, 0, 0, 0]),
        _ => return load_plate(game, path, &mdl),
    };
    let element = mdl
        .declaration(mesh)?
        .find(|element| element.usage == 4 && element.usage_index == index)
        .expect("retail TEXCOORD declaration");
    assert_eq!(
        (element.stream, element.offset, element.kind),
        expected_declaration
    );
    let stream = usize::from(element.stream);
    let metadata = mdl.mesh_metadata(mesh)?;
    let offset = mdl.header().vertex_offsets[lod] as usize
        + metadata.stream_offsets[stream] as usize
        + vertex * usize::from(metadata.stream_strides[stream])
        + usize::from(element.offset);
    assert_eq!(bytes[offset..offset + 4], expected_bytes);
    let decoded = mdl.geometry(lod, mesh)?.vertex_element(vertex, element)?;
    eprintln!(
        "LOD{lod} mesh{mesh} vertex{vertex} TEXCOORD{index} at {offset}: {expected_bytes:02x?} -> {:?}",
        &decoded[..4]
    );
    load_plate(game, path, &mdl)
}
fn load_plate(
    game: &mut SqPackResource,
    path: &str,
    mdl: &icexiv_data::mdl::Mdl<'_>,
) -> Result<crate::assets::LoadedModel> {
    let mut materials = std::collections::HashMap::new();
    for i in 0..mdl.material_count() {
        let name = std::str::from_utf8(mdl.material(i)?)?.to_owned();
        materials.insert(name.clone(), name);
    }
    load_exact_model(game, path.to_owned(), materials, 1)
}

fn changed(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count()
}

// Optional triptychs: reference, changed input, and 8x absolute RGB difference.
fn record_comparison(name: &str, a: &[u8], b: &[u8], side: u32) -> Result<()> {
    let Some(dir) = std::env::var_os("XIV_VERTEX_EVIDENCE_DIR") else {
        return Ok(());
    };
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir)?;
    let mut rgb = Vec::new();
    for (row_a, row_b) in a
        .chunks_exact(side as usize * 4)
        .zip(b.chunks_exact(side as usize * 4))
    {
        for row in [row_a, row_b] {
            for pixel in row.chunks_exact(4) {
                rgb.extend_from_slice(&pixel[..3]);
            }
        }
        for (pa, pb) in row_a.chunks_exact(4).zip(row_b.chunks_exact(4)) {
            rgb.extend((0..3).map(|c| pa[c].abs_diff(pb[c]).saturating_mul(8)));
        }
    }
    let mut encoder = png::Encoder::new(
        std::fs::File::create(dir.join(format!("{name}.png")))?,
        side * 3,
        side,
    );
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&rgb)?;
    Ok(())
}

#[test]
#[ignore = "requires installed Win32 game resources and a native GPU"]
fn retail_river_and_terrain_vertex_inputs() -> Result<()> {
    test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let mut stream = load_fixture(&mut game, STREAM)?;
    let mut bank = stream.clone();
    bank.meshes.retain(|m| {
        m.lod.level == 0
            && bank.materials[m.material_slot]
                .shader_package_name
                .as_deref()
                == Some("bg.shpk")
    });
    assert!(!bank.meshes.is_empty());
    stream
        .meshes
        .retain(|m| m.lod.level == 0 && m.vertices.iter().any(|v| v.texcoord2.is_some()));
    assert!(!stream.meshes.is_empty());
    let material = &stream.materials[stream.meshes[0].material_slot];
    assert_eq!(material.shader_package_name.as_deref(), Some("river.shpk"));
    let cap = material.water_whitecap_texture.expect("whitecap TEX");
    assert!(stream.textures[cap].path.ends_with("_n_whitecap_r_000.tex"));
    let params = material.river_whitecap.unwrap();
    assert_eq!(params.uv_scales, [[0.25; 2], [0.1; 2], [0.5; 2]]);
    assert_eq!(params.scroll_speeds, [3., 2., 1.]);
    assert!(
        stream
            .meshes
            .iter()
            .flat_map(|m| &m.vertices)
            .any(|v| v.texcoord2 == Some([0.572265625, -3.24609375]))
    );

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    eprintln!("adapter {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    const SIDE: u32 = 256;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let target = test_support::create_target_texture(&device, SIDE, SIDE, format);
    let view = target.create_view(&Default::default());
    let depth =
        test_support::create_depth_texture(&device, SIDE, SIDE, 1).create_view(&Default::default());
    let mut ctx = ModelRenderContext::new(device.clone(), queue.clone(), format);
    let mut draw = |model: &crate::assets::model::LoadedModel,
                    edges: [[f32; 4]; 3],
                    mode,
                    bounds: Option<([f32; 3], f32)>|
     -> Result<(Vec<u8>, ([f32; 3], f32))> {
        let mut gpu = ctx.create_model(
            model,
            PreparedModelOptions {
                component_preview_layout: false,
                ..Default::default()
            },
        );
        if let Some((center, radius)) = bounds {
            gpu.set_bounds_sphere(center, radius);
        }
        gpu.set_terrain_plate_edges(
            &ctx,
            crate::assets::model::TerrainPlateEdges {
                x: edges[0],
                z: edges[1],
                normal_bias: edges[2][0],
            },
        );
        ctx.render_scene(
            &[&gpu],
            &view,
            &depth,
            [SIDE; 2],
            0.3,
            0.8,
            2.4,
            [0.; 2],
            ModelRenderOptions {
                lod_override: Some(model.meshes[0].lod.level),
                debug_mode: mode,
                ..Default::default()
            },
            None,
            &[],
            &[],
        );
        Ok((
            test_support::read_texture_rgba(&ctx, &target, SIDE, SIDE)?,
            gpu.bounds_sphere(),
        ))
    };
    let zero = [[0.; 4]; 3];
    let bank_original = draw(&bank, zero, ModelDebugMode::Final, None)?.0;
    for v in bank.meshes.iter_mut().flat_map(|m| &mut m.vertices) {
        v.texcoord2 = Some([3.5, -2.5]);
        v.texcoord5 = Some([1.; 4]);
    }
    assert_eq!(
        changed(
            &bank_original,
            &draw(&bank, zero, ModelDebugMode::Final, None)?.0
        ),
        0
    );
    for v in bank.meshes.iter_mut().flat_map(|m| &mut m.vertices) {
        v.uv0 = [0.; 2];
    }
    let bank_uv_pixels = changed(
        &bank_original,
        &draw(&bank, zero, ModelDebugMode::Final, None)?.0,
    );
    eprintln!("ordinary bg TEXCOORD0 erased: changed {bank_uv_pixels}");
    assert!(bank_uv_pixels > 20);
    let mut no_uv = stream.clone();
    for v in no_uv.meshes.iter_mut().flat_map(|m| &mut m.vertices) {
        v.texcoord2 = Some([0.; 2]);
    }
    let original = draw(&stream, zero, ModelDebugMode::Final, None)?.0;
    let erased = draw(&no_uv, zero, ModelDebugMode::Final, None)?.0;
    record_comparison("river", &original, &erased, SIDE)?;
    let river_pixels = changed(&original, &erased);
    assert!(river_pixels > 20, "whitecap on: {river_pixels}");
    // A constant B channel removes the only lookup addressed by TEXCOORD2.
    // Keep the actual R/G texture variation and all river parameters.
    for m in [&mut stream, &mut no_uv] {
        let tex = &mut m.textures[cap];
        let mut rgba = tex.decoded_rgba().into_owned();
        for texel in rgba.chunks_exact_mut(4) {
            texel[2] = 96;
        }
        tex.rgba = rgba;
        tex.bc = None;
    }
    assert_eq!(
        changed(
            &draw(&stream, zero, ModelDebugMode::Final, None)?.0,
            &draw(&no_uv, zero, ModelDebugMode::Final, None)?.0
        ),
        0,
        "constant whitecap blue"
    );
    for m in [&mut stream, &mut no_uv] {
        m.materials
            .iter_mut()
            .for_each(|mat| mat.water_whitecap_texture = None);
    }
    assert_eq!(
        changed(
            &draw(&stream, zero, ModelDebugMode::Final, None)?.0,
            &draw(&no_uv, zero, ModelDebugMode::Final, None)?.0
        ),
        0,
        "unbound whitecap map"
    );
    // For each ordinary UV pair, compare its actual interpolation against the
    // same coordinates routed through the original primary UV input.
    for (channel, mode) in [
        ModelDebugMode::Uv0,
        ModelDebugMode::Uv1,
        ModelDebugMode::Uv2,
        ModelDebugMode::Uv3,
    ]
    .into_iter()
    .enumerate()
    {
        let mut reference = no_uv.clone();
        for v in reference.meshes.iter_mut().flat_map(|m| &mut m.vertices) {
            let uv = [v.uv0, v.uv1, v.uv2, v.uv3][channel];
            v.uv0 = uv;
            v.uv1 = uv;
            v.uv2 = uv;
            v.uv3 = uv;
        }
        assert_eq!(
            changed(
                &draw(&stream, zero, mode, None)?.0,
                &draw(&reference, zero, ModelDebugMode::Uv0, None)?.0
            ),
            0,
            "UV{channel}"
        );
    }
    let mut plate = load_fixture(&mut game, PLATE)?;
    check_plate_lods(&plate, &target, device, queue, SIDE)?;
    plate.meshes.retain(|m| m.part_index == 9);
    assert!(!plate.meshes.is_empty());
    assert_eq!(
        plate.materials[plate.meshes[0].material_slot]
            .shader_package_name
            .as_deref(),
        Some("bg.shpk")
    );
    let edges = [[8., -8., 0., 0.], [0., 0., 8., -8.], [0.5, 0., 0., 0.]];
    let (base, bounds) = draw(&plate, zero, ModelDebugMode::Uv0, None)?;
    let shifted = draw(&plate, edges, ModelDebugMode::Uv0, Some(bounds))?.0;
    let terrain_pixels = changed(&base, &shifted);
    assert!(terrain_pixels > 20, "terrain edge VS: {terrain_pixels}");
    // Independent CPU evaluation of the terrain VS instruction sequence.
    for v in plate.meshes.iter_mut().flat_map(|m| &mut m.vertices) {
        let w = glam::Vec4::from(v.texcoord5.take().unwrap());
        let x = w.dot(edges[0].into());
        let z = w.dot(edges[1].into());
        let b = if x * x + z * z > 0.1 { edges[2][0] } else { 0. };
        for (p, (d, n)) in v
            .position
            .iter_mut()
            .zip([x, 0., z].into_iter().zip(v.normal))
        {
            *p += d - b * n;
        }
    }
    let oracle = draw(&plate, zero, ModelDebugMode::Uv0, Some(bounds))?.0;
    let mismatch = changed(&oracle, &shifted);
    eprintln!(
        "river changed {river_pixels}, terrain changed {terrain_pixels}, terrain CPU oracle mismatch {mismatch}"
    );
    assert!(mismatch < terrain_pixels / 20);
    Ok(())
}

fn check_plate_lods(
    plate: &crate::assets::LoadedModel,
    target: &wgpu::Texture,
    device: wgpu::Device,
    queue: wgpu::Queue,
    side: u32,
) -> Result<()> {
    use crate::assets::model::TerrainPlateEdges;
    use crate::prelude::{Assets, Camera, EntitySpec, RenderFrame, Renderer, Scene};
    use crate::render::RenderSettingValue;

    let mut assets = Assets::new();
    let mut scene = Scene::new();
    let entity = scene.add_entity(EntitySpec {
        model: assets.insert_model(plate.to_asset()),
        ..Default::default()
    })?;
    let mut renderer = Renderer::new(device, queue, target.format(), Default::default())?;
    let view = target.create_view(&Default::default());
    let frame = RenderFrame {
        viewport: [side; 2],
        camera: Camera {
            yaw: 0.3,
            pitch: 0.8,
            zoom: 2.4,
            ..Default::default()
        },
        options: ModelRenderOptions {
            debug_mode: ModelDebugMode::Uv0,
            ..Default::default()
        },
    };
    renderer.capture_surface_draws(true);
    assert_eq!(
        renderer.get_setting("modelLod")?,
        RenderSettingValue::String("auto".into())
    );
    let shifted = TerrainPlateEdges {
        x: [8., -8., 0., 0.],
        z: [0., 0., 8., -8.],
        normal_bias: 0.5,
    };
    let mut neutral_frames = Vec::new();
    for lod in 0..3 {
        renderer.set_setting("modelLod", RenderSettingValue::Int(lod))?;
        let mut frames = Vec::new();
        for edges in [Default::default(), shifted] {
            scene.entity_mut(entity).unwrap().terrain_plate_edges = edges;
            renderer.render(&view, &scene, &assets, frame)?;
            let draws = renderer.context().surface_draws();
            assert!(!draws.is_empty() && draws.iter().all(|d| i64::from(d.lod) == lod));
            frames.push(test_support::read_texture_rgba(
                renderer.context(),
                target,
                side,
                side,
            )?);
        }
        record_comparison(&format!("plate-lod{lod}"), &frames[0], &frames[1], side)?;
        let delta = changed(&frames[0], &frames[1]);
        eprintln!(
            "full plate LOD{lod}: edge-changed {delta}, batches {}",
            renderer.context().surface_draws().len()
        );
        if lod == 0 {
            assert_eq!(delta, 0);
        } else {
            assert!(delta > 20);
        }
        neutral_frames.push(frames.swap_remove(0));
    }
    assert_eq!(renderer.stats().asset_cache_misses, 1);
    assert!(changed(&neutral_frames[0], &neutral_frames[1]) > 20);
    assert!(changed(&neutral_frames[1], &neutral_frames[2]) > 20);
    Ok(())
}
#[test]
fn gpu_terrain_stream_neighbors() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    use crate::assets::formats::tera::TerrainGrid;
    use crate::prelude::{Assets, Camera, EntitySpec, RenderFrame, Renderer, Scene};
    test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let grid = TerrainGrid::parse(&game.read(&PLATE.replace("0186.mdl", "terrain.tera"))?)?;
    assert_eq!(
        (grid.cells().len(), grid.plate_size(), grid.cells()[186]),
        (207, 128, (3, 3))
    );
    let loaded = [(185, 0), (186, 2)];
    let edges = grid.edges(&loaded)?;
    assert_eq!(edges[1].x, [-2., 0., 0., 0.]);
    let mut assets = Assets::new();
    let mut scene = Scene::new();
    let mut ids = Vec::new();
    for (idx, lod) in loaded {
        let mut plate = load_fixture(&mut game, &PLATE.replace("0186", &format!("{idx:04}")))?;
        let mut present = [false; 4];
        for vertex in plate.meshes.iter().flat_map(|m| &m.vertices) {
            if let Some(weights) = vertex.texcoord5 {
                for (channel, weight) in weights.into_iter().enumerate() {
                    if weight > 0. {
                        let [x, _, z] = vertex.position;
                        assert!(([-x, z, x, -z][channel] - 64.).abs() < 0.01);
                        present[channel] = true;
                    }
                }
            }
        }
        eprintln!("plate {idx} edges {present:?}");
        plate.meshes.retain(|m| m.lod.level == lod);
        assert!(!plate.meshes.is_empty());
        for m in &mut plate.meshes {
            m.lod = Default::default();
        }
        ids.push(scene.add_entity(EntitySpec {
            transform: glam::Mat4::from_translation(
                grid.center(idx).unwrap() - grid.center(186).unwrap(),
            ),
            model: assets.insert_model(plate.into_asset()),
            ..Default::default()
        })?);
    }
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    eprintln!("terrain {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: ModelRenderContext::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let side = 512;
    let target = test_support::create_target_texture(
        &device,
        side,
        side,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    let mut renderer = Renderer::new(device, queue, target.format(), Default::default())?;
    let mut filled = 0;
    for (angle, yaw) in [0., 0.7, -0.7, 1.5, -1.5].into_iter().enumerate() {
        let mut frames = Vec::new();
        for auto in [false, true] {
            for (&id, &edge) in ids.iter().zip(&edges) {
                scene.entity_mut(id).unwrap().terrain_plate_edges =
                    if auto { edge } else { Default::default() };
            }
            renderer.render(
                &target.create_view(&Default::default()),
                &scene,
                &assets,
                RenderFrame {
                    viewport: [side; 2],
                    camera: Camera {
                        yaw,
                        pitch: 0.72,
                        zoom: 2.4,
                        ..Default::default()
                    },
                    options: ModelRenderOptions {
                        debug_mode: ModelDebugMode::Uv0,
                        ..Default::default()
                    },
                },
            )?;
            frames.push(test_support::read_texture_rgba(
                renderer.context(),
                &target,
                side,
                side,
            )?);
        }
        record_comparison(&format!("neighbors{angle}"), &frames[0], &frames[1], side)?;
        let delta = changed(&frames[0], &frames[1]);
        let background = &frames[0][..4];
        let holes = frames
            .iter()
            .map(|f| f.chunks_exact(4).filter(|p| *p == background).count())
            .collect::<Vec<_>>();
        eprintln!("neighbor delta {delta} background {holes:?}");
        assert!(delta > 10 && holes[1] <= holes[0]);
        filled += holes[0] - holes[1];
    }
    assert!(filled > 0);
    Ok(())
}
