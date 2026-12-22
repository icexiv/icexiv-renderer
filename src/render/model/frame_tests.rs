use super::*;
use crate::render::model::{context::pipeline_visual_tests::layers, vfx::laser_tests::laser_quad};

fn capture_frame(
    c: &mut Capture,
    name: &str,
    model: &ModelInstance,
    camera: [f32; 4],
    options: ModelRenderOptions,
    batches: &[&VfxParticles],
    dissolves: &[&VfxDissolveResource],
) -> Result<Vec<u8>> {
    let [yaw, pitch, zoom, pan] = camera;
    let samples = c.ctx.msaa_samples();
    let target = c.target.create_view(&Default::default());
    for frame in 0..2 {
        eprintln!("FRAME {name} {samples}x {frame}");
        c.ctx.render_scene_with_vfx_batches(
            &[model],
            &target,
            &c.depth,
            [SIDE; 2],
            yaw,
            pitch,
            zoom,
            [0., pan],
            options,
            batches,
            &[],
            dissolves,
        );
        if frame == 0
            && let Some(dir) = std::env::var_os("XIV_FRAME_IMAGES")
        {
            let rgba = gpu::read_texture_rgba(&c.ctx, &c.target, SIDE, SIDE)
                .map_err(anyhow::Error::msg)?;
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}-{samples}-first.rgba")),
                rgba,
            )?;
        }
        if name == "gear" && frame == 0 {
            let modules = c.ctx.compiled_material_shaders();
            eprintln!(
                "GEAR {samples}x {modules:?} pipelines {}",
                c.ctx.cached_model_pipeline_count()
            );
            assert_eq!(c.ctx.cached_model_pipeline_count(), 1);
            assert!(matches!(
                modules.as_slice(),
                [(MaterialLayoutKind::CharacterPbr(_), false)]
            ));
        }
        let stats = c.ctx.frame_stats();
        if frame == 1 {
            assert_eq!(stats.new_bind_groups, 0);
        }
        assert_eq!(stats.history_copy_bytes, 0);
        assert_eq!(
            stats.temporal_copy_bytes,
            if options.taa_enabled {
                u64::from(SIDE) * u64::from(SIDE) * 8
            } else {
                0
            }
        );
        assert!(stats.render_passes >= 4);
        assert_eq!(
            c.ctx.frame_ledger().effective_samples,
            if options.taa_enabled { 1 } else { samples }
        );
        if samples == 1 || options.taa_enabled {
            assert_eq!(stats.scene_resolves, 0);
        } else {
            assert!(stats.scene_resolves >= 1);
        }
        eprintln!(
            "STATS {:?} pipelines {}",
            c.ctx.frame_stats(),
            c.ctx.cached_model_pipeline_count()
        );
    }
    let rgba = gpu::read_texture_rgba(&c.ctx, &c.target, SIDE, SIDE).map_err(anyhow::Error::msg)?;
    save_family_frame(name, samples, &rgba)?;
    if let Some(dir) = std::env::var_os("XIV_FRAME_IMAGES") {
        let dir = std::path::Path::new(&dir);
        if matches!(name, "face" | "dissolve") {
            for (attachment, texture) in c.ctx.scattering_attachments() {
                let hdr = gpu::read_texture_rgba16f(&c.ctx, texture, SIDE, SIDE)
                    .map_err(anyhow::Error::msg)?;
                std::fs::write(
                    dir.join(format!("{name}-{samples}-{attachment}.f32")),
                    bytemuck::cast_slice(&hdr),
                )?;
            }
        }
    }
    Ok(rgba)
}

#[test]
fn frame_plan_retail_model_and_mirror() -> Result<()> {
    let mut game = game()?;
    let gear = StandaloneSpec::Equipment {
        model_main: "131744".into(),
        model_sub: None,
        equip_slot_category: 4,
        race_id: 101,
        stain_ids: [0; 2],
        item_id: 30690,
    }
    .load(&mut game, None)?;
    let water = mesh(
        &mut game,
        "bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl",
    )?;
    for samples in [1, 4] {
        let mut c = Capture::new(samples)?;
        let model = c.ctx.create_model(&gear.model, gear.options.clone());
        capture_frame(
            &mut c,
            "gear",
            &model,
            [0.35, 0.08, 1.95, 0.02],
            Default::default(),
            &[],
            &[],
        )?;
        assert_eq!(c.ctx.optical_passes(), (false, false));
        assert!(!c.ctx.frame_stats().passes.contains(&"ScatterMrt"));
        let model = c.ctx.create_model(&water, Default::default());
        capture_frame(
            &mut c,
            "water",
            &model,
            [0.55, 0.78, 1.85, 0.],
            ModelRenderOptions {
                uv_scroll_time: 0.35,
                ..Default::default()
            },
            &[],
            &[],
        )?;
        assert_eq!(c.ctx.optical_passes(), (false, true));
    }
    Ok(())
}

