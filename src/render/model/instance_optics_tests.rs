use super::*;

const CAMERA: [f32; 4] = [0.18, 0.04, 2.25, 0.];

fn family(game: &mut SqPackResource, name: &str) -> Result<LoadedModel> {
    let (path, variant, package) = match name {
        "pbr" => (
            "chara/equipment/e0900/model/c0201e0900_top.mdl",
            1,
            "character.shpk",
        ),
        "legacy" => (
            "chara/equipment/e0672/model/c0201e0672_top.mdl",
            2,
            "characterlegacy.shpk",
        ),
        "hair" => (
            "chara/human/c0201/obj/hair/h0001/model/c0201h0001_hir.mdl",
            1,
            "hair.shpk",
        ),
        "skin" => (
            "chara/human/c0201/obj/face/f0001/model/c0201f0001_fac.mdl",
            1,
            "skin.shpk",
        ),
        "iris" => (
            "chara/human/c0201/obj/face/f0001/model/c0201f0001_fac.mdl",
            1,
            "iris.shpk",
        ),
        _ => unreachable!(),
    };
    let mut source = StandaloneSpec::Mesh {
        model: path.into(),
        materials: Default::default(),
        variant,
        sklb: None,
    }
    .load(game, None)?
    .model;
    eprintln!(
        "SOURCE {name} {:?}",
        source
            .materials
            .iter()
            .map(|m| &m.shader_package_name)
            .collect::<Vec<_>>()
    );
    for mesh in &mut source.meshes {
        if source.materials[mesh.material_slot]
            .shader_package_name
            .as_deref()
            != Some(package)
        {
            mesh.indices.clear();
        }
    }
    anyhow::ensure!(
        source.meshes.iter().any(|m| !m.indices.is_empty()),
        "{name}"
    );
    Ok(source)
}

pub(super) fn save(name: &str, pixels: &[u8]) -> Result<()> {
    if let Some(dir) = std::env::var_os("XIV_OPTICS_IMAGES") {
        let path = std::path::Path::new(&dir).join(name);
        image::save_buffer(
            path.with_extension("png"),
            pixels,
            SIDE,
            SIDE,
            image::ColorType::Rgba8,
        )?;
        std::fs::write(path.with_extension("rgba"), pixels)?;
    }
    Ok(())
}
fn preview() -> ModelRenderOptions {
    ModelRenderOptions {
        bloom: false,
        skin_screen_diffusion: false,
        background_color: Some([0.; 4]),
        ..Default::default()
    }
}
#[test]
fn retail_dry_references() -> Result<()> {
    let mut game = game()?;
    let mut c = Capture::new(1)?;
    for name in ["pbr", "legacy", "hair", "skin", "iris"] {
        let source = family(&mut game, name)?;
        let model = c.ctx.create_model(&source, Default::default());
        let pixels = c.draw(&model, CAMERA, preview())?;
        let coverage = pixels.chunks_exact(4).filter(|p| p[3] > 0).count();
        eprintln!("COVERAGE {name} {coverage}");
        anyhow::ensure!(coverage > 100);
        save(&format!("{name}_dry"), &pixels)?;
    }
    Ok(())
}

pub(super) fn delta(label: &str, a: &[u8], b: &[u8]) -> usize {
    let mut count = 0;
    let mut peak = 0;
    let mut sum = 0u64;
    for (a, b) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let d = [0, 1, 2].map(|i| a[i].abs_diff(b[i]));
        let max = *d.iter().max().unwrap();
        peak = peak.max(max);
        sum += d.into_iter().map(u64::from).sum::<u64>();
        count += usize::from(max != 0);
    }
    eprintln!(
        "DELTA {label} {count} {peak} {:.7}",
        sum as f64 / (SIDE * SIDE * 3) as f64
    );
    count
}

