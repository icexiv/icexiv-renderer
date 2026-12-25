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

#[test]
fn terrain_shpk_routes_to_bg_family_and_encodes_splat_params() {
    use crate::assets::model::{
        MaterialShaderFamily, TerrainSplatParams, material_shader_family,
    };
    assert_eq!(material_shader_family(Some("terrain.shpk")), MaterialShaderFamily::Bg);
    assert_eq!(
        material_shader_family(Some("shader/sm5/shpk/terrain.shpk")),
        MaterialShaderFamily::Bg
    );
    let mut mat = crate::render::model::material::fallback_material();
    mat.shader_package_name = Some("terrain.shpk".to_string());
    assert_eq!(
        MaterialLayoutKind::for_material(Some(&mat)),
        MaterialLayoutKind::EnvironmentBg(BgMap::Secondary)
    );
    let prepared = crate::assets::model::prepare_model_for_render(&crate::assets::model::ModelData {
        bounds: Default::default(),
        materials: vec![mat.clone()],
        textures: Vec::new(),
        meshes: vec![test_mesh("normal", 1.0)],
    })
    .meshes[0]
        .prepared_material;
    assert_eq!(prepared.shader_family, MaterialShaderFamily::Bg);
    assert_eq!(crate::render::model::material::material_detail_params(&mat, prepared)[3], 0.0);
    mat.terrain_splat = Some(TerrainSplatParams {
        layer_count: 4,
        tile_scale: 6.0,
        macro_normal_strength: 0.85,
        far_blend_range: [40.0, 120.0],
    });
    assert_eq!(crate::render::model::material::material_detail_params(&mat, prepared)[3], 4.0);
    assert_eq!(
        crate::render::model::material::material_detail_color_uv_scale(&mat),
        [6.0, 6.0, 40.0, 120.0]
    );
    assert!((crate::render::model::material::material_detail_color_strength(&mat)[0] - 0.85).abs() < 1e-6);
    mat.terrain_splat.as_mut().unwrap().layer_count = 8;
    assert_eq!(crate::render::model::material::material_detail_params(&mat, prepared)[3], 8.0);
}