#[test]
fn frame_plan_freckles_and_dissolve() -> Result<()> {
    let path = "chara/human/c0801/obj/face/f0209/model/c0801f0209_fac.mdl";
    let face = mesh(&mut game()?, path)?;
    for samples in [1, 4] {
        let mut c = Capture::new(samples)?;
        let model = c.ctx.create_model(
            &face,
            PreparedModelOptions::default().with_enabled_attribute_mask(u32::MAX),
        );
        let path = face.meshes[0].path.split('#').next().unwrap();
        assert!(model.accepts_dissolve_target(path));
        let dissolve = c
            .ctx
            .create_dissolve_resource(&model, path, 0, [None, None], [0, 0], 2)
            .map_err(anyhow::Error::msg)?;
        let mut rows = [[0.; 4]; 23];
        rows[5][0] = f32::from_bits(1);
        for i in 0..3 {
            rows[9 + i][i] = 1.;
            rows[13 + i][i] = 1.;
        }
        rows[10][1] = 0.;
        rows[11][2] = 0.;
        rows[9][0] = 5.;
        rows[12][0] = 1.;
        rows[22] = [0.02; 4];
        dissolve.update(c.ctx.queue(), &rows, 1, 1);
        let camera = [0.15, 0.08, 1.65, 0.];
        let options = ModelRenderOptions {
            light_yaw: 1.6,
            shadows_enabled: true,
            ao_mode: AoMode::Ssao,
            skin_screen_diffusion: true,
            bloom: false,
            ..Default::default()
        };
        let face = capture_frame(&mut c, "face", &model, camera, options, &[], &[])?;
        let full_depth = c.ctx.caster_coverage()?;
        let clipped = capture_frame(
            &mut c,
            "dissolve",
            &model,
            camera,
            options,
            &[],
            &[&dissolve],
        )?;
        assert!(face != clipped);
        let clipped_depth = c.ctx.caster_coverage()?;
        eprintln!("dissolve coverage [cascade, view] {full_depth:?} -> {clipped_depth:?}");
        assert!(
            clipped_depth
                .into_iter()
                .zip(full_depth)
                .all(|(after, before)| after < before)
        );
        if samples == 1 {
            // At this size SSAO and motion depth have identical raster grids.
            let temporal = ModelRenderOptions {
                taa_enabled: true,
                ..options
            };
            capture_frame(
                &mut c,
                "dissolve-motion",
                &model,
                camera,
                temporal,
                &[],
                &[&dissolve],
            )?;
            let (_, depth) = c.ctx.motion_textures().unwrap();
            let mask = gpu::read_texture_rgba(&c.ctx, depth, SIDE, SIDE)?;
            let coverage = mask
                .chunks_exact(4)
                .filter(|p| *p != 1f32.to_le_bytes())
                .count();
            let ao = gpu::read_texture_rgba(&c.ctx, c.ctx.ao_depth(), SIDE, SIDE)?;
            let mismatch = mask
                .chunks_exact(4)
                .zip(ao.chunks_exact(4))
                .filter(|(a, b)| (*a == 1f32.to_le_bytes()) != (*b == 1f32.to_le_bytes()))
                .count();
            eprintln!("dissolve motion depth {coverage}, SSAO mask mismatch {mismatch}");
            assert!(coverage > 0);
            assert_eq!(mismatch, 0);
        }
        let mapped = textured_dissolve(&c, &model, path, &mut rows)?;
        let noisy = capture_frame(
            &mut c,
            "dissolve-textured",
            &model,
            camera,
            options,
            &[],
            &[&mapped],
        )?;
        assert!(noisy != face && noisy != clipped);
        rows[5][1] = 0.;
        mapped.update(c.ctx.queue(), &rows, 1, 1);
        let undistorted = capture_frame(
            &mut c,
            "dissolve-noise",
            &model,
            camera,
            options,
            &[],
            &[&mapped],
        )?;
        assert!(noisy != undistorted);
        assert!(c.ctx.frame_stats().passes.contains(&"ScatterMrt"));
    }
    Ok(())
}