#[test]
fn retail_wetness_and_camera_light_channels() -> Result<()> {
    let mut game = game()?;
    let mut c = Capture::new(1)?;
    for name in ["pbr", "legacy", "skin", "hair", "iris"] {
        let source = family(&mut game, name)?;
        let mut model = c.ctx.create_model(&source, Default::default());
        let (center, radius) = model.bounds_sphere();
        // Set the midpoint of the 0.2/k transition to the model centre.
        let k = (0.6 / radius).max(0.1);
        let line = InstanceOptics {
            waterline_enabled: true,
            waterline_height: center[1] * k - 0.1,
            water_wetness: 1.,
            wetness_scale: k,
            ..Default::default()
        };
        let rain = InstanceOptics {
            rain_wetness: 1.,
            ..Default::default()
        };
        let seed = InstanceOptics {
            camera_light: Some([0.1; 4]),
            ..Default::default()
        };
        for (part, debug_mode) in [
            ("color", ModelDebugMode::Final),
            ("spec", ModelDebugMode::LitSpecular),
        ] {
            let options = ModelRenderOptions {
                debug_mode,
                ..preview()
            };
            model.optics = Default::default();
            let dry = c.draw(&model, CAMERA, options)?;
            save(&format!("{name}_{part}_preview"), &dry)?;
            for (label, optics) in [("rain", rain), ("line", line), ("seed", seed)] {
                model.optics = optics;
                let opts = ModelRenderOptions {
                    specular_glare_gain: if label == "seed" { 0.5 } else { 1. },
                    ..options
                };
                let result = c.draw(&model, CAMERA, opts)?;
                let key = format!("{name}_{part}_{label}");
                save(&key, &result)?;
                let changes = delta(&key, &dry, &result);
                if name != "iris" || label == "seed" {
                    anyhow::ensure!(changes > 5, "{key}");
                }
            }
            model.optics = InstanceOptics {
                camera_light: Some(if name == "skin" {
                    [0., 0., 0.1, 0.1]
                } else {
                    [0.1, 0.1, 0., 0.]
                }),
                ..Default::default()
            };
            let active = c.draw(&model, CAMERA, options)?;
            model.optics = seed;
            let both = c.draw(&model, CAMERA, options)?;
            assert!(
                active == both,
                "{name}: inactive camera pair changed {part}"
            );
            // Common changes the glare ratio, never the non-bloom scene.
            assert!(
                both == c.draw(
                    &model,
                    CAMERA,
                    ModelRenderOptions {
                        specular_glare_gain: 0.5,
                        ..options
                    }
                )?
            );
            model.optics = rain;
            let wet = c.draw(&model, CAMERA, options)?;
            model.optics = Default::default();
            let uniform = c.draw(
                &model,
                CAMERA,
                ModelRenderOptions {
                    wetness: 0.8,
                    ..options
                },
            )?;
            assert!(wet == uniform, "{name} wetness upload mismatch");
            model.optics = InstanceOptics {
                override_wetness: true,
                ..Default::default()
            };
            assert!(
                dry == c.draw(
                    &model,
                    CAMERA,
                    ModelRenderOptions {
                        wetness: 1.,
                        ..options
                    }
                )?
            );
        }
        if matches!(name, "skin" | "iris") {
            let mut draw = |race_id| {
                model.optics = InstanceOptics {
                    race_id,
                    ..Default::default()
                };
                c.draw(&model, CAMERA, preview())
            };
            let normal = draw(Some(1))?;
            let lala = draw(Some(3))?;
            for other in [
                None,
                Some(0),
                Some(2),
                Some(4),
                Some(5),
                Some(6),
                Some(7),
                Some(8),
            ] {
                assert!(normal == draw(other)?);
            }
            save(&format!("{name}_race1"), &normal)?;
            save(&format!("{name}_race3"), &lala)?;
            anyhow::ensure!(delta(&format!("{name}_race"), &normal, &lala) > 20);
        }
        if name == "iris" {
            continue;
        }
        let mut other = c.ctx.create_model(&source, Default::default());
        for (m, sign) in [(&mut model, -1.), (&mut other, 1.)] {
            m.optics = Default::default();
            let offset = glam::Vec3::X * radius * sign;
            m.set_world(
                &c.ctx,
                &glam::Mat4::from_translation(offset).to_cols_array(),
            );
            m.set_bounds_sphere((glam::Vec3::from(center) + offset).to_array(), radius);
        }
        let camera = [0., 0., 2.35, 0.];
        let pair = c.draw_models(&[&model, &other], camera, preview())?;
        other.optics = rain;
        let split = c.draw_models(&[&model, &other], camera, preview())?;
        save(&format!("{name}_instances_dry"), &pair)?;
        save(&format!("{name}_instances"), &split)?;
        let mut sides = [0; 2];
        for (i, (a, b)) in pair.chunks_exact(4).zip(split.chunks_exact(4)).enumerate() {
            sides[usize::from(i % SIDE as usize >= SIDE as usize / 2)] += usize::from(a != b);
        }
        eprintln!("PAIR {name} {} {}", sides[0], sides[1]);
        assert!(sides[0] == 0 && sides[1] > 5);
    }
    Ok(())
}

