use super::*;
use crate::assets::{
    SqPackResource,
    loaders::{EquipmentModelLoadRequest, load_equipment_model_from_resource},
};
use crate::render::{ModelData, test_support as gpu};
use crate::scene::world_environment::WorldEnvironment;
use anyhow::Result;

const SIDE: u32 = 192;

struct Capture {
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: wgpu::Texture,
    depth: wgpu::TextureView,
}

impl Capture {
    fn new() -> Result<Self> {
        gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
        let adapter =
            pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
        eprintln!("GPU {:?}", adapter.get_info().name);
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: ModelRenderContext::required_limits(adapter.limits()),
                ..Default::default()
            }))?;
        let target =
            gpu::create_target_texture(&device, SIDE, SIDE, wgpu::TextureFormat::Rgba8UnormSrgb);
        let depth =
            gpu::create_depth_texture(&device, SIDE, SIDE, 1).create_view(&Default::default());
        Ok(Self {
            device,
            queue,
            target,
            depth,
        })
    }
    fn renderer(&self, model: &impl ModelRenderData) -> ModelRenderer {
        self.renderer_with_samples(model, 1)
    }
    fn renderer_with_samples(&self, model: &dyn ModelRenderData, samples: u32) -> ModelRenderer {
        ModelRenderer::new_with_skeleton_and_prepared_options_and_msaa(
            self.device.clone(),
            self.queue.clone(),
            self.target.format(),
            model,
            Default::default(),
            None,
            samples,
        )
    }
    fn render(
        &self,
        renderer: &mut ModelRenderer,
        yaw: f32,
        options: ModelRenderOptions,
        name: &str,
    ) -> Result<Vec<u8>> {
        renderer.render_to(
            &self.target.create_view(&Default::default()),
            &self.depth,
            [SIDE; 2],
            yaw,
            0.,
            2.8,
            [0.; 2],
            options,
            None,
        );
        self.read(renderer.context(), name)
    }
    fn read(&self, ctx: &ModelRenderContext, name: &str) -> Result<Vec<u8>> {
        let rgba = gpu::read_texture_rgba(ctx, &self.target, SIDE, SIDE)?;
        if let Some(dir) = std::env::var_os("XIV_PIPELINE_IMAGES") {
            image::save_buffer(
                std::path::Path::new(&dir).join(format!("{name}.png")),
                &rgba,
                SIDE,
                SIDE,
                image::ColorType::Rgba8,
            )?;
        }
        Ok(rgba)
    }
}

fn changed(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(a, b)| a[..3] != b[..3])
        .count()
}

pub(in crate::render::model) fn layers() -> ModelData {
    let mut model = ModelData {
        bounds: Default::default(),
        meshes: vec![],
        materials: vec![],
        textures: vec![],
    };
    for (slot, (z, color)) in [
        (0., [0., 1., 0.]),
        (0.2, [1., 0., 0.]),
        (-0.2, [0., 0., 1.]),
    ]
    .into_iter()
    .enumerate()
    {
        let mut mesh = crate::render::model::tests::test_mesh("normal", 0.);
        mesh.material_slot = slot;
        mesh.material_index = slot as u16;
        for v in &mut mesh.vertices {
            v.position[2] = z;
            v.normal = [0., 0., 1.];
        }
        let mut mat = fallback_material();
        mat.render_mode = MaterialRenderMode::Transparent;
        mat.alpha_mode = MaterialAlphaMode::Blend;
        mat.render_backfaces = true;
        mat.slot = slot;
        mat.opacity = 0.5;
        mat.emissive_color = color;
        model.materials.push(mat);
        model.meshes.push(mesh);
    }
    model
}

fn retail_gauze(game: &mut SqPackResource) -> Result<crate::assets::LoadedModel> {
    load_equipment_model_from_resource(
        game,
        &EquipmentModelLoadRequest {
            item_id: 0,
            item_name: "gauze".into(),
            model_main: 6242 | (1 << 16),
            model_sub: 0,
            equip_slot_category: 4,
            race_id: 101,
            stain_ids: [0; 2],
        },
    )
}