#[test]
fn frame_plan_oit_soft_screen_and_temporal_switch() -> Result<()> {
    for samples in [1, 4] {
        let mut c = Capture::new(samples)?;
        let mut mixed = layers();
        mixed.materials[0].shader_package_name = Some("characterocclusion.shpk".into());
        let model = c.ctx.create_model(&mixed, Default::default());
        let mut particles = c.ctx.create_vfx_particles(&[], &[]);
        let mut quad = laser_quad(0);
        quad.particle_type = Some(crate::assets::avfx::ParticleType::Quad);
        quad.laser = None;
        quad.soft_particle = true;
        quad.texture_indexes[0] = -2;
        quad.texture1_use_screen_copy = true;
        particles.update(&c.ctx, &[quad]);
        assert!(particles.scene_inputs.iter().any(|i| i.current));
        for (name, taa_enabled) in [
            ("screen", false),
            ("taa", true),
            ("off", false),
            ("restart", true),
        ] {
            capture_frame(
                &mut c,
                name,
                &model,
                [0., 0., 2., 0.],
                ModelRenderOptions {
                    weighted_oit: true,
                    taa_enabled,
                    msaa_samples: samples,
                    ..Default::default()
                },
                &[&particles],
                &[],
            )?;
            assert!(c.ctx.has_oit_resources());
            let passes = &c.ctx.frame_stats().passes;
            assert!(passes.contains(&"Snapshot") && passes.contains(&"SoftDepth"));
            assert_eq!(passes.iter().filter(|&&p| p == "Accumulate").count(), 2);
        }
    }
    Ok(())
}

#[test]
fn frame_target_rebinds_depth_and_resets_previous_scene() -> Result<()> {
    for samples in [1, 4] {
        let mut c = Capture::new(samples)?;
        let model = c.ctx.create_model(&layers(), Default::default());
        let mut particles = c.ctx.create_vfx_particles(&[], &[]);
        let mut quad = laser_quad(0);
        quad.particle_type = Some(crate::assets::avfx::ParticleType::Quad);
        quad.laser = None;
        quad.soft_particle = true;
        quad.texture_indexes[0] = -3;
        quad.texture1_use_screen_copy = true;
        particles.update(&c.ctx, &[quad]);
        let view = c.target.create_view(&Default::default());
        let draw = |c: &mut Capture, enabled: bool| -> Result<Vec<u8>> {
            let batch = [&particles];
            c.ctx.render_scene_with_vfx_batches(
                &[&model],
                &view,
                &c.depth,
                [SIDE; 2],
                0.,
                0.,
                2.,
                [0.; 2],
                Default::default(),
                if enabled { &batch } else { &[] },
                &[],
                &[],
            );
            let stats = c.ctx.frame_stats();
            eprintln!("history {samples}x {enabled} {stats:?}");
            assert_eq!(
                stats.history_copy_bytes,
                if enabled {
                    u64::from(SIDE) * u64::from(SIDE) * 8
                } else {
                    0
                }
            );
            assert!(!stats.passes.contains(&"Snapshot"));
            gpu::read_texture_rgba(&c.ctx, &c.target, SIDE, SIDE).map_err(anyhow::Error::msg)
        };
        let first = draw(&mut c, true)?;
        let initial_passes = c.ctx.frame_stats().render_passes;
        draw(&mut c, true)?;
        assert_eq!(c.ctx.frame_stats().new_bind_groups, 0);
        assert_eq!(c.ctx.frame_stats().render_passes + 1, initial_passes);
        c.depth = gpu::create_depth_texture(c.ctx.device(), SIDE, SIDE, samples)
            .create_view(&Default::default());
        draw(&mut c, true)?;
        assert_eq!(c.ctx.frame_stats().new_bind_groups, 1);
        draw(&mut c, false)?;
        let restart = draw(&mut c, true)?;
        assert_eq!(initial_passes, c.ctx.frame_stats().render_passes);
        assert!(first == restart);
    }
    Ok(())
}