#[test]
fn retail_spm_direct_and_point_matrix() -> Result<()> {
    use crate::assets::formats::spm;
    let mut game = game()?;
    let mut c = Capture::new(1)?;
    let types = spm::parse(&game.read(spm::PATH)?).unwrap();
    let mut scene = family(&mut game, "pbr")?;
    let mut draw = |id: usize, row: [f32; 16], metal: f32| -> Result<[Vec<u8>; 2]> {
        let mut table = types;
        table[id - 32] = row;
        for m in &mut scene.materials {
            m.shader_types = Some(Box::new(table));
            for r in m.color_table_rows.iter_mut().flatten() {
                r.shader_index = (id - 32) as u8;
                r.roughness = 0.55;
                r.sheen_rate = 0.;
                r.metalness = metal;
            }
        }
        let model = c.ctx.create_model(&scene, Default::default());
        let options = ModelRenderOptions {
            ambient_intensity: 0.,
            debug_mode: ModelDebugMode::LitSpecular,
            ..preview()
        };
        Ok([
            c.draw(&model, CAMERA, options)?,
            c.draw(
                &model,
                CAMERA,
                ModelRenderOptions {
                    key_light_intensity: 0.,
                    vfx_point_position: [[0.4, 1.6, 0.55, 2.], [0.; 4]],
                    vfx_point_color: [[4., 1., 0.25, 0.6], [0.; 4]],
                    ..options
                },
            )?,
        ])
    };
    for id in [33, 39, 41, 42, 43, 47, 48] {
        let mut row = types[id - 32];
        let on = draw(id, row, 0.)?;
        row[2] = 0.;
        let off = draw(id, row, 0.)?;
        for (i, l) in ["dir", "point"].iter().enumerate() {
            let name = format!("spm{id}_{l}");
            anyhow::ensure!(delta(&name, &on[i], &off[i]) > 10, "{name}");
            save(&name, &on[i])?;
            save(&format!("{name}_single"), &off[i])?;
        }
        if id == 47 {
            for (label, reference, width) in [("dual", &on, types[15][2]), ("single", &off, 0.)] {
                row[0] = 0.;
                row[2] = width;
                let ordinary = draw(id, row, 0.)?;
                assert!(delta(&format!("half_{label}_dir"), &reference[0], &ordinary[0]) > 10);
                assert_eq!(
                    delta(&format!("half_{label}_point"), &reference[1], &ordinary[1]),
                    0
                );
            }
        }
    }
    let mut only = types[0];
    let plain = draw(32, only, 0.)?;
    let metal = draw(32, only, 1.)?;
    only[7] = 1.;
    let cleared = draw(32, only, 1.)?;
    for i in 0..2 {
        assert_eq!(
            delta(&format!("p28_no_lobe_{i}"), &plain[i], &cleared[i]),
            0
        );
        assert!(delta(&format!("p28_metal_{i}"), &metal[i], &cleared[i]) > 10);
    }
    Ok(())
}