#[test]
fn gpu_character_alpha_split_at_grazing_angles_and_translucent_edges() -> Result<()> {
    let mut capture = Capture::new()?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let coat = load_equipment_model_from_resource(
        &mut game,
        &EquipmentModelLoadRequest {
            item_id: 50745,
            item_name: "fur coat".into(),
            model_main: 66504,
            model_sub: 0,
            equip_slot_category: 4,
            race_id: 101,
            stain_ids: [0; 2],
        },
    )?;
    assert!(coat.materials.iter().any(has_character_alpha_split));
    for samples in [1, 4] {
        capture.depth = gpu::create_depth_texture(&capture.device, SIDE, SIDE, samples)
            .create_view(&Default::default());
        let renderer = |data: &dyn ModelRenderData| capture.renderer_with_samples(data, samples);
        let mut model = renderer(&coat);
        assert!(
            model.instance.shared_asset().material_bind_groups.len() <= 2,
            "#50745 top shares 2 materials across submeshes, got {} bind groups",
            model.instance.shared_asset().material_bind_groups.len()
        );
        for weighted_oit in [false, true] {
            let options = ModelRenderOptions {
                weighted_oit,
                msaa_samples: samples,
                ..Default::default()
            };
            model.context.capture_surface_draws(true);
            for angle in 5..=20 {
                model.render_to(
                    &capture.target.create_view(&Default::default()),
                    &capture.depth,
                    [SIDE; 2],
                    -(angle as f32) / 100.,
                    -1.28,
                    1.540335,
                    [0.; 2],
                    options,
                    None,
                );
                let trans_draws = model
                    .context
                    .surface_draws()
                    .iter()
                    .filter(|d| d.sorted)
                    .count();
                assert!(
                    trans_draws <= 2,
                    "#50745 solo transparent draws must stay collapsed (got {trans_draws}, oit={weighted_oit})"
                );
                if weighted_oit {
                    let lods = vec![model.instance.select_lods(glam::Vec3::Z * 2.0, None)];
                    let plan = sorted_scene_transparent_draws(
                        &[&model.instance],
                        &lods,
                        -glam::Vec3::Z,
                        options,
                    );
                    assert!(
                        plan.indices[0].is_empty(),
                        "Weighted OIT must skip dynamic transparent index buffer uploads"
                    );
                    assert!(
                        !plan.draws.is_empty() && plan.draws.iter().all(|d| d.static_indices),
                        "Weighted OIT draws must use static pre-packed indices"
                    );
                }
                let name = format!("fur-{samples}x-oit-{weighted_oit}-{angle}");
                let pixels = capture.read(model.context(), &name)?;
                // Both windows are inside the light lining at the centroid-order flip.
                for (x, y) in [(46, 119), (131, 132)] {
                    let reds = (y..y + 5)
                        .flat_map(|row| (x..x + 8).map(move |col| row * SIDE as usize + col))
                        .map(|i| pixels[4 * i]);
                    assert!(reds.clone().all(|r| r >= 30), "{name} dark triangle at {x},{y}");
                    assert!(reds.max().unwrap() > 100, "{name} missing lining at {x},{y}");
                }
            }

            // A double-sided fringe at A=0.25, T=0.5 should composite exactly
            // like a regular 50% blend over the other two transparent layers.
            let fringe = |alpha, threshold| {
                let mut data = layers();
                let m = &mut data.materials[1];
                m.shader_package_name = Some("character.shpk".into());
                m.opacity = 1.;
                m.alpha_threshold = threshold;
                for v in &mut data.meshes[1].vertices {
                    v.color[3] = alpha;
                }
                renderer(&data)
            };
            let actual = capture.render(&mut fringe(0.25, 0.5), 0., options, "fringe")?;
            let reference = capture.render(&mut fringe(0.5, 0.), 0., options, "blend")?;
            let solid = capture.render(&mut fringe(1., 0.5), 0., options, "core")?;
            let near_opaque = capture.render(&mut fringe(0.99, 0.5), 0., options, "near-opaque")?;
            assert_eq!(changed(&solid, &near_opaque), 0);
            assert_eq!(changed(&actual, &reference), 0);
            assert!(changed(&actual, &solid) > 100);
        }
    }
    Ok(())
}