#[test]
fn retail_material_families_1x_4x() -> Result<()> {
    let mut game = game()?;
    let mut weather = WorldEnvironment::from_lvb(
        &mut game,
        "bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb",
        0,
        0,
        4,
    )?
    .sample(61200.)?;
    weather.direction = -glam::Vec3::Z;
    for (name, path) in [
        ("glass", "chara/equipment/e6259/model/c0101e6259_met.mdl"),
        (
            "hair",
            "chara/human/c0101/obj/hair/h0001/model/c0101h0001_hir.mdl",
        ),
        (
            "iris",
            "chara/human/c0101/obj/face/f0001/model/c0101f0001_fac.mdl",
        ),
        ("e6220", "chara/equipment/e6220/model/c0101e6220_top.mdl"),
        (
            "d1015",
            "chara/demihuman/d1015/obj/equipment/e0001/model/d1015e0001_top.mdl",
        ),
        (
            "crystal",
            "bgcommon/hou/outdoor/general/0022/bgparts/gar_b0_m0022a.mdl",
        ),
        (
            "bgprop",
            "bgcommon/hou/outdoor/general/0117/bgparts/gar_b0_m0117.mdl",
        ),
        ("tree", "bg/ffxiv/fst_f1/fld/f1f1/bgparts/f1f1_b2_tree1.mdl"),
        (
            "shaft",
            "bg/ffxiv/sea_s1/dun/s1d4/bgparts/s1d4_u2_shaf1.mdl",
        ),
        ("fog", "bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl"),
        (
            "detail72",
            "bgcommon/hou/indoor/general/0072/bgparts/fun_b0_m0072.mdl",
        ),
        (
            "detail105",
            "bgcommon/hou/indoor/general/0105/bgparts/fun_b0_m0105.mdl",
        ),
    ] {
        let source = StandaloneSpec::Mesh {
            model: path.into(),
            materials: Default::default(),
            variant: if name == "d1015" { 2 } else { 1 },
            sklb: None,
        }
        .load(&mut game, None)?;
        eprintln!(
            "SAMPLE {name} {:?}",
            source
                .model
                .materials
                .iter()
                .map(|m| &m.shader_package_name)
                .collect::<Vec<_>>()
        );
        for samples in [1, 4] {
            let mut c = Capture::new(samples)?;
            let model = c.ctx.create_model(
                &source.model,
                PreparedModelOptions::default().with_enabled_attribute_mask(u32::MAX),
            );
            let options = ModelRenderOptions {
                weather: matches!(name, "fog" | "shaft").then_some(weather),
                vertical_fog_opacity: [0.35, 0.8],
                vertical_fog_sky: true,
                uv_scroll_time: 0.35,
                ..Default::default()
            };
            let rgba = c.draw(&model, [0.4, 0.15, 2., 0.], options)?;
            save_family_frame(name, samples, &rgba)?;
        }
    }
    Ok(())
}

pub(super) fn save_family_frame(name: &str, samples: u32, rgba: &[u8]) -> Result<()> {
    anyhow::ensure!(rgba.len() == (SIDE * SIDE * 4) as usize);
    anyhow::ensure!(
        rgba.chunks_exact(4).any(|px| px != &rgba[..4]),
        "{name} is a flat frame"
    );
    let file = format!("{name}-{samples}.rgba");
    if let Some(dir) = std::env::var_os("XIV_FRAME_IMAGES") {
        std::fs::write(std::path::Path::new(&dir).join(&file), rgba)?;
    }
    if let Some(dir) = std::env::var_os("XIV_FRAME_BASELINE") {
        let expected = std::fs::read(std::path::Path::new(&dir).join(&file))?;
        anyhow::ensure!(
            expected.len() == rgba.len(),
            "{file} has a different frame size"
        );
        if let Some(i) = expected.iter().zip(rgba).position(|(a, b)| a != b) {
            anyhow::bail!("{file} differs at byte {i}: {} vs {}", expected[i], rgba[i]);
        }
    }
    Ok(())
}