#[test]
fn organic_and_negative_width_controls() -> Result<()> {
    use crate::assets::formats::spm;
    let mut game = game()?;
    let mut c = Capture::new(1)?;
    for (name, id) in [
        ("skin", 33),
        ("iris", 47),
        ("hair", 35),
        ("legacy", 44),
        ("pbr", 37),
    ] {
        let mut source = family(&mut game, name)?;
        let mut draw = |perturb: bool| -> Result<[Vec<u8>; 2]> {
            let mut table = spm::retail();
            if perturb {
                if id == 37 {
                    // Fur length alone does not enable a second lobe.
                    table[5][12] = 0.;
                } else {
                    for row in &mut table {
                        row[2] = if matches!(id, 35 | 44) { 1. } else { 0. };
                    }
                }
            }
            for mat in &mut source.materials {
                mat.shader_types = Some(Box::new(table));
                if name == "pbr" {
                    for r in mat.color_table_rows.iter_mut().flatten() {
                        r.shader_index = 5;
                        r.metalness = 0.;
                    }
                }
            }
            let m = c.ctx.create_model(&source, Default::default());
            let options = ModelRenderOptions {
                ambient_intensity: 0.,
                debug_mode: ModelDebugMode::LitSpecular,
                ..preview()
            };
            let (center, radius) = m.bounds_sphere();
            Ok([
                c.draw(&m, CAMERA, options)?,
                c.draw(
                    &m,
                    CAMERA,
                    ModelRenderOptions {
                        key_light_intensity: 0.,
                        vfx_point_position: [
                            [
                                center[0] + radius * 0.5,
                                center[1] + radius,
                                center[2] + radius * 2.,
                                2.,
                            ],
                            [0.; 4],
                        ],
                        vfx_point_color: [[4., 1., 0.25, radius * radius * 4.], [0.; 4]],
                        ..options
                    },
                )?,
            ])
        };
        let before = draw(false)?;
        let after = draw(true)?;
        for i in 0..2 {
            let d = delta(&format!("native_{name}_{id}_{i}"), &before[i], &after[i]);
            if id == 33 || id == 47 {
                assert!(d > 0);
            } else {
                assert_eq!(d, 0);
            }
        }
    }
    Ok(())
}