#[test]
fn gpu_terrain_multilayer_and_macro_normal_regression() -> Result<()> {
    use crate::assets::model::{
        ModelTexture, ModelTextureKind, ModelTextureTexelLayout, TerrainPlateEdges,
        TerrainSplatParams,
    };
    test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);

    // 1. Load real retail c1w3 housing terrain chunk and verify terrain.shpk routing parity.
    const C1W3_LND: &str = "bg/ffxiv/cos_c1/hou/c1w3/bgparts/c1w3_t0_lnd01.mdl";
    let mut c1w3 = load_exact_model(&mut game, C1W3_LND.into(), Default::default(), 1)?;
    for mat in &mut c1w3.materials {
        if mat.shader_package_name.as_deref() == Some("bg.shpk") {
            mat.shader_package_name = Some("terrain.shpk".to_string());
        }
    }
    assert!(
        c1w3.materials
            .iter()
            .any(|m| m.shader_package_name.as_deref() == Some("terrain.shpk"))
    );

    // 2. Load real retail r2f1 terrain plate (0186.mdl, with real TEXCOORD5 seam weights)
    //    and attach an 8-layer detail diffuse/normal array + plate macro normal.
    let mut plate = load_fixture(&mut game, PLATE)?;
    plate.meshes.retain(|m| m.lod.level == 1 && m.part_index == 9);
    assert!(!plate.meshes.is_empty());

    // Build deterministic 8-layer 16x16 diffuse & normal texture arrays (height in normal.a,
    // roughness in normal.b, distinct albedo hues and micro-normal slopes per layer).
    const TEX_SIDE: u16 = 16;
    const LAYERS: u16 = 8;
    let layer_rgb: [[u8; 3]; 8] = [
        [72, 138, 62],   // L0: meadow grass
        [152, 128, 92],  // L1: dry dirt
        [118, 122, 128], // L2: slate rock
        [196, 178, 132], // L3: coastal sand
        [218, 224, 232], // L4: alpine snow
        [124, 84, 58],   // L5: wet mud
        [86, 114, 96],   // L6: moss stone
        [176, 108, 72],  // L7: ochre cliff
    ];
    let mut diffuse_bytes = Vec::with_capacity((TEX_SIDE as usize) * (TEX_SIDE as usize) * (LAYERS as usize) * 4);
    let mut normal_bytes = Vec::with_capacity((TEX_SIDE as usize) * (TEX_SIDE as usize) * (LAYERS as usize) * 4);
    for layer in 0..LAYERS as usize {
        let rgb = layer_rgb[layer];
        for y in 0..TEX_SIDE as u32 {
            for x in 0..TEX_SIDE as u32 {
                let checker = (((x / 4) + (y / 4) + layer as u32) & 1) as i16;
                let shade = if checker == 0 { 10i16 } else { -10i16 };
                diffuse_bytes.extend_from_slice(&[
                    (rgb[0] as i16 + shade).clamp(0, 255) as u8,
                    (rgb[1] as i16 + shade).clamp(0, 255) as u8,
                    (rgb[2] as i16 + shade).clamp(0, 255) as u8,
                    255,
                ]);
                let nx = (128 + ((layer as i32 % 4) - 1) * 18 + if checker == 0 { 12 } else { -12 }).clamp(16, 240) as u8;
                let ny = (128 + ((layer as i32 / 4) * 2 - 1) * 18).clamp(16, 240) as u8;
                let rough = (140 + (layer as u8) * 12).min(245);
                let height = (150i16 + if checker == 0 { 60 } else { -30 }).clamp(32, 255) as u8;
                normal_bytes.extend_from_slice(&[nx, ny, rough, height]);
            }
        }
    }
    // Plate-scale macro normal with low-frequency undulation across UV0.
    let mut macro_normal_bytes = Vec::with_capacity((TEX_SIDE as usize) * (TEX_SIDE as usize) * 4);
    for y in 0..TEX_SIDE as u32 {
        for x in 0..TEX_SIDE as u32 {
            let fx = (x as f32 / TEX_SIDE as f32) * std::f32::consts::TAU;
            let fy = (y as f32 / TEX_SIDE as f32) * std::f32::consts::TAU;
            let nx = (128.0 + 72.0 * fx.sin()).clamp(16.0, 240.0) as u8;
            let ny = (128.0 + 72.0 * fy.cos()).clamp(16.0, 240.0) as u8;
            macro_normal_bytes.extend_from_slice(&[nx, ny, 255, 255]);
        }
    }
    let diff_tex = ModelTexture {
        path: "synthetic/terrain_detail_diffuse_8layer.tex".into(),
        kind: ModelTextureKind::DetailDiffuseArray,
        texel_layout: ModelTextureTexelLayout::Standard,
        width: TEX_SIDE,
        height: TEX_SIDE * LAYERS,
        array_size: LAYERS,
        array_layer_height: TEX_SIDE,
        cube_mips: Vec::new(),
        rgba: diffuse_bytes,
        rgba_f32: None,
        bc: None,
    };
    let diff_idx = if let Some(idx) = plate
        .textures
        .iter()
        .position(|t| t.kind == ModelTextureKind::DetailDiffuseArray)
    {
        plate.textures[idx] = diff_tex;
        idx
    } else {
        let idx = plate.textures.len();
        plate.textures.push(diff_tex);
        idx
    };
    let norm_tex = ModelTexture {
        path: "synthetic/terrain_detail_normal_8layer.tex".into(),
        kind: ModelTextureKind::DetailNormalArray,
        texel_layout: ModelTextureTexelLayout::Standard,
        width: TEX_SIDE,
        height: TEX_SIDE * LAYERS,
        array_size: LAYERS,
        array_layer_height: TEX_SIDE,
        cube_mips: Vec::new(),
        rgba: normal_bytes,
        rgba_f32: None,
        bc: None,
    };
    let norm_idx = if let Some(idx) = plate
        .textures
        .iter()
        .position(|t| t.kind == ModelTextureKind::DetailNormalArray)
    {
        plate.textures[idx] = norm_tex;
        idx
    } else {
        let idx = plate.textures.len();
        plate.textures.push(norm_tex);
        idx
    };
    let macro_idx = plate.textures.len();
    plate.textures.push(ModelTexture {
        path: "synthetic/terrain_macro_normal.tex".into(),
        kind: ModelTextureKind::Normal,
        texel_layout: ModelTextureTexelLayout::Standard,
        width: TEX_SIDE,
        height: TEX_SIDE,
        array_size: 1,
        array_layer_height: 0,
        cube_mips: Vec::new(),
        rgba: macro_normal_bytes,
        rgba_f32: None,
        bc: None,
    });

    // Paint smooth 8-layer vertex weights across the plate's world XZ span (COLOR0 = L0..3, COLOR1 = L4..7).
    let (mut min_x, mut max_x, mut min_z, mut max_z) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for v in plate.meshes.iter().flat_map(|m| &m.vertices) {
        min_x = min_x.min(v.position[0]);
        max_x = max_x.max(v.position[0]);
        min_z = min_z.min(v.position[2]);
        max_z = max_z.max(v.position[2]);
    }
    let span_x = (max_x - min_x).max(1.0);
    let span_z = (max_z - min_z).max(1.0);
    for v in plate.meshes.iter_mut().flat_map(|m| &mut m.vertices) {
        let u = ((v.position[0] - min_x) / span_x).clamp(0.0, 1.0);
        let w = ((v.position[2] - min_z) / span_z).clamp(0.0, 1.0);
        let band = (u * 3.0 + w * 4.0).clamp(0.0, 7.0);
        let mut weights = [0.0f32; 8];
        for (k, slot) in weights.iter_mut().enumerate() {
            let d = (band - k as f32).abs();
            *slot = (1.0 - d).max(0.0);
        }
        v.color = [weights[0], weights[1], weights[2], weights[3]];
        v.color1 = Some([weights[4], weights[5], weights[6], weights[7]]);
    }

    let slot = plate.meshes[0].material_slot;
    plate.materials[slot].shader_package_name = Some("terrain.shpk".into());
    plate.materials[slot].normal_texture = Some(macro_idx);
    plate.materials[slot].texture_arrays.detail_diffuse = Some(diff_idx);
    plate.materials[slot].texture_arrays.detail_normal = Some(norm_idx);

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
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
    let mut ctx = ModelRenderContext::new(device, queue, format);

    let mut render_plate = |model: &crate::assets::model::LoadedModel,
                            edges: TerrainPlateEdges,
                            zoom: f32|
     -> Result<Vec<u8>> {
        let mut gpu = ctx.create_model(
            model,
            PreparedModelOptions {
                component_preview_layout: false,
                ..Default::default()
            },
        );
        gpu.set_terrain_plate_edges(&ctx, edges);
        ctx.render_scene(
            &[&gpu],
            &view,
            &depth,
            [SIDE; 2],
            0.4,
            0.78,
            zoom,
            [0.0; 2],
            ModelRenderOptions {
                lod_override: Some(model.meshes[0].lod.level),
                bloom: false,
                ..Default::default()
            },
            None,
            &[],
            &[],
        );
        Ok(test_support::read_texture_rgba(&ctx, &target, SIDE, SIDE)?)
    };

    // Baseline single-layer (no splat) vs 4-layer vs 8-layer + macro normal vs no macro vs far blend vs seam shift.
    let mut baseline_plate = plate.clone();
    baseline_plate.materials[slot].terrain_splat = None;
    let img_before = render_plate(&baseline_plate, TerrainPlateEdges::default(), 2.2)?;

    let mut plate_4 = plate.clone();
    plate_4.materials[slot].terrain_splat = Some(TerrainSplatParams {
        layer_count: 4,
        tile_scale: 4.0,
        macro_normal_strength: 1.0,
        far_blend_range: [200.0, 400.0],
    });
    let img_4 = render_plate(&plate_4, TerrainPlateEdges::default(), 2.2)?;

    let mut plate_8 = plate.clone();
    plate_8.materials[slot].terrain_splat = Some(TerrainSplatParams {
        layer_count: 8,
        tile_scale: 4.0,
        macro_normal_strength: 1.0,
        far_blend_range: [200.0, 400.0],
    });
    let img_8 = render_plate(&plate_8, TerrainPlateEdges::default(), 2.2)?;

    let mut plate_8_nomacro = plate_8.clone();
    plate_8_nomacro.materials[slot].terrain_splat.as_mut().unwrap().macro_normal_strength = 0.0;
    let img_8_nomacro = render_plate(&plate_8_nomacro, TerrainPlateEdges::default(), 2.2)?;

    let mut plate_8_far = plate_8.clone();
    plate_8_far.materials[slot].terrain_splat.as_mut().unwrap().far_blend_range = [1.0, 3.0];
    let img_8_far = render_plate(&plate_8_far, TerrainPlateEdges::default(), 2.2)?;

    let img_8_seam = render_plate(
        &plate_8,
        TerrainPlateEdges {
            x: [6.0, -6.0, 0.0, 0.0],
            z: [0.0, 0.0, 6.0, -6.0],
            normal_bias: 0.4,
        },
        2.2,
    )?;

    // Also render real retail c1w3 terrain.shpk chunk!
    let img_c1w3_terrain = render_plate(&c1w3, TerrainPlateEdges::default(), 3.0)?;
    let mut c1w3_unknown = c1w3.clone();
    for mat in &mut c1w3_unknown.materials {
        mat.shader_package_name = Some("unknown_legacy.shpk".into());
    }
    let img_c1w3_unknown = render_plate(&c1w3_unknown, TerrainPlateEdges::default(), 3.0)?;

    let d_before_4 = changed(&img_before, &img_4);
    let d_4_8 = changed(&img_4, &img_8);
    let d_macro = changed(&img_8, &img_8_nomacro);
    let d_far = changed(&img_8, &img_8_far);
    let d_seam = changed(&img_8, &img_8_seam);
    let d_c1w3 = changed(&img_c1w3_unknown, &img_c1w3_terrain);
    eprintln!(
        "TERRAIN_MULTILAYER before->4L={d_before_4} 4L->8L={d_4_8} macro_normal={d_macro} far_blend={d_far} texcoord5_seam={d_seam} c1w3_terrain_shpk={d_c1w3}"
    );
    assert!(d_before_4 > 500, "4-layer splat must visibly differentiate terrain: {d_before_4}");
    assert!(d_4_8 > 500, "8-layer splat must visibly add upper 4 layers: {d_4_8}");
    assert!(d_macro > 500, "macro normal RNM must visibly affect lighting: {d_macro}");
    assert!(d_far > 500, "far-field blend must transition toward macro: {d_far}");
    assert!(d_seam > 20, "TEXCOORD5 plate seam offset must remain active: {d_seam}");
    assert!(d_c1w3 > 500, "c1w3 terrain.shpk must render via Bg pipeline: {d_c1w3}");

    if let Some(dir) = std::env::var_os("XIV_WORLD_VERIFY_DIR") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir)?;
        image::save_buffer(
            dir.join("d2_terrain_before_single.png"),
            &img_before,
            SIDE,
            SIDE,
            image::ColorType::Rgba8,
        )?;
        image::save_buffer(
            dir.join("d2_terrain_after_8layer_macro.png"),
            &img_8,
            SIDE,
            SIDE,
            image::ColorType::Rgba8,
        )?;
        image::save_buffer(
            dir.join("d2_terrain_c1w3_before_unknown.png"),
            &img_c1w3_unknown,
            SIDE,
            SIDE,
            image::ColorType::Rgba8,
        )?;
        image::save_buffer(
            dir.join("d2_terrain_c1w3_after_terrain_shpk.png"),
            &img_c1w3_terrain,
            SIDE,
            SIDE,
            image::ColorType::Rgba8,
        )?;
    }
    Ok(())
}