#[test]
fn shadow_ssao_transparent_receiver() -> Result<()> {
    let mut scene = layers();
    for i in 0..2 {
        scene.materials[i] = fallback_material();
        scene.materials[i].slot = i;
    }
    for (i, mesh) in scene.meshes.iter_mut().enumerate() {
        let (extent, z) = [(2., 0.), (0.55, 0.07), (0.45, 0.4)][i];
        for v in &mut mesh.vertices {
            v.position = [
                (v.position[0] - 0.32) * extent + i as f32 * 0.05,
                (v.position[1] - 0.32) * extent,
                z,
            ];
        }
    }
    for samples in [1, 4] {
        let mut c = Capture::new(samples)?;
        let model = c.ctx.create_model(&scene, Default::default());
        let camera = [0.25, 0.1, 2.4, 0.];
        let mut options = ModelRenderOptions {
            light_yaw: 1.2,
            bloom: false,
            ..Default::default()
        };
        let mut plane = scene.clone();
        plane.meshes.truncate(1);
        let receiver = c.ctx.create_model(&plane, Default::default());
        let unshadowed = c.draw(&receiver, camera, options)?;
        let self_shadow = c.draw(
            &receiver,
            camera,
            ModelRenderOptions {
                shadows_enabled: true,
                ..options
            },
        )?;
        assert!(
            unshadowed == self_shadow,
            "obliquely lit receiver self-shadowed"
        );
        let lit = c.draw(&model, camera, options)?;
        options.shadows_enabled = true;
        let shadow = c.draw(&model, camera, options)?;
        assert!(lit != shadow);
        options.ao_mode = AoMode::Ssao;
        let ao = c.draw(&model, camera, options)?;
        assert!(shadow != ao);
        save_family_frame("shadow-ssao", samples, &ao)?;
        options.ao_mode = AoMode::Gtao;
        let gtao = c.draw(&model, camera, options)?;
        assert_ne!(gtao, shadow);
        assert_ne!(gtao, ao);
        save_family_frame("shadow-gtao", samples, &gtao)?;
        save_family_frame("shadow", samples, &shadow)?;
        save_family_frame("lit", samples, &lit)?;
    }
    Ok(())
}

fn textured_dissolve(
    c: &Capture,
    model: &ModelInstance,
    path: &str,
    rows: &mut [[f32; 4]; 23],
) -> Result<VfxDissolveResource> {
    use crate::assets::avfx::{AvfxFile, decode_atex_rgba};
    let mut game = game()?;
    let effect =
        AvfxFile::parse(&game.read("chara/monster/m0029/obj/body/b0001/vfx/eff/vm0010.avfx")?)
            .map_err(anyhow::Error::msg)?;
    let tex = decode_atex_rgba(&game.read(&effect.texture_paths[0])?).unwrap();
    eprintln!("Dissolve {:?}", effect.texture_paths);
    let mapped = c
        .ctx
        .create_dissolve_resource(model, path, 0, [Some(&tex), Some(&tex)], [0; 2], 2)
        .map_err(anyhow::Error::msg)?;
    rows[5] = [0., f32::from_bits(1), 0., 0.];
    rows[3] = [0.45, 0., 0.5, 0.2];
    rows[4][3] = 0.17;
    for i in [17, 19] {
        rows[i][0] = (i - 15) as f32;
        rows[i + 1][1] = (i - 15) as f32;
    }
    mapped.update(c.ctx.queue(), rows, 1, 1);

    Ok(mapped)
}

#[test]
fn stockings_index_and_two_dissolve_maps_share_the_main_pipeline() -> Result<()> {
    let (actor, slot) = stockings_actor()?;
    assert!(actor.model.materials[slot].index_texture.is_some());
    let mesh = actor
        .model
        .meshes
        .iter()
        .find(|m| m.material_slot == slot)
        .unwrap();
    let path = mesh.path.split('#').next().unwrap();
    let mut c = Capture::new(1)?;
    let mut scene = crate::scene::Scene::new();
    let mut env = crate::scene::SceneEnvironment::default();
    env.probe.mode = crate::scene::EnvProbeMode::RetailStudio;
    pollster::block_on(
        scene.set_environment_async(env, &crate::assets::SyncResource::new(&mut game()?)),
    );
    assert!(scene.probes.maps.is_some());
    c.ctx.set_environment_probes(&scene);
    let model = c.ctx.create_model(&actor.model, actor.options);
    assert!(model.accepts_dissolve_target(path));
    let camera = [0.45, 0.05, 2., 0.];
    let options = ModelRenderOptions::default();
    let plain = c.draw(&model, camera, options)?;
    assert!(
        c.ctx
            .compiled_material_shaders()
            .contains(&(MaterialLayoutKind::CharacterStockings, false))
    );

    let mut rows = [[0.; 4]; 23];
    for i in 0..3 {
        rows[9 + i][i] = 1.;
        rows[13 + i][i] = 1.;
    }
    let mapped = textured_dissolve(&c, &model, path, &mut rows)?;
    let noisy = capture_frame(
        &mut c,
        "stockings-dissolve",
        &model,
        camera,
        options,
        &[],
        &[&mapped],
    )?;
    rows[5][1] = 0.;
    mapped.update(c.ctx.queue(), &rows, 1, 1);
    let undistorted = capture_frame(
        &mut c,
        "stockings-noise",
        &model,
        camera,
        options,
        &[],
        &[&mapped],
    )?;
    assert!(noisy != plain && noisy != undistorted && undistorted != plain);
    Ok(())
}