#[test]
fn shader_optics_boundary_values() -> Result<()> {
    // Test-only GPU readback. The production pipeline has no compute requirement.
    gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{
        label:Some("W1-A numeric probes"),
        source:wgpu::ShaderSource::Wgsl(concat!(include_str!(concat!(env!("OUT_DIR"),"/model_characterpbr.wgsl")),r#"
@group(0) @binding(31) var<storage,read_write> values: array<vec4<f32>>;
@compute @workgroup_size(1)
fn probe() {
    values[0]=vec4f(f32(shader_type_index(1.,15.,0.49999)),f32(shader_type_index(1.,15.,0.5)),f32(shader_type_index(1.,15.,0.50001)),0.);
    values[1]=vec4f(race_ambient_gain(1u),race_ambient_gain(3u),race_ambient_gain(0u),race_ambient_gain(bitcast<u32>(3.)));
    values[2]=vec4f(wet_roughness(.7,0.,1.),wet_roughness(.7,1.,1.),wet_roughness(.12,0.,1.),wet_roughness(.48,0.,1.));
    values[3]=vec4f(coverage_visibility(1.,-.85),coverage_visibility(.5,-.85),coverage_visibility(.9,-.85),coverage_visibility(1.,0.));
    values[4]=vec4f(wet_reflectance(vec3f(.1,.4,1.2),.3,.75,false),legacy_directional_gloss(.5,1.));
    values[5]=vec4f(wet_reflectance(vec3f(.25),0.,1.,true),legacy_directional_gloss(.5,.5));
    var frame: AnisotropyFrame;
    let n=vec3f(0,0,1);
    let h=vec3f(.6,0,.8);
    values[6]=vec4f(ggx_dg(n,h,.7,.6,.4,false,0.,frame),ggx_dg(n,h,.7,.6,.4,true,0.,frame),0.,0.);
}
"#).into())
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 7 * 16,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 31,
            resource: buffer.as_entire_binding(),
        }],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(1, 1, 1);
    }
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &buffer.slice(..), move |r| {
        tx.send(r.map(|b| b.to_vec())).unwrap();
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let bytes = rx.recv()??;
    let actual = bytemuck::cast_slice::<u8, [f32; 4]>(&bytes);
    eprintln!("PROBE {actual:?}");
    let dg = |r: f32| {
        let a = r * r;
        let d = a * a / (std::f32::consts::PI * (1. + 0.64 * (a * a - 1.)).powi(2));
        let k = (1. + r).powi(2) / 8.;
        let g = |x: f32| x / (x * (1. - k) + k);
        d * g(0.7) * g(0.6)
    };
    let s = |v: f32| (v + 0.7 * 0.75 * v.powf(0.3)).min(1.2);
    let legacy = 0.25 + 0.3 * 0.25f32.powf(0.2);
    let expected = [
        [3., 3., 45., 0.],
        [0.75, 0.85, 0.75, 0.75],
        [0.4, 0.3, 0.1, 0.4],
        [0.15, 1., 0.335, 1.],
        [s(0.1), s(0.4), s(1.2), 10.],
        [legacy, legacy, legacy, 13.75],
        [dg(0.4), 0.85 * dg(0.4) + 0.15 * dg(0.16), 0., 0.],
    ];
    for (x, y) in actual.iter().flatten().zip(expected.iter().flatten()) {
        assert!((x - y).abs() < 1e-5, "{x} != {y}");
    }
    Ok(())
}

pub(super) fn dressed_actor() -> Result<crate::scene::actor::ActorAssets> {
    use crate::assets::{
        chara::assemble::CharacterCustomize,
        loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
    };
    use crate::scene::actor::ActorAssets;
    let customize = CharacterCustomize {
        race: 6,
        gender: 0,
        tribe: 11,
        age: 1,
        head: 1,
        hair: 1,
        height: 50,
        ..Default::default()
    };
    let top = DressedEquipmentPiece {
        item_id: 30690,
        item_name: "e0672".into(),
        model_main: 131744,
        model_sub: 0,
        equip_slot_category: 4,
        stain_ids: [0; 2],
    };
    let actor = ActorAssets::load(
        &mut game()?,
        &DressedCharacterLoadRequest::new(customize, "camera light").with_equipment(vec![top]),
    )?;
    Ok(actor)
}

#[test]
fn dressed_actor_light_and_glare_controls() -> Result<()> {
    use crate::prelude::{Assets, EntitySpec, RenderFrame, Renderer, Scene};
    let c = Capture::new(1)?;
    let mut renderer = Renderer::new(
        c.ctx.device().clone(),
        c.ctx.queue().clone(),
        c.ctx.format(),
        Default::default(),
    )?;
    let actor = dressed_actor()?;
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let id = scene.spawn(&mut assets, EntitySpec::default(), actor)?;
    assert_eq!(scene.entity(id).unwrap().optics.race_id, Some(6));
    let target = c.target.create_view(&Default::default());
    let mut frame = RenderFrame {
        viewport: [SIDE; 2],
        options: preview(),
        ..Default::default()
    };
    frame.camera.yaw = 0.3;
    frame.camera.zoom = 2.05;
    frame.camera.pan = [0., 0.16];
    let mut draw = |mode, light, glare, bloom| -> Result<Vec<u8>> {
        scene.entity_mut(id).unwrap().optics.camera_light = light;
        frame.options.debug_mode = mode;
        frame.options.specular_glare_gain = glare;
        frame.options.bloom = bloom;
        renderer.render(&target, &scene, &assets, frame)?;
        assert!(
            renderer
                .frame_ledger()
                .passes
                .iter()
                .all(|p| p.color_bytes_per_sample <= 16)
        );
        Ok(gpu::read_texture_rgba(
            renderer.context(),
            &c.target,
            SIDE,
            SIDE,
        )?)
    };
    for (label, mode) in [
        ("color", ModelDebugMode::Final),
        ("spec", ModelDebugMode::LitSpecular),
    ] {
        let old = draw(mode, None, 1., false)?;
        let seed = draw(mode, Some([0.1; 4]), 0.5, false)?;
        save(&format!("actor_{label}_preview"), &old)?;
        save(&format!("actor_{label}_seed"), &seed)?;
        assert!(delta(&format!("actor_{label}_seed"), &old, &seed) > 50);
    }
    let strong = Some([0., 2., 0., 2.]);
    let no_glare = draw(ModelDebugMode::Final, strong, 0., true)?;
    let glare = draw(ModelDebugMode::Final, strong, 0.5, true)?;
    save("actor_glare0", &no_glare)?;
    save("actor_glare50", &glare)?;
    assert!(delta("actor_glare", &no_glare, &glare) > 0);
    Ok(())
}

#[test]
fn iris_sphere_rotation_and_gain() -> Result<()> {
    let mut c = Capture::new(1)?;
    let source = family(&mut game()?, "iris")?;
    let mut model = c.ctx.create_model(&source, Default::default());
    let options = ModelRenderOptions {
        env_rotation: glam::Quat::from_rotation_y(0.6),
        ..preview()
    };
    let mut draw = |gain, rotate| {
        model.optics.iris_sphere_gain = Some(gain);
        model.optics.iris_sphere_inverse_rotation = rotate;
        c.draw(&model, CAMERA, options)
    };
    let off = draw(0., false)?;
    let on = draw(0.4, false)?;
    let rotated = draw(0.4, true)?;
    for (name, image) in [("off", &off), ("on", &on), ("rotated", &rotated)] {
        save(&format!("iris_sphere_{name}"), image)?;
    }
    assert!(delta("iris_gain", &off, &on) > 5);
    assert!(delta("iris_rotation", &on, &rotated) > 5);
    Ok(())
}

#[test]
fn retail_output_comparison() -> Result<()> {
    use crate::prelude::{Assets, EntitySpec, RenderFrame, Renderer, Scene};
    let mut c = Capture::new(1)?;
    let mut renderer = Renderer::new(
        c.ctx.device().clone(),
        c.ctx.queue().clone(),
        c.ctx.format(),
        Default::default(),
    )?;
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    scene.spawn(&mut assets, EntitySpec::default(), dressed_actor()?)?;
    let target = c.target.create_view(&Default::default());
    let mut frame = RenderFrame {
        viewport: [SIDE; 2],
        ..Default::default()
    };
    frame.camera.yaw = 0.3;
    frame.camera.zoom = 2.05;
    frame.camera.pan = [0., 0.16];
    let mut game = game()?;
    let mut gear = c
        .ctx
        .create_model(&family(&mut game, "legacy")?, Default::default());
    let weapon = StandaloneSpec::Weapon {
        model_main: (5004u64 | (8 << 16) | (4 << 32)).to_string(),
        model_sub: None,
        stain_ids: [0; 2],
        item_id: 0,
        resident: false,
        hidden_attributes: Vec::new(),
    }
    .load(&mut game, None)?
    .model;
    let weapon = c.ctx.create_model(&weapon, Default::default());
    let mut previous: Option<[Vec<u8>; 3]> = None;
    for (name, mode, gamma_slider) in [
        ("legacy", OutputColorMode::LegacySrgb, 50),
        ("game50", OutputColorMode::GameSqrtUnorm, 50),
        ("game60", OutputColorMode::GameSqrtUnorm, 60),
    ] {
        frame.options = ModelRenderOptions {
            output_color_mode: mode,
            gamma_slider,
            bloom: true,
            background_color: Some([0.02, 0.03, 0.04, 1.]),
            ..Default::default()
        };
        renderer.render(&target, &scene, &assets, frame)?;
        let images = [
            gpu::read_texture_rgba(renderer.context(), &c.target, SIDE, SIDE)?,
            c.draw(&gear, CAMERA, frame.options)?,
            c.draw(&weapon, [0.4, 0.15, 1.5, 0.], frame.options)?,
        ];
        for (i, asset) in ["actor", "gear", "weapon"].into_iter().enumerate() {
            let key = format!("{asset}_{name}");
            save(&key, &images[i])?;
            if let Some(reference) = &previous {
                assert!(delta(&key, &reference[i], &images[i]) > 100);
            }
        }
        previous = Some(images);
        // Include the hair and face as well as the armor crop. Keep the
        // previous bloom kernel fixed here to isolate output encoding.
        for (view, zoom, y) in [("full", 4.6, 0.1), ("portrait", 1.6, 0.95)] {
            let mut shot = frame;
            shot.camera.zoom = zoom;
            shot.camera.pan = [0., y];
            shot.options.star_blur = StarBlurMode::Preview;
            renderer.render(&target, &scene, &assets, shot)?;
            let rgba = gpu::read_texture_rgba(renderer.context(), &c.target, SIDE, SIDE)?;
            save(&format!("{view}_{name}"), &rgba)?;
        }
    }
    gear.optics.camera_light = Some([0., 8., 0., 8.]);
    // Keep framing and lighting identical for both kernels. The studio
    // default is below the extraction threshold on much of #30690.
    for (mode, output) in [
        ("legacy", OutputColorMode::LegacySrgb),
        ("game", OutputColorMode::GameSqrtUnorm),
    ] {
        let mut reference = None;
        for (variant, star_blur) in [
            ("preview", StarBlurMode::Preview),
            ("chromatic", StarBlurMode::Chromatic),
        ] {
            let options = ModelRenderOptions {
                output_color_mode: output,
                star_blur,
                key_light_intensity: 4.,
                ambient_intensity: 2.,
                dynamic_emissive_color: [4.; 3],
                background_color: Some([0.02, 0.03, 0.04, 1.]),
                ..Default::default()
            };
            let images = [
                c.draw(&gear, CAMERA, options)?,
                c.draw(&weapon, [0.4, 0.15, 1.5, 0.], options)?,
            ];
            for (i, asset) in ["gear", "weapon"].into_iter().enumerate() {
                let key = format!("{asset}_{mode}_{variant}");
                save(&key, &images[i])?;
                if let Some(before) = &reference {
                    let pair: &[Vec<u8>; 2] = before;
                    assert!(delta(&key, &pair[i], &images[i]) > 10);
                }
            }
            reference = Some(images);
        }
    }
    frame.options.gamma_slider = 50;
    frame.options.color_grade_strength = 1.;
    for f in [
        ColorVisionFilter::Protanopia,
        ColorVisionFilter::Deuteranopia,
        ColorVisionFilter::Tritanopia,
    ] {
        pollster::block_on(
            renderer.load_color_vision_filter(&crate::assets::SyncResource::new(&mut game), f),
        )?;
        frame.options.color_vision_filter = Some(f);
        renderer.render(&target, &scene, &assets, frame)?;
        let filtered = gpu::read_texture_rgba(renderer.context(), &c.target, SIDE, SIDE)?;
        let key = format!("actor_{f:?}");
        save(&key, &filtered)?;
        frame.options.color_vision_filter = None;
        renderer.render(&target, &scene, &assets, frame)?;
        let normal = gpu::read_texture_rgba(renderer.context(), &c.target, SIDE, SIDE)?;
        assert!(delta(&key, &normal, &filtered) > 10);
    }
    Ok(())
}

#[path = "visor_tests.rs"]
mod visor_tests;

#[test]
fn retail_probe_comparison() -> Result<()> {
    use crate::scene::{EnvProbeMode, Scene, SceneEnvironment, world_environment::STUDIO_PROBE};
    const CITY: &str = "bg/ffxiv/sea_s1/twn/s1t1/level/envl/evl2366334.tex";
    let mut scene = Scene::new();

    let mut g = game()?;
    let mut c = Capture::new(1)?;
    for name in ["pbr", "legacy", "black", "silver", "skin", "iris", "actor"] {
        let model = if name == "actor" {
            let (actor, _) = stockings_actor()?;
            c.ctx.create_model(&actor.model, actor.options)
        } else {
            let hair = matches!(name, "black" | "silver");
            let mut source = family(&mut g, if hair { "hair" } else { name })?;
            if hair {
                let v = if name == "black" { 0.025 } else { 0.8 };
                for material in &mut source.materials {
                    material.character_colors = Some(ModelMaterialCharacterColors {
                        decal_texture: None,
                        colors: crate::render::CharacterAppearanceColors {
                            main: [v, v, v, 1.],
                            ..Default::default()
                        },
                    });
                }
            }
            c.ctx.create_model(&source, Default::default())
        };
        let mut env = SceneEnvironment::default();
        scene.set_environment(env.clone());
        c.ctx.set_environment_probes(&scene);
        let pixels = c.draw(&model, CAMERA, preview())?;
        save(&format!("{name}_procedural"), &pixels)?;
        for (label, mode, blend) in [
            ("studio", EnvProbeMode::RetailStudio, None),
            ("city", EnvProbeMode::WorldProbe, None),
            ("mix0", EnvProbeMode::Custom, Some(0.)),
            ("mix50", EnvProbeMode::Custom, Some(0.5)),
            ("mix1", EnvProbeMode::Custom, Some(1.)),
        ] {
            env.probe.mode = mode;
            env.probe.paths = [Some(STUDIO_PROBE.into()), Some(CITY.into())];
            env.probe.lvb = Some("bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb".into());
            env.probe.position = [-106.9312, 10.31473, 50.88303];
            env.probe.probe_blend = blend;
            pollster::block_on(
                scene.set_environment_async(env.clone(), &crate::assets::SyncResource::new(&mut g)),
            );
            let pair = scene.probes.maps.as_ref().expect("probe pair");
            eprintln!(
                "{label} {} {} {}",
                pair[0].path, pair[1].path, scene.probes.blend
            );
            c.ctx.set_environment_probes(&scene);
            let out = c.draw(&model, CAMERA, preview())?;
            save(&format!("{name}_{label}"), &out)?;
            let n = delta(&format!("{name}_{label}"), &pixels, &out);
            assert!(n > 0, "{name} {label}");
            if name == "pbr" && label == "studio" {
                for (param, value) in [
                    ("probeSpecularIntensity", 2.),
                    ("probeExposureScale", 0.5),
                    ("probeRotationY", 1.4),
                    ("probeMipBias", -3.),
                ] {
                    let mut json = serde_json::to_value(&env)?;
                    json["probe"][param] = value.into();
                    scene.set_environment(serde_json::from_value(json)?);
                    c.ctx.set_environment_probes(&scene);
                    let adjusted = c.draw(&model, CAMERA, preview())?;
                    save(param, &adjusted)?;
                    assert!(delta(param, &out, &adjusted) > 0);
                }
            }
        }
        env.probe.paths = [Some("missing.tex".into()), None];
        let missing = crate::assets::MemoryResource::new(Default::default()).into_async();
        pollster::block_on(scene.set_environment_async(env, &missing));
        c.ctx.set_environment_probes(&scene);
        assert!(c.draw(&model, CAMERA, preview())? == pixels);
    }
    Ok(())
}