#[test]
fn gpu_transparent_layers_reverse_with_view_and_retail_gauze() -> Result<()> {
    let capture = Capture::new()?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let equipment = retail_gauze(&mut game)?;
    assert!(
        equipment
            .materials
            .iter()
            .any(|m| m.shader_package_name.as_deref() == Some("charactertransparency.shpk"))
    );
    for (label, mut renderer) in [
        ("layers", capture.renderer(&layers())),
        ("gauze", capture.renderer(&equipment)),
    ] {
        let mut sorted = Vec::new();
        for (view, yaw) in [("front", 0.), ("back", std::f32::consts::PI)] {
            sorted.push(capture.render(
                &mut renderer,
                yaw,
                Default::default(),
                &format!("{label}-{view}-sorted"),
            )?);
        }
        // Feed identical depths to the stable production queue, giving a submission-order control.
        for batch in &mut Arc::get_mut(&mut renderer.instance.asset)
            .unwrap()
            .draw_batches
        {
            for t in &mut batch.transparent_triangles {
                t.center = [0.; 3];
            }
        }
        for ((view, yaw), pixels) in [("front", 0.), ("back", std::f32::consts::PI)]
            .into_iter()
            .zip(sorted)
        {
            let control = capture.render(
                &mut renderer,
                yaw,
                Default::default(),
                &format!("{label}-{view}-submission"),
            )?;
            let diff = changed(&pixels, &control);
            eprintln!("{label} {view} changed {diff}");
            assert!(diff > 10);
            if label == "layers" {
                // This patch lies inside all three triangles in both camera poses.
                // Alpha-over must weight the near layer most and the far layer least.
                for y in 120..130 {
                    for x in 91..101 {
                        let i = 4 * (y * SIDE as usize + x);
                        let (r, g, b) = (pixels[i], pixels[i + 1], pixels[i + 2]);
                        assert!(if view == "front" {
                            r > g && g > b
                        } else {
                            b > g && g > r
                        });
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
fn gpu_shirogane_second_fog_and_sunward_scatter() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let weather = WorldEnvironment::from_lvb(
        &mut game,
        "bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb",
        0,
        0,
        4,
    )?
    .sample(61200.)?;
    let fog = weather.height_fog.unwrap();
    assert_eq!(
        (
            fog.second_density_percent,
            fog.second_height_delta,
            fog.second_height_falloff
        ),
        (0.8, 10., 5.)
    );
    assert!(fog.directional_color.max_element() > 0.);
    let mut model = layers();
    model.meshes.truncate(1);
    model.materials = vec![fallback_material()];
    model.materials[0].render_backfaces = true;
    for v in &mut model.meshes[0].vertices {
        v.position = [
            0.,
            (v.position[1] - 0.5) * 100.,
            (v.position[0] - 0.5) * 100.,
        ];
    }
    let capture = Capture::new()?;
    let mut renderer = capture.renderer(&model);
    for (view, yaw) in [
        ("sunward", std::f32::consts::FRAC_PI_2),
        ("away", -std::f32::consts::FRAC_PI_2),
    ] {
        let mut frames = Vec::new();
        for mode in ["primary", "second", "scatter"] {
            let mut sample = weather;
            let f = sample.height_fog.as_mut().unwrap();
            if mode == "primary" {
                f.second_density_percent = 0.;
            }
            if mode != "scatter" {
                f.directional_color = glam::Vec3::ZERO;
            }
            frames.push(capture.render(
                &mut renderer,
                yaw,
                ModelRenderOptions {
                    weather: Some(sample),
                    ..Default::default()
                },
                &format!("fog-{view}-{mode}"),
            )?);
        }
        let second = changed(&frames[0], &frames[1]);
        let scatter = changed(&frames[1], &frames[2]);
        eprintln!("fog {view} second {second} scatter {scatter}");
        assert!(second > 100);
        if view == "sunward" {
            assert!(scatter > 100);
        } else {
            assert_eq!(scatter, 0);
        }
    }
    Ok(())
}

#[test]
fn gpu_declarative_two_entity_updates_and_three_clocks() -> Result<()> {
    use crate::prelude::*;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let mut doc = SceneDocument::default();
    let scroll = EntityAssetSpec::Chara {
        model_id: 153,
        base_id: 4,
        variant_id: Some(1),
        chara_kind: Some("monster".into()),
        is_demihuman: None,
        model: None,
        animation: None,
    };
    let weapon = EntityAssetSpec::Weapon {
        model_main: (5004u64 | (8 << 16) | (4 << 32)).to_string(),
        model_sub: None,
        stain_ids: None,
        item_id: None,
        model: None,
        resident: true,
        animation: None,
        hidden_attributes: Vec::new(),
    };
    for (name, x, asset) in [("scroll", -1., scroll), ("weapon", 1., weapon)] {
        doc.entities.push(SceneEntityDoc {
            optics: None,
            id: name.into(),
            transform: Some(glam::Mat4::from_translation(glam::Vec3::X * x).to_cols_array()),
            asset: Some(asset),
            variants: None,
            motion: None,
        });
    }
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let mut ids = std::collections::HashMap::new();
    for instance in compile_scene_document(&doc, None)?.instances {
        let bundle = EntityBundle::load(&mut game, &instance.asset, None)?;
        let id = scene.spawn(
            &mut assets,
            EntitySpec {
                name: Some(instance.id.clone()),
                transform: glam::Mat4::from_cols_array(&instance.transform.unwrap()),
                ..Default::default()
            },
            bundle,
        )?;
        ids.insert(instance.id, id);
    }
    assert!(
        scene
            .resident_mounts(ids["weapon"])
            .is_some_and(|m| !m.attachments.is_empty())
    );
    let capture = Capture::new()?;
    let mut renderer = Renderer::new(
        capture.device.clone(),
        capture.queue.clone(),
        capture.target.format(),
        Default::default(),
    )?;
    let frame = RenderFrame {
        camera: Camera {
            zoom: 2.8,
            ..Default::default()
        },
        viewport: [SIDE; 2],
        ..Default::default()
    };
    let mut render = |scene: &Scene, name, effects| -> Result<Vec<u8>> {
        let mut frame = frame;
        frame.options.vfx_enabled = effects;
        renderer.render(
            &capture.target.create_view(&Default::default()),
            scene,
            &assets,
            frame,
        )?;
        capture.read(renderer.context(), name)
    };
    scene.advance(&assets, 0.)?;
    let initial = render(&scene, "graph-initial", false)?;
    doc.entities[1].transform =
        Some(glam::Mat4::from_translation(glam::vec3(0.5, 1., 0.)).to_cols_array());
    for instance in compile_scene_document(&doc, None)?.instances {
        scene.set_transform(
            ids[&instance.id],
            glam::Mat4::from_cols_array(&instance.transform.unwrap()),
        )?;
    }
    scene.advance(&assets, 0.)?;
    let moved = render(&scene, "graph-updated", false)?;
    scene.advance_with_effects(&assets, 1. / 120., false)?;
    assert_eq!((scene.clock().host_tick, scene.clock().tick), (0, 0));
    assert_eq!(scene.clock().material_seconds, 1. / 120.);
    for _ in 0..5 {
        scene.advance_with_effects(&assets, 0.1, false)?;
    }
    assert_eq!((scene.clock().host_tick, scene.clock().tick), (30, 0));
    let material = render(&scene, "graph-material", false)?;
    scene.step_ticks(&assets, 30)?;
    assert_eq!((scene.clock().host_tick, scene.clock().tick), (60, 30));
    let base = render(&scene, "graph-tick30-no-vfx", false)?;
    let vfx = render(&scene, "graph-tick30-vfx", true)?;
    let diffs = [
        changed(&initial, &moved),
        changed(&moved, &material),
        changed(&base, &vfx),
    ];
    eprintln!("graph update, material-only playback, resident effects pixels: {diffs:?}");
    assert!(diffs.iter().all(|n| *n > 10));
    Ok(())
}

#[test]
fn retail_volume_lut_matches_cpu_lattice_in_compose_pass() -> Result<()> {
    use crate::prelude::*;
    let capture = Capture::new()?;
    let mut assets = Assets::new();
    let mut scene = Scene::new();
    scene.add_entity(EntitySpec {
        model: assets.insert_model(layers()),
        ..Default::default()
    })?;
    scene.advance(&assets, 0.)?;
    let target = capture.target.create_view(&Default::default());
    let mut renderer = Renderer::new(
        capture.device.clone(),
        capture.queue.clone(),
        capture.target.format(),
        Default::default(),
    )?;
    let frame = RenderFrame {
        viewport: [SIDE; 2],
        camera: Camera {
            zoom: 2.8,
            ..Default::default()
        },
        options: ModelRenderOptions {
            color_grade_strength: 1.,
            ..Default::default()
        },
    };
    let draw = |renderer: &mut Renderer, name| -> Result<Vec<u8>> {
        renderer.render(&target, &scene, &assets, frame)?;
        capture.read(renderer.context(), name)
    };
    let base = draw(&mut renderer, "lut-off")?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let path = "common/graphics/texture/-output_lut_p.tex";
    pollster::block_on(renderer.load_color_lut(&SyncResource::new(&mut game), path))?;
    let from_tex = draw(&mut renderer, "lut-volume")?;
    let bytes = game.read(path)?;
    assert_eq!(bytes.len(), 80 + 16 * 16 * 16 * 4);
    let rgb = bytes[80..]
        .chunks_exact(4)
        .map(|p| [p[2], p[1], p[0]])
        .collect();
    renderer.set_color_lut(Some(ColorLut::new(16, rgb)?));
    let cpu = draw(&mut renderer, "lut-cpu")?;
    assert!(from_tex == cpu);
    eprintln!(
        "retail compose LUT changed {} pixels",
        changed(&base, &from_tex)
    );
    assert!(changed(&base, &from_tex) > 10);
    Ok(())
}

#[test]
fn gpu_posed_gauze_depth_matches_deformed_vertex_reference() -> Result<()> {
    let capture = Capture::new()?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let equipment = retail_gauze(&mut game)?;
    let skeleton = crate::assets::load::load_skeleton_sync(
        &mut game,
        "chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb",
    )?;
    let options = PreparedModelOptions::default();
    let flat =
        flatten_model_with_options_and_skeleton(&equipment, options.clone(), Some(&skeleton));
    let mut renderer = ModelRenderer::new_with_skeleton_and_prepared_options(
        capture.device.clone(),
        capture.queue.clone(),
        capture.target.format(),
        &equipment,
        options,
        Some(&skeleton),
    );
    let turn = glam::Mat4::from_rotation_y(2.9);
    let palette: Vec<_> = renderer
        .instance
        .joint_names()
        .iter()
        .map(|name| {
            if name.contains("ude") || name.contains("hiji") {
                turn * glam::Mat4::from_rotation_x(0.75)
            } else {
                turn
            }
        })
        .collect();
    assert!(palette.len() > 1);
    renderer.update_joint_matrices(
        &palette
            .iter()
            .map(glam::Mat4::to_cols_array)
            .collect::<Vec<_>>(),
    );
    let posed = capture.render(&mut renderer, 0., Default::default(), "gauze-posed")?;
    let batches = &mut Arc::get_mut(&mut renderer.instance.asset)
        .unwrap()
        .draw_batches;
    for batch in batches {
        batch.skin_centers = None;
    }
    let stale = capture.render(&mut renderer, 0., Default::default(), "gauze-bind")?;
    // Independent oracle: deform each original indexed vertex, then average.
    let batches = &mut Arc::get_mut(&mut renderer.instance.asset)
        .unwrap()
        .draw_batches;
    for tri in batches
        .iter_mut()
        .flat_map(|b| &mut b.transparent_triangles)
    {
        let points = tri.indices.map(|i| {
            let v = &flat.vertices[i as usize];
            let mut sum = glam::Vec3::ZERO;
            let mut weight = 0.;
            for (j, w) in v
                .joints
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .zip(v.weights0.into_iter().chain(v.weights1))
            {
                weight += w;
                if let Some(matrix) = palette.get(j as usize) {
                    sum += matrix.transform_point3(v.position.into()) * w;
                }
            }
            sum / weight.max(0.000001)
        });
        tri.center = ((points[0] + points[1] + points[2]) / 3.).into();
    }
    let reference = capture.render(&mut renderer, 0., Default::default(), "gauze-reference")?;
    let stale_error = changed(&stale, &reference);
    let posed_error = changed(&posed, &reference);
    eprintln!("gauze bind/posed vs reference: {stale_error}/{posed_error} pixels");
    assert!(stale_error > 50 && posed_error < stale_error / 20);
    Ok(())
}

#[test]
fn gpu_shirogane_weather_transition_and_celestial_sky() -> Result<()> {
    let capture = Capture::new()?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let region = pollster::block_on(crate::scene::world_environment::RegionWeather::lookup(
        &crate::assets::SyncResource::new(&mut game),
        641,
        0,
    ))?;
    assert_eq!(region.lvb, "bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb");
    assert_eq!(region.weather_id, 2);
    for (utc, owner) in [(1399, 2), (1400, 4), (2800, 7), (4200, 2)] {
        let forecast = pollster::block_on(crate::scene::world_environment::RegionWeather::lookup(
            &crate::assets::SyncResource::new(&mut game),
            641,
            utc,
        ))?;
        assert_eq!(forecast.weather_id, owner);
    }
    let current = WorldEnvironment::from_lvb(&mut game, &region.lvb, 0, 0, region.weather_id)?;
    assert!(
        current
            .sample(region.eorzea_seconds)?
            .direction
            .is_normalized()
    );
    let clear = WorldEnvironment::from_lvb(&mut game, &region.lvb, 0, 0, 1)?;
    let fog = WorldEnvironment::from_lvb(&mut game, &region.lvb, 0, 0, 4)?;
    let mut renderer = capture.renderer(&retail_gauze(&mut game)?);
    let mut previous = None;
    for hour in [0, 6, 12, 18] {
        let seconds = (hour * 3600) as f32;
        let mut frames = Vec::new();
        for (weather, w) in [("clear", 0.), ("half", 0.5), ("fog", 1.)] {
            let sample = clear.transition(&fog, seconds, w)?;
            if w == 0. {
                assert_eq!(sample, clear.sample(seconds)?);
            }
            if w == 1. {
                assert_eq!(sample, fog.sample(seconds)?);
            }
            frames.push(capture.render(
                &mut renderer,
                0.,
                ModelRenderOptions {
                    weather: Some(sample),
                    ..Default::default()
                },
                &format!("sky-{hour}-{weather}"),
            )?);
            if hour == 0 && w == 0. {
                let mut no_stars = sample;
                no_stars.star_brightness = 0.;
                let stars = capture.render(
                    &mut renderer,
                    0.,
                    ModelRenderOptions {
                        weather: Some(no_stars),
                        ..Default::default()
                    },
                    "sky-no-stars",
                )?;
                let mut no_clouds = sample;
                no_clouds.cloud_cover = 0.;
                let clouds = capture.render(
                    &mut renderer,
                    0.,
                    ModelRenderOptions {
                        weather: Some(no_clouds),
                        ..Default::default()
                    },
                    "sky-no-clouds",
                )?;
                let star_delta = changed(&frames[0], &stars);
                let cloud_delta = changed(&frames[0], &clouds);
                eprintln!("isolated stars {star_delta}, clouds {cloud_delta}");
                assert!(star_delta > 10 && cloud_delta > 100);
            }
        }
        let a = changed(&frames[0], &frames[1]);
        let b = changed(&frames[1], &frames[2]);
        eprintln!("hour {hour} clear/half {a}, half/fog {b}");
        assert!(a > 1000 && b > 1000);
        if let Some(prior) = previous.replace(frames.remove(0)) {
            let day_delta = changed(&prior, previous.as_ref().unwrap());
            eprintln!("hour {hour} time delta {day_delta}");
            assert!(day_delta > 1000);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires XIV_ALLOW_GPU_TESTS=1 and native wgpu"]
fn lazy_pipelines_compile_only_used_variants_and_reuse_cache() -> Result<()> {
    let capture = Capture::new()?;
    let mut ctx = ModelRenderContext::new_with_msaa(
        capture.device.clone(),
        capture.queue.clone(),
        capture.target.format(),
        1,
    );

    // Fresh context must not eagerly compile any model/sky/post/refraction pipelines.
    assert_eq!(ctx.cached_model_pipeline_count(), 0);
    assert!(!ctx.has_sky_pipeline());
    assert!(!ctx.has_blur_pipeline());
    assert!(!ctx.has_compose_pipeline());
    assert!(!ctx.has_scene_effect_pipeline());
    assert_eq!(ctx.cached_refraction_pipeline_count(), 0);

    // 1) Opaque culled model: should lazily create only Opaque(cull=true) + blur + compose.
    let mut opaque_model = ModelData {
        bounds: Default::default(),
        materials: Vec::new(),
        textures: Vec::new(),
        meshes: Vec::new(),
    };
    let mut mesh = crate::render::model::tests::test_mesh("normal", 0.0);
    mesh.material_slot = 0;
    mesh.material_index = 0;
    let mut mat = fallback_material();
    mat.render_mode = MaterialRenderMode::Opaque;
    mat.alpha_mode = MaterialAlphaMode::Opaque;
    mat.render_backfaces = false;
    opaque_model.materials.push(mat);
    opaque_model.meshes.push(mesh);

    let opaque_instance = ctx.create_model(&opaque_model, PreparedModelOptions::default());
    let target_view = capture.target.create_view(&Default::default());
    ctx.render_scene(
        &[&opaque_instance],
        &target_view,
        &capture.depth,
        [SIDE; 2],
        0.0,
        0.0,
        2.8,
        [0.0; 2],
        ModelRenderOptions::default(),
        None,
        &[],
        &[],
    );
    let opaque_key = ModelPipelineKey::Surface {
        layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
        debug: false,
        blend: ModelPipelineBlend::Opaque,
        lightshaft: false,
        cull_backfaces: true,
        sample_count: 1,
    };
    let multiply_key = ModelPipelineKey::Surface {
        layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
        debug: false,
        blend: ModelPipelineBlend::Multiply,
        lightshaft: false,
        cull_backfaces: false,
        sample_count: 1,
    };
    let outline_key = ModelPipelineKey::Outline {
        layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
        sample_count: 1,
    };
    assert_eq!(ctx.optical_passes(), (false, false));
    assert_eq!(ctx.cached_model_pipeline_count(), 1);
    assert!(ctx.has_model_pipeline(opaque_key));
    assert!(!ctx.has_model_pipeline(multiply_key));
    assert!(!ctx.has_model_pipeline(outline_key));
    assert!(!ctx.has_sky_pipeline());
    assert!(!ctx.has_scene_effect_pipeline());
    assert!(ctx.has_blur_pipeline());
    assert!(ctx.has_compose_pipeline());
    assert_eq!(ctx.cached_refraction_pipeline_count(), 0);

    // Subsequent frame reuses cached pipelines without creating more.
    ctx.render_scene(
        &[&opaque_instance],
        &target_view,
        &capture.depth,
        [SIDE; 2],
        0.5,
        0.0,
        2.8,
        [0.0; 2],
        ModelRenderOptions::default(),
        None,
        &[],
        &[],
    );
    assert_eq!(ctx.cached_model_pipeline_count(), 1);

    // 2) Multiply occlusion batch lazily compiles only the Multiply variant.
    let mut mult_model = opaque_model.clone();
    mult_model.materials[0].shader_package_name = Some("characterocclusion.shpk".into());
    mult_model.materials[0].render_mode = MaterialRenderMode::Transparent;
    mult_model.materials[0].alpha_mode = MaterialAlphaMode::Blend;
    mult_model.materials[0].render_backfaces = true;
    let mult_instance = ctx.create_model(&mult_model, PreparedModelOptions::default());
    ctx.render_scene(
        &[&opaque_instance, &mult_instance],
        &target_view,
        &capture.depth,
        [SIDE; 2],
        0.0,
        0.0,
        2.8,
        [0.0; 2],
        ModelRenderOptions::default(),
        None,
        &[],
        &[],
    );
    assert_eq!(ctx.cached_model_pipeline_count(), 2);
    assert!(ctx.has_model_pipeline(multiply_key));
    assert!(!ctx.has_model_pipeline(outline_key));
    assert_eq!(ctx.cached_refraction_pipeline_count(), 0);

    // 3) Refracting glass batch lazily compiles only 1 refraction pipeline (not all 6).
    let mut glass_model = opaque_model.clone();
    glass_model.materials[0].shader_package_name = Some("characterglass.shpk".into());
    glass_model.materials[0].render_mode = MaterialRenderMode::Transparent;
    glass_model.materials[0].alpha_mode = MaterialAlphaMode::Blend;
    glass_model.materials[0].render_backfaces = true;
    glass_model.meshes[0].mesh_category = Some("glass".into());
    let glass_instance = ctx.create_model(&glass_model, PreparedModelOptions::default());
    ctx.render_scene(
        &[&opaque_instance, &glass_instance],
        &target_view,
        &capture.depth,
        [SIDE; 2],
        0.0,
        0.0,
        2.8,
        [0.0; 2],
        ModelRenderOptions::default(),
        None,
        &[],
        &[],
    );
    assert_eq!(ctx.cached_refraction_pipeline_count(), 1);
    assert_eq!(ctx.cached_model_pipeline_count(), 2);

    // 4) Switching MSAA 1x -> 4x via Renderer creates a fresh lazy context and renders cleanly.
    let mut renderer = crate::render::Renderer::new(
        capture.device.clone(),
        capture.queue.clone(),
        capture.target.format(),
        crate::render::RendererOptions::default(),
    )?;
    assert_eq!(renderer.context().cached_model_pipeline_count(), 0);
    renderer.set_msaa_samples(4)?;
    assert_eq!(renderer.msaa_samples(), 4);
    assert_eq!(renderer.context().cached_model_pipeline_count(), 0);
    let mut assets = crate::assets::Assets::new();
    let model_id = assets.insert_model(opaque_model);
    let mut scene = crate::scene::Scene::new();
    scene.add_entity(crate::scene::EntitySpec {
        model: model_id,
        ..Default::default()
    })?;
    renderer.render(
        &target_view,
        &scene,
        &assets,
        crate::render::RenderFrame {
            viewport: [SIDE; 2],
            ..Default::default()
        },
    )?;
    assert_eq!(renderer.context().cached_model_pipeline_count(), 1);
    assert!(
        renderer
            .context()
            .has_model_pipeline(ModelPipelineKey::Surface {
                layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
                debug: false,
                blend: ModelPipelineBlend::Opaque,
                lightshaft: false,
                cull_backfaces: true,
                sample_count: 4,
            })
    );
    Ok(())
}

#[test]
fn gpu_weighted_oit_crossing_gauze_and_lazy_allocation() -> Result<()> {
    let mut capture = Capture::new()?;
    let equipment = retail_gauze(&mut SqPackResource::from_existing(std::env::var(
        "XIV_GAME_DIR",
    )?))?;
    for samples in [1, 4] {
        capture.depth = gpu::create_depth_texture(&capture.device, SIDE, SIDE, samples)
            .create_view(&Default::default());
        let enabled = ModelRenderOptions {
            weighted_oit: true,
            msaa_samples: samples,
            ..Default::default()
        };
        let traditional = ModelRenderOptions {
            weighted_oit: false,
            ..enabled
        };
        let renderer = |data: &dyn ModelRenderData| capture.renderer_with_samples(data, samples);
        let mut opaque = layers();
        opaque.meshes.truncate(1);
        opaque.materials = vec![fallback_material()];
        let mut solid = renderer(&opaque);
        capture.render(&mut solid, 0., enabled, "solid")?;
        assert!(solid.context().targets.oit.is_none());
        for (package, entry) in [
            ("characterocclusion.shpk", "fs_main"),
            ("characterglass.shpk", "fs_refract"),
            ("water.shpk", "fs_refract"),
        ] {
            let mut mixed = layers();
            mixed.materials[0].shader_package_name = Some(package.into());
            let mut model = renderer(&mixed);
            model.context.capture_surface_draws(true);
            capture.render(&mut model, 0., enabled, "mixed")?;
            let entries = model
                .context
                .surface_draws()
                .iter()
                .filter(|d| d.sorted)
                .map(|d| d.pipeline.fragment.as_str())
                .collect::<Vec<_>>();
            assert_eq!(entries, ["fs_oit", entry, "fs_oit"], "{package}");
            assert_eq!(
                model.context.refraction_capture_count(),
                u64::from(entry == "fs_refract")
            );
        }
        // Trigger all three passes on the same frame, including a horizontal water plane.
        let mut scene = layers();
        scene.materials[0].shader_package_name = Some("water.shpk".into());
        for vertex in &mut scene.meshes[0].vertices {
            vertex.position.swap(1, 2);
            vertex.normal = [0., 1., 0.];
        }
        scene.meshes[1].mesh_category = Some("verticalFog".into());
        scene.materials[1].shader_package_name = Some("verticalfog.shpk".into());
        scene.materials[1].vertical_fog = Some(Default::default());
        let mut combined = renderer(&scene);
        capture.render(&mut combined, 0., enabled, "water-fog-oit")?;
        assert!(combined.context.targets.mirror.is_some());
        assert!(combined.context.targets.vertical_fog.is_some());
        assert!(combined.context.targets.oit.is_some());
        assert_eq!(combined.context.refraction_capture_count(), 1);

        let mut crossing = layers();
        for (m, slope) in crossing.meshes.iter_mut().zip([0., 0.7, -0.7]) {
            for v in &mut m.vertices {
                v.position[2] = (v.position[0] - 0.35) * slope;
            }
        }
        let mut pair = crossing.clone();
        pair.meshes.remove(0);
        for (label, mut model) in [
            ("cross", renderer(&crossing)),
            ("pair", renderer(&pair)),
            ("retail", renderer(&equipment)),
        ] {
            for (view, yaw) in [("front", 0.), ("back", std::f32::consts::PI)] {
                let name = format!("{label}-{samples}x-{view}");
                let sorted =
                    capture.render(&mut model, yaw, traditional, &format!("{name}-sorted"))?;
                if view == "front" {
                    assert!(model.context().targets.oit.is_none());
                }
                let weighted = capture.render(&mut model, yaw, enabled, &format!("{name}-oit"))?;
                assert!(model.context().targets.oit.is_some());
                let count = changed(&sorted, &weighted);
                println!("{name} changed={count}");
                assert!(count > 4);
                if label != "retail" {
                    let reverse = |model: &mut ModelRenderer| {
                        for b in &mut Arc::get_mut(&mut model.instance.asset)
                            .unwrap()
                            .draw_batches
                        {
                            for t in &mut b.transparent_triangles {
                                t.center[2] *= -1.;
                            }
                        }
                    };
                    reverse(&mut model);
                    let other =
                        capture.render(&mut model, yaw, enabled, &format!("{name}-reverse"))?;
                    let control =
                        capture.render(&mut model, yaw, traditional, &format!("{name}-control"))?;
                    reverse(&mut model);
                    let max = weighted
                        .iter()
                        .zip(&other)
                        .map(|(x, y)| x.abs_diff(*y))
                        .max()
                        .unwrap();
                    println!(
                        "{name} reversed sorted={} weighted={} max={max}",
                        changed(&sorted, &control),
                        changed(&weighted, &other)
                    );
                    assert!(changed(&sorted, &control) > 100);
                    assert!(max <= 2);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn gpu_client_noise_table_changes_retail_bg() -> Result<()> {
    let capture = Capture::new()?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    for (label, path) in [
        (
            "rock",
            "bg/ex1/03_abr_a2/fld/a2f1/bgparts/a2f1_t2_iwa04.mdl",
        ),
        ("land", "bg/ffxiv/cos_c1/hou/c1w3/bgparts/c1w3_t0_lnd01.mdl"),
        ("tree", "bg/ffxiv/fst_f1/fld/f1f1/bgparts/f1f1_b2_tree1.mdl"),
    ] {
        let model = crate::assets::loaders::load_exact_model(
            &mut game,
            path.into(),
            Default::default(),
            1,
        )?;
        let mut renderer = capture.renderer(&model);
        let draw = |renderer: &mut ModelRenderer, mode| {
            renderer.render_to(
                &capture.target.create_view(&Default::default()),
                &capture.depth,
                [SIDE; 2],
                0.4,
                0.65,
                12.,
                [0.; 2],
                Default::default(),
                None,
            );
            capture.read(renderer.context(), &format!("{label}-{mode}"))
        };
        let client = draw(&mut renderer, "client")?;
        // Recreate the old preview only for the A/B control.
        let permute = |i: usize| ((i * (34 * i + 1) + 71) & 255) as u8;
        renderer
            .context
            .set_bg_noise_table(&std::array::from_fn(|i| {
                (permute(i), f32::from(permute((i * 97) & 255)) / 255.)
            }));
        let preview = draw(&mut renderer, "preview")?;
        let count = changed(&client, &preview);
        println!("{label} changed={count}");
        assert!(count > 4);
    }
    Ok(())
}

#[test]
fn gpu_map_local_probe_transitions() -> Result<()> {
    use crate::scene::world_environment::RegionWeather;
    let capture = Capture::new()?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let mut renderer = capture.renderer(&retail_gauze(&mut game)?);
    for id in [641, 128] {
        let source = crate::assets::SyncResource::new(&mut game);
        let region = pollster::block_on(RegionWeather::lookup(&source, id, 0))?;
        let env = pollster::block_on(region.environment(&source, Some(1)))?;
        let probes = pollster::block_on(region.local_probes(&source, Some(1)))?;
        eprintln!("{} probes {}", region.lvb, probes.len());
        assert_eq!(probes.len(), if id == 641 { 4 } else { 46 });
        let binding = probes[0].binding().unwrap();
        assert_eq!(binding.slot, 0);
        assert_eq!(binding.location, if id == 641 { 6922767 } else { 3876627 });
        assert!(
            binding
                .amb
                .ends_with(&format!("evl{}.amb", binding.location))
        );
        assert!(binding.envb.ends_with(".envb"));
        let rain = pollster::block_on(region.local_probes(&source, Some(7)))?;
        assert_eq!(rain[0].binding().unwrap().slot, 4);
        let p = &probes[0];
        eprintln!(
            "center {:?} shape {:?}",
            p.point(glam::Vec3::ZERO),
            p.shape()
        );
        let mut frames = Vec::new();
        for (name, w) in [("outside", 0.), ("half", 0.5), ("inside", 1.)] {
            let mut lo = 0.;
            let mut hi = 1.1;
            for _ in 0..22 {
                let mid = (lo + hi) * 0.5;
                if p.weight(p.point(glam::Vec3::X * mid)) > w {
                    lo = mid
                } else {
                    hi = mid
                }
            }
            let pos = p.point(glam::Vec3::X * hi);
            assert!((p.weight(pos) - w).abs() < 0.001);
            let sample = env.sample_at(43200., pos, &probes)?;
            frames.push(capture.render(
                &mut renderer,
                0.,
                ModelRenderOptions {
                    weather: Some(sample),
                    ..Default::default()
                },
                &format!("probe-{id}-{name}"),
            )?);
        }
        let counts = [
            changed(&frames[0], &frames[1]),
            changed(&frames[1], &frames[2]),
        ];
        eprintln!("probe {id} delta {counts:?}");
        assert!(counts.iter().all(|&v| v > 100));
    }
    Ok(())
}