#[test]
fn sparse_shadow_slots_and_sixteenth_spot_are_independent() -> Result<()> {
    use crate::scene::{LocalLight, LocalLightKind};
    let mut scene = layers();
    scene.meshes.truncate(1);
    scene.materials = vec![fallback_material()];
    let plane = &mut scene.meshes[0];
    plane.path = "bgcommon/test/spot.mdl#mesh0".into();
    let mut corner = plane.vertices[0].clone();
    plane.vertices.clear();
    for [x, y] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
        corner.position = [x, y, 0.];
        plane.vertices.push(corner.clone());
    }
    plane.indices = vec![0, 1, 2, 0, 2, 3];
    let mut c = Capture::new(1)?;
    let model = c.ctx.create_model(&scene, Default::default());
    let (center, radius) = crate::render::model::context::scene_bounds(&[&model]);
    let point = LocalLight {
        kind: LocalLightKind::Point,
        position: [center[0], center[1], radius],
        color: [0., 0., 0.],
        radius: radius * 3.,
        shadow_slot: None,
    };
    let mut lights = vec![point; 16];
    lights[4].shadow_slot = Some(1);
    lights[15] = LocalLight {
        kind: LocalLightKind::Spot {
            direction: [0., 0., -1.],
            inner_cone: 0.09,
            outer_cone: 0.18,
        },
        color: [1., 0., 0.],
        shadow_slot: Some(3),
        ..point
    };
    let camera = [0., 0., 2., 0.];
    let mut draw = |lights: Vec<LocalLight>, quality_tier| -> Result<_> {
        let o = ModelRenderOptions {
            quality_tier,
            local_lights: Some(lights.try_into().unwrap()),
            bloom: false,
            key_light_intensity: 0.,
            ambient_intensity: 0.,
            ..Default::default()
        };
        let rgba = c.draw(&model, camera, o)?;
        let layers = c
            .ctx
            .frame_ledger()
            .targets
            .iter()
            .find(|t| t.name == "point shadows")
            .map_or(0, |t| t.layers);
        Ok((rgba, layers))
    };
    let (spot, layers) = draw(lights.clone(), QualityTier::High)?;
    assert_eq!(layers, 4);
    let (dark, layers) = draw(lights[..15].to_vec(), QualityTier::High)?;
    assert_eq!(layers, 2);
    lights[4].shadow_slot = Some(3);
    lights[15].shadow_slot = Some(1);
    assert_eq!(draw(lights.clone(), QualityTier::High)?.0, spot);
    assert_eq!(draw(lights.clone(), QualityTier::Low)?.1, 0);
    lights[15].kind = LocalLightKind::Point;
    let (omni, _) = draw(lights, QualityTier::High)?;
    // The lamp is one radius in front of the receiver, the camera two radii away.
    for angle in [0.04_f32, 0.135, 0.21] {
        let x = (SIDE as f32 * 0.25 * angle.tan() / (22.5_f32.to_radians()).tan()) as usize;
        let p = 4 * ((SIDE * SIDE / 2 + SIDE / 2) as usize + x);
        eprintln!(
            "angle {angle}: spot {}, point {}, baseline {}",
            spot[p], omni[p], dark[p]
        );
        assert!(omni[p] > dark[p]);
        if angle < 0.09 {
            assert_eq!(spot[p], omni[p]);
        } else if angle > 0.18 {
            assert_eq!(spot[p], dark[p]);
        } else {
            assert!(dark[p] < spot[p] && spot[p] < omni[p]);
        }
    }
    Ok(())
}
