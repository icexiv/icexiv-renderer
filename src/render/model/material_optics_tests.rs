use super::*;
use crate::assets::model::{ModelMaterialCharacterColors, ModelTextureTexelLayout};
use crate::assets::{LoadedModel, Resource, SqPackResource};
use crate::render::test_support as gpu;
use crate::scene::standalone::StandaloneSpec;
use crate::scene::world_environment::WorldEnvironment;
use anyhow::Result;

const SIDE: u32 = 384;

fn game() -> Result<SqPackResource> {
    Ok(SqPackResource::from_existing(std::env::var(
        "XIV_GAME_DIR",
    )?))
}

fn mesh(game: &mut SqPackResource, path: &str) -> Result<LoadedModel> {
    Ok(StandaloneSpec::Mesh {
        model: path.to_owned(),
        materials: Default::default(),
        variant: 1,
        sklb: None,
    }
    .load(game, None)?
    .model)
}

struct Capture {
    ctx: ModelRenderContext,
    target: wgpu::Texture,
    depth: wgpu::TextureView,
}

impl Capture {
    fn new(samples: u32) -> Result<Self> {
        gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
        let adapter =
            pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
        eprintln!("GPU {:?}", adapter.get_info());
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: ModelRenderContext::required_limits(adapter.limits()),
                ..Default::default()
            }))?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = gpu::create_target_texture(&device, SIDE, SIDE, format);
        let depth = gpu::create_depth_texture(&device, SIDE, SIDE, samples)
            .create_view(&Default::default());
        Ok(Self {
            ctx: ModelRenderContext::new_with_msaa(device, queue, format, samples),
            target,
            depth,
        })
    }

    fn draw(
        &mut self,
        model: &ModelInstance,
        camera: [f32; 4],
        options: ModelRenderOptions,
    ) -> Result<Vec<u8>> {
        self.draw_models(&[model], camera, options)
    }

    fn draw_models(
        &mut self,
        models: &[&ModelInstance],
        camera: [f32; 4],
        options: ModelRenderOptions,
    ) -> Result<Vec<u8>> {
        let [yaw, pitch, zoom, pan] = camera;
        self.ctx.render_scene(
            models,
            &self.target.create_view(&Default::default()),
            &self.depth,
            [SIDE; 2],
            yaw,
            pitch,
            zoom,
            [0., pan],
            options,
            None,
            &[],
            &[],
        );
        gpu::read_texture_rgba(&self.ctx, &self.target, SIDE, SIDE).map_err(anyhow::Error::msg)
    }
}

pub(crate) fn compare(name: &str, before: &[u8], after: &[u8]) -> Result<()> {
    let mut changed = 0;
    let mut significant = 0;
    let mut peak = 0;
    let mut sheet = image::RgbImage::new(SIDE * 3, SIDE);
    for (i, (a, b)) in before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .enumerate()
    {
        let diff: [u8; 3] = std::array::from_fn(|c| a[c].abs_diff(b[c]));
        let maximum = *diff.iter().max().unwrap();
        changed += usize::from(maximum > 0);
        significant += usize::from(maximum >= 8);
        peak = peak.max(maximum);
        let x = i as u32 % SIDE;
        let y = i as u32 / SIDE;
        sheet.put_pixel(x, y, image::Rgb(a[..3].try_into()?));
        sheet.put_pixel(x + SIDE, y, image::Rgb(b[..3].try_into()?));
        sheet.put_pixel(
            x + 2 * SIDE,
            y,
            image::Rgb(diff.map(|v| v.saturating_mul(8))),
        );
    }
    eprintln!("{name}: {changed} changed, {significant} >=8, peak {peak}");
    if let Some(dir) = std::env::var_os("XIV_OPTICS_IMAGES") {
        sheet.save(std::path::Path::new(&dir).join(format!("{name}.png")))?;
    }
    anyhow::ensure!(changed > 12, "{name} has no distinct material response");
    Ok(())
}

#[test]
fn legacy_default_specular_uses_each_rgb_channel_after_sampling() -> Result<()> {
    let mut capture = Capture::new(1)?;
    let mut model = mesh(
        &mut game()?,
        "chara/monster/m8100/obj/body/b0001/model/m8100b0001.mdl",
    )?;
    let material = &model.materials[0];
    assert_eq!(material_legacy_specular_mode(material), 1.0);
    let index = material.mask_texture.expect("Compatibility specular map");
    let mut render = |rgba: [u8; 4], specular: f32| {
        for row in model.materials[0].color_table_rows.as_mut().unwrap() {
            row.specular = [specular; 3];
        }
        let map = &mut model.textures[index];
        map.bc = None;
        map.rgba = rgba.repeat(usize::from(map.width) * usize::from(map.height));
        let instance = capture.ctx.create_model(&model, Default::default());
        capture.draw(
            &instance,
            [0.35, 0.1, 2.8, 0.],
            ModelRenderOptions {
                bloom: false,
                ..Default::default()
            },
        )
    };
    // Halving the encoded sample must match quartering the linear table tint.
    let half = render([64, 64, 64, 255], 1.0)?;
    let quarter = render([128, 128, 128, 255], 0.25)?;
    assert!(half.iter().zip(quarter).all(|(a, b)| a.abs_diff(b) <= 1));

    let black = render([0, 0, 0, 255], 1.0)?;
    for channel in 0..3 {
        let mut tint = [0, 0, 0, 255];
        tint[channel] = 128;
        let tinted = render(tint, 1.0)?;
        let mut changes = [0usize; 3];
        for (a, b) in black.chunks_exact(4).zip(tinted.chunks_exact(4)) {
            for c in 0..3 {
                changes[c] += usize::from(b[c].saturating_sub(a[c]) >= 8);
            }
        }
        assert!(
            changes[channel] > 100,
            "missing channel {channel}: {changes:?}"
        );
        assert!(changes[channel] > changes[(channel + 1) % 3] * 2);
        assert!(changes[channel] > changes[(channel + 2) % 3] * 2);
    }
    Ok(())
}

#[test]
fn color_table_emissive_ignores_unused_rows_and_keeps_indexed_emission() -> Result<()> {
    let mut capture = Capture::new(1)?;
    let mut game = game()?;
    let options = ModelRenderOptions {
        bloom: false,
        ..Default::default()
    };

    // 1. w1703b0001: Row 6 has bright green emissive [0.167, 0.893, 0.014], but _id.tex
    //    only references pairs 10-15 (all emissive = 0). Zeroing Row 6 must not change a pixel.
    let book = mesh(
        &mut game,
        "chara/weapon/w1703/obj/body/b0001/model/w1703b0001.mdl",
    )?;
    let book_mat = &book.materials[0];
    let book_rows = book_mat
        .active_color_table()
        .expect("w1703b0001 active ColorTable");
    assert!(book_rows[6].emissive[1] > 0.85);
    assert!(!book_mat.color_table_coverage.unwrap().emits(book_rows));
    assert_eq!(book_mat.emissive_color, [0.0, 0.0, 0.0]);
    assert!(book_mat.has_emission_map());

    let mut book_no_row6 = book.clone();
    book_no_row6.materials[0].color_table_rows.as_mut().unwrap()[6].emissive = [0.0; 3];
    let inst_book = capture.ctx.create_model(&book, Default::default());
    let inst_book_zero = capture.ctx.create_model(&book_no_row6, Default::default());
    let frame_book = capture.draw(&inst_book, [0.4, 0.15, 2.2, 0.0], options.clone())?;
    let frame_book_zero = capture.draw(&inst_book_zero, [0.4, 0.15, 2.2, 0.0], options.clone())?;
    assert_eq!(
        frame_book, frame_book_zero,
        "unused ColorTable Row 6 must produce zero pixel difference on w1703b0001"
    );

    // 2. A retail ColorTable weapon/equipment whose _id.tex genuinely indexes an emitting row
    //    must still render visible per-pixel ColorTable emission.
    let glowing = StandaloneSpec::Weapon {
        model_main: (5004u64 | (8 << 16) | (4 << 32)).to_string(),
        model_sub: None,
        stain_ids: [0; 2],
        item_id: 0,
        resident: false,
        hidden_attributes: Vec::new(),
    }
    .load(&mut game, None)?
    .model;
    let has_indexed_emission = glowing.materials.iter().any(|m| {
        m.emissive_texture.is_none()
            && m.active_color_table()
                .zip(m.color_table_coverage)
                .is_some_and(|(rows, cov)| cov.emits(rows))
    });
    assert!(
        has_indexed_emission,
        "expected w5004b0008 v4 to have indexed ColorTable emission"
    );
    let mut unlit = glowing.clone();
    for m in &mut unlit.materials {
        if let Some(rows) = m.color_table_rows.as_mut() {
            for row in rows {
                row.emissive = [0.0; 3];
            }
        }
    }
    let inst_glow = capture.ctx.create_model(&glowing, Default::default());
    let inst_unlit = capture.ctx.create_model(&unlit, Default::default());
    let frame_glow = capture.draw(&inst_glow, [0.4, 0.15, 1.5, 0.0], options.clone())?;
    let frame_unlit = capture.draw(&inst_unlit, [0.4, 0.15, 1.5, 0.0], options)?;
    let (mut brightened, mut peak) = (0usize, 0u8);
    for (g, u) in frame_glow.chunks_exact(4).zip(frame_unlit.chunks_exact(4)) {
        let diff = (0..3).map(|c| g[c].saturating_sub(u[c])).max().unwrap();
        brightened += usize::from(diff >= 16);
        peak = peak.max(diff);
    }
    assert!(
        brightened > 50 && peak >= 64,
        "indexed ColorTable emission must visibly brighten pixels: brightened={brightened}, peak={peak}"
    );
    Ok(())
}

#[test]
fn retail_water_caustics_project_on_captured_beds_at_two_phases() -> Result<()> {
    let mut game = game()?;
    for (name, path, camera) in [
        (
            "stream",
            "bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl",
            [0.55, 0.78, 1.85, 0.],
        ),
        (
            "pool",
            "bg/ex1/01_roc_r2/dun/r2d2/bgparts/r2d2_a0_stc58.mdl",
            [0.55, 0.72, 1.45, -0.42],
        ),
    ] {
        let model = mesh(&mut game, path)?;
        for samples in [1, 4] {
            let mut capture = Capture::new(samples)?;
            let mut control = model.clone();
            let mut powers = Vec::new();
            let mut volume_index = None;
            for m in &mut control.materials {
                if let Some(optics) = &mut m.package.water_optics {
                    let index = m
                        .package
                        .water_caustics_texture
                        .expect("retail water loads its common volume");
                    assert_eq!(model.textures[index].array_size, 32);
                    assert_eq!(volume_index.get_or_insert(index), &index);
                    powers.push(optics.caustics_power);
                    optics.caustics_power = 0.;
                }
            }
            powers.sort_by(f32::total_cmp);
            powers.dedup();
            let expected = if name == "pool" {
                &[0.1][..]
            } else {
                &[0.25, 0.5][..]
            };
            assert_eq!(powers, expected);
            let instance = capture.ctx.create_model(&control, Default::default());
            let phases = [0.35, 1.75].map(|uv_scroll_time| ModelRenderOptions {
                uv_scroll_time,
                bloom: false,
                ..Default::default()
            });
            let before = [
                capture.draw(&instance, camera, phases[0])?,
                capture.draw(&instance, camera, phases[1])?,
            ];
            let env_only = capture.draw(
                &instance,
                camera,
                ModelRenderOptions {
                    water_screen_reflections: false,
                    ..phases[0]
                },
            )?;
            compare(
                &format!("{name}-{samples}x-reflection"),
                &env_only,
                &before[0],
            )?;
            let instance = capture.ctx.create_model(&model, Default::default());
            let mut previous_delta = None;
            for (i, options) in phases.into_iter().enumerate() {
                let after = capture.draw(&instance, camera, options)?;
                compare(&format!("{name}-{samples}x-{i}"), &before[i], &after)?;
                let delta: Vec<_> = after
                    .iter()
                    .zip(&before[i])
                    .map(|(a, b)| a.abs_diff(*b))
                    .collect();
                if let Some(first) = previous_delta.replace(delta.clone()) {
                    assert!(
                        first != delta,
                        "the caustic contribution must change with the clock"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn retail_crystal_cube_rotation_and_instance_emission() -> Result<()> {
    let mut capture = Capture::new(1)?;
    let model = mesh(
        &mut game()?,
        "bgcommon/hou/outdoor/general/0022/bgparts/gar_b0_m0022a.mdl",
    )?;
    let instance = capture.ctx.create_model(&model, Default::default());
    let camera = [0.65, 0.35, 2.7, 0.];
    let options = ModelRenderOptions {
        bloom: false,
        ..Default::default()
    };
    let baseline = capture.draw(&instance, camera, options)?;
    let rotated = capture.draw(
        &instance,
        camera,
        ModelRenderOptions {
            env_rotation: glam::Quat::from_rotation_y(1.2),
            ..options
        },
    )?;
    compare("crystal-yaw", &baseline, &rotated)?;

    let mut game = game()?;
    let lvb = "bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb";
    let clear = WorldEnvironment::from_lvb(&mut game, lvb, 0, 0, 1)?;
    let fog = WorldEnvironment::from_lvb(&mut game, lvb, 0, 0, 4)?;
    let transition = ModelRenderOptions {
        weather: Some(clear.transition(&fog, 12. * 3600., 0.5)?),
        ..options
    };
    let weather = capture.draw(&instance, camera, transition)?;
    let weather_rotated = capture.draw(
        &instance,
        camera,
        ModelRenderOptions {
            env_rotation: glam::Quat::from_rotation_y(1.2),
            ..transition
        },
    )?;
    compare("crystal-weather-yaw", &weather, &weather_rotated)?;
    compare("crystal-yaw-weather", &rotated, &weather_rotated)?;
    instance.set_crystal_emission(&capture.ctx, [0.1, 0.8, 1.], 0.8, 0.6);
    let emission = capture.draw(&instance, camera, options)?;
    compare("crystal-instance", &baseline, &emission)?;
    let lit = capture.draw(
        &instance,
        camera,
        ModelRenderOptions {
            light_yaw: 2.4,
            key_light_intensity: 0.4,
            ambient_intensity: 0.6,
            ..options
        },
    )?;
    compare("crystal-light", &emission, &lit)
}

fn paint_face(game: &mut SqPackResource, model: &mut LoadedModel) -> Result<()> {
    let path = "chara/common/texture/decal_face/_decal_26.tex";
    let bytes = game.read(path)?;
    let tex = icexiv_data::tex::Tex::parse(&bytes)?;
    let index = model.textures.len();
    model.textures.push(ModelTexture {
        path: path.into(),
        kind: ModelTextureKind::BaseColor,
        width: tex.width(),
        height: tex.height(),
        texel_layout: ModelTextureTexelLayout::Standard,
        array_size: 1,
        array_layer_height: tex.height(),
        cube_mips: vec![],
        rgba: tex.mip(0).unwrap().decode_rgba8(64 << 20)?,
        rgba_f32: None,
        bc: None,
    });
    for m in &mut model.materials {
        if m.shader_package_name.as_deref() == Some("skin.shpk") {
            m.character_colors = Some(ModelMaterialCharacterColors {
                decal_texture: Some(index),
                colors: crate::render::CharacterAppearanceColors {
                    skin: [0.86, 0.64, 0.52, 1.],
                    decal: [0.75, 0.08, 0.05, 0.95],
                    ..Default::default()
                },
            });
        }
    }
    Ok(())
}

#[test]
fn retail_face_paint_transform_and_side_lit_diffusion() -> Result<()> {
    let mut game = game()?;
    let mut capture = Capture::new(1)?;
    for race in ["c0101", "c0201"] {
        let mut face = mesh(
            &mut game,
            &format!("chara/human/{race}/obj/face/f0001/model/{race}f0001_fac.mdl"),
        )?;
        paint_face(&mut game, &mut face)?;
        let instance = capture.ctx.create_model(&face, Default::default());
        let camera = [0.45, 0.08, 2.3, 0.];
        let options = ModelRenderOptions {
            light_yaw: 2.4,
            bloom: false,
            ..Default::default()
        };
        let baseline = capture.draw(&instance, camera, options)?;
        let narrow = capture.draw(
            &instance,
            camera,
            ModelRenderOptions {
                skin_diffusion_strength: 0.,
                ..options
            },
        )?;
        compare(&format!("{race}-diffusion"), &narrow, &baseline)?;
        instance.set_face_paint_uv(&capture.ctx, [-1., 0.9], [1., 0.04]);
        let painted = capture.draw(&instance, camera, options)?;
        compare(&format!("{race}-paint"), &baseline, &painted)?;
        instance.set_face_paint_uv(&capture.ctx, [1., 1.], [0., 0.]);
        assert!(
            capture.draw(&instance, camera, options)? == baseline,
            "neutral UV must restore the face"
        );
    }
    Ok(())
}

#[test]
fn retail_wrinkle_mask_controls_second_face_normal() -> Result<()> {
    let mut capture = Capture::new(1)?;
    let face = mesh(
        &mut game()?,
        "chara/human/c0801/obj/face/f0209/model/c0801f0209_fac.mdl",
    )?;
    let instance = capture.ctx.create_model(&face, Default::default());
    let camera = [0.35, 0.12, 2.2, 0.];
    let options = ModelRenderOptions {
        light_yaw: 1.6,
        bloom: false,
        ..Default::default()
    };
    let baseline = capture.draw(&instance, camera, options)?;
    instance.set_wrinkle_weights(&capture.ctx, [[0.8, 0.2]; 6]);
    let flexed = capture.draw(&instance, camera, options)?;
    compare("c0801-wrinkle", &baseline, &flexed)?;
    instance.set_wrinkle_weights(&capture.ctx, [[0., 0.]; 6]);
    assert!(
        capture.draw(&instance, camera, options)? == baseline,
        "zero expression must restore the base normal"
    );
    Ok(())
}

fn region_delta(before: &[u8], after: &[u8], [x0, y0, x1, y1]: [usize; 4]) -> [u32; 3] {
    let mut sum = [0; 3];
    for y in y0..y1 {
        for x in x0..x1 {
            let i = (y * SIDE as usize + x) * 4;
            for channel in 0..3 {
                sum[channel] += u32::from(before[i + channel].abs_diff(after[i + channel]));
            }
        }
    }
    sum
}

#[test]
fn retail_expression_diffusion_and_wrinkles_1x_4x() -> Result<()> {
    let mut game = game()?;
    for (race, face_id, rig_id, clip) in [
        ("c0101", "f0001", "f0002", "flash"),
        ("c0201", "f0001", "f0002", "laugh"),
        ("c0801", "f0209", "f0210", "angry_wrk"),
    ] {
        let face = mesh(
            &mut game,
            &format!("chara/human/{race}/obj/face/{face_id}/model/{race}{face_id}_fac.mdl"),
        )?;
        let (sk, matrices, weights) =
            crate::scene::actor::face::retail_expression(&mut game, race, rig_id, clip)?;
        assert_eq!(weights.iter().flatten().any(|&w| w > 0.01), race == "c0801");
        for samples in [1, 4] {
            let mut capture = Capture::new(samples)?;
            let mut model = capture.ctx.create_model_with_skeleton(
                &face,
                PreparedModelOptions::default().with_enabled_attribute_names(vec![
                    "atr_mim".into(),
                    "atr_kao".into(),
                    "atr_lod".into(),
                ]),
                Some(&sk),
            );
            let joints = model
                .joint_names()
                .iter()
                .map(|name| {
                    sk.bone_index(name)
                        .map_or(crate::assets::IDENTITY_MAT4, |i| matrices[i])
                })
                .collect::<Vec<_>>();
            model.update_joint_matrices(&capture.ctx, &joints);
            let camera = [0.45, 0.08, 2.3, 0.];
            let options = ModelRenderOptions {
                light_yaw: if race == "c0801" { 1.6 } else { 2.4 },
                bloom: false,
                ..Default::default()
            };
            let off = ModelRenderOptions {
                skin_screen_diffusion: false,
                ..options
            };
            let neutral = capture.draw(&model, camera, off)?;
            assert_eq!(capture.ctx.optical_passes(), (false, false));
            model.set_wrinkle_weights(&capture.ctx, weights);
            let before = capture.draw(&model, camera, off)?;
            if race == "c0801" {
                compare(
                    &format!("{race}-{clip}-wrinkles-{samples}x"),
                    &neutral,
                    &before,
                )?;
            } else {
                assert!(neutral == before);
            }
            let after = capture.draw(&model, camera, options)?;
            assert_eq!(capture.ctx.optical_passes(), (true, false));
            compare(&format!("{race}-{clip}-sss-{samples}x"), &before, &after)?;
            if race == "c0201" {
                // Interior eye region in the fixed 384 px laugh crop.
                assert_eq!(region_delta(&before, &after, [182, 197, 205, 203]), [0; 3]);
            }
            if race == "c0101" {
                let hair = mesh(
                    &mut game,
                    "chara/human/c0101/obj/hair/h0001/model/c0101h0001_hir.mdl",
                )?;
                let mut hair = capture.ctx.create_model(
                    &hair,
                    PreparedModelOptions::default().with_enabled_attribute_mask(u32::MAX),
                );
                let (center, radius) = model.bounds_sphere();
                hair.set_bounds_sphere(center, radius);
                let side = [0.98, 0.08, 2.65, 0.];
                let before = capture.draw_models(&[&model, &hair], side, off)?;
                let after = capture.draw_models(&[&model, &hair], side, options)?;
                compare(&format!("hairline-{samples}x"), &before, &after)?;
                assert_eq!(region_delta(&before, &after, [165, 52, 265, 128]), [0; 3]);
                for roi in [
                    [249, 183, 298, 242],
                    [54, 220, 90, 247],
                    [106, 225, 185, 273],
                ] {
                    let [r, g, b] = region_delta(&before, &after, roi);
                    assert!(
                        r > g && g > b && b > 0,
                        "ear/nose/cheek response at {roi:?}: {r} {g} {b}"
                    );
                }
            }
        }
    }
    Ok(())
}

#[test]
fn retail_planar_reflections_1x_4x() -> Result<()> {
    let mut game = game()?;
    for (name, path, camera) in [
        (
            "stream",
            "bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl",
            [0.55, 0.78, 1.85, 0.],
        ),
        (
            "grazing",
            "bg/ex1/01_roc_r2/dun/r2d2/bgparts/r2d2_a0_stc58.mdl",
            [0.32, 0.24, 1.35, -0.58],
        ),
        (
            "pool",
            "bg/ex1/01_roc_r2/dun/r2d2/bgparts/r2d2_a0_stc58.mdl",
            [0.55, 0.72, 1.45, -0.42],
        ),
    ] {
        let model = mesh(&mut game, path)?;
        for samples in [1, 4] {
            let mut capture = Capture::new(samples)?;
            let instance = capture.ctx.create_model(&model, Default::default());
            for (i, uv_scroll_time) in [0.35, 1.75].into_iter().enumerate() {
                let options = ModelRenderOptions {
                    bloom: false,
                    uv_scroll_time,
                    ..Default::default()
                };
                let before = capture.draw(
                    &instance,
                    camera,
                    ModelRenderOptions {
                        water_planar_reflections: false,
                        ..options
                    },
                )?;
                if i == 0 {
                    assert_eq!(capture.ctx.optical_passes(), (false, false));
                }
                let after = capture.draw(&instance, camera, options)?;
                assert_eq!(capture.ctx.optical_passes(), (false, true));
                compare(&format!("{name}-planar-{samples}x-{i}"), &before, &after)?;
            }
        }
    }
    Ok(())
}

#[test]
fn retail_30690_standalone_skips_diffusion_and_planar_passes() -> Result<()> {
    let bundle = StandaloneSpec::Equipment {
        model_main: "131744".into(),
        model_sub: None,
        equip_slot_category: 4,
        race_id: 101,
        stain_ids: [0; 2],
        item_id: 30690,
    }
    .load(&mut game()?, None)?;
    for samples in [1, 4] {
        let mut capture = Capture::new(samples)?;
        let model = capture
            .ctx
            .create_model(&bundle.model, bundle.options.clone());
        capture.draw(&model, [0.35, 0.08, 1.95, 0.02], Default::default())?;
        assert!(capture.ctx.cached_model_pipeline_count() > 0);
        assert_eq!(capture.ctx.cached_refraction_pipeline_count(), 0);
        assert!(!capture.ctx.has_oit_resources());
        assert!(capture.ctx.unused_environment_resources());
        assert_eq!(capture.ctx.optical_passes(), (false, false));
    }
    Ok(())
}

#[test]
fn retail_bgprop_dynamic_field_phases() -> Result<()> {
    let mut game = game()?;
    for samples in [1, 4] {
        let mut capture = Capture::new(samples)?;
        let prop = mesh(
            &mut game,
            "bgcommon/hou/outdoor/general/0117/bgparts/gar_b0_m0117.mdl",
        )?;
        assert!(prop.meshes.iter().any(|m| {
            prop.materials[m.material_slot]
                .shader_package_name
                .as_deref()
                == Some("bgprop.shpk")
                && m.vertices
                    .iter()
                    .any(|v| v.color1.is_some_and(|c| c[0] > 0.))
        }));
        let model = capture.ctx.create_model(&prop, Default::default());
        let camera = [0.45, 0.15, 2.3, 0.];
        let still = capture.draw(&model, camera, Default::default())?;
        let mut frames = Vec::new();
        for phase in [0., std::f32::consts::PI] {
            let field: Vec<_> = (0..64)
                .map(|i| [0.25 * (phase + (i % 8) as f32 * 0.2).cos(), 0.])
                .collect();
            capture
                .ctx
                .set_dynamic_wave(8, [0.; 2], 5., 1., 1., 3., &field)?;
            frames.push(capture.draw(&model, camera, Default::default())?);
        }
        for (idx, rgba) in frames.iter().enumerate() {
            frame_tests::save_family_frame(&format!("wave-0117-{idx}"), samples, rgba)?;
        }
        compare("prop-phases", &frames[0], &frames[1])?;
        capture
            .ctx
            .set_dynamic_wave(0, [0.; 2], 0., 0., 0., 0., &[])?;
        assert!(still == capture.draw(&model, camera, Default::default())?);
    }
    Ok(())
}

#[test]
fn retail_cloud_stars_moon_and_probe_transition() -> Result<()> {
    use crate::scene::world_environment::{LocalProbe, RegionWeather};
    use glam::Vec3;
    let mut game = game()?;
    let source = crate::assets::SyncResource::new(&mut game);
    let region = pollster::block_on(RegionWeather::lookup(&source, 641, 1400))?;
    let clear = pollster::block_on(region.environment(&source, Some(1)))?;
    let fog = pollster::block_on(region.environment(&source, None))?;
    let cloudy = pollster::block_on(region.environment(&source, Some(7)))?;
    let probes = [
        LocalProbe::from_environment(fog, -Vec3::X, Vec3::splat(2.), 2.)?,
        LocalProbe::from_environment(cloudy, Vec3::X, Vec3::splat(2.), 2.)?,
    ];
    let mut capture = Capture::new(1)?;
    let prop = mesh(
        &mut game,
        "bgcommon/hou/outdoor/general/0117/bgparts/gar_b0_m0117.mdl",
    )?;
    let mut model = capture.ctx.create_model(&prop, Default::default());
    model.set_surfaces_visible(false);
    let opts = |weather| ModelRenderOptions {
        weather: Some(weather),
        bloom: false,
        ..Default::default()
    };
    for (name, seconds, camera) in [
        ("cloud", 43200., [0., -0.45, 2.5, 0.]),
        ("stars", 0., [std::f32::consts::PI, -0.84, 2.5, 0.]),
    ] {
        let w = clear.sample(seconds)?;
        eprintln!(
            "sky {name} {:?} {} {} {:?}",
            w.cloud_ids, w.cloud_cover, w.star_brightness, w.direction
        );
        let mut fallback = Capture::new(1)?;
        let mut baseline = fallback.ctx.create_model(&prop, Default::default());
        baseline.set_surfaces_visible(false);
        let before = fallback.draw(&baseline, camera, opts(w))?;
        assert!(capture.ctx.load_weather_sky(&mut game, w));
        let after = capture.draw(&model, camera, opts(w))?;
        compare(name, &before, &after)?;
        if seconds == 0. {
            let crescent = capture.draw(&model, camera, opts(w.with_moon_phase(2.)?))?;
            compare("phase", &after, &crescent)?;
        }
    }
    model.set_surfaces_visible(true);
    let mut frames = Vec::new();
    for x in [-1., 0., 1.] {
        let sample = clear.sample_at(43200., Vec3::X * x, &probes)?;
        frames.push(capture.draw(&model, [0.45, 0.15, 2.3, 0.], opts(sample))?);
    }
    compare("probes-left", &frames[0], &frames[1])?;
    compare("probes-right", &frames[1], &frames[2])?;
    let mut dat = std::fs::File::open(
        std::path::PathBuf::from(std::env::var("XIV_GAME_DIR")?)
            .join("sqpack/ffxiv/020000.win32.dat0"),
    )?;
    let mut local = Vec::new();
    for (offset, center) in [(7090552576, -Vec3::X), (7091974784, Vec3::X)] {
        let bytes =
            crate::assets::sqpack::read_entry(crate::assets::Platform::Win32, &mut dat, offset)?;
        local.push(LocalProbe::from_amb(
            &bytes,
            1,
            center,
            Vec3::splat(2.),
            2.,
        )?);
    }
    let mut samples = Vec::new();
    for x in [-1., 0., 1.] {
        let w = clear.sample_at(43200., Vec3::X * x, &local)?;
        samples.push(w);
        frames.push(capture.draw(&model, [0.45, 0.15, 2.3, 0.], opts(w))?);
    }
    for i in 0..9 {
        assert!(samples[1].sh[i].abs_diff_eq(samples[0].sh[i].lerp(samples[2].sh[i], 0.5), 0.0001));
    }
    assert_eq!(
        clear.sample_at(43200., Vec3::X * 3., &local)?,
        clear.sample(43200.)?
    );
    compare("amb-left", &frames[3], &frames[4])?;
    compare("amb-right", &frames[4], &frames[5])?;
    Ok(())
}

fn stockings_actor() -> Result<(crate::scene::actor::ActorAssets, usize)> {
    use crate::assets::{
        CharacterCustomize,
        loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
    };
    let mut game = game()?;
    let customize = CharacterCustomize {
        race: 6,
        gender: 1,
        tribe: 11,
        age: 1,
        head: 1,
        hair: 1,
        height: 50,
        ..Default::default()
    };
    let legs = DressedEquipmentPiece {
        item_id: 0,
        item_name: "e0170".into(),
        model_main: 65536 + 170,
        model_sub: 0,
        equip_slot_category: 7,
        stain_ids: [0; 2],
    };
    let actor = crate::scene::actor::ActorAssets::load(
        &mut game,
        &DressedCharacterLoadRequest::new(customize, "stockings").with_equipment(vec![legs]),
    )?;
    let slot = actor.model
        .materials
        .iter()
        .position(|m| m.shader_package_name.as_deref() == Some("characterstockings.shpk"))
        .unwrap();
    Ok((actor, slot))
}

#[test]
fn retail_stockings_body_maps_uv2() -> Result<()> {
    let (actor, slot) = stockings_actor()?;
    let mut model = actor.model;
    assert!(model.meshes.iter().any(|m| {
        m.material_slot == slot
            && m.vertices
                .iter()
                .any(|v| v.uv2[0] > 1. && v.flow0.is_some())
    }));
    for samples in [1, 4] {
        let mut capture = Capture::new(samples)?;
        let options = ModelRenderOptions {
            bloom: false,
            ..Default::default()
        };
        let camera = [0.45, 0.05, 2., 0.];
        let mut dressed = capture.ctx.create_model(&model, actor.options.clone());
        let after = capture.draw(&dressed, camera, options)?;
        frame_tests::save_family_frame("stockings", samples, &after)?;
        if std::env::var_os("XIV_FRAME_IMAGES").is_some() {
            let mut floor = crate::render::model::tests::test_mesh("normal", 0.);
            let b = &model.bounds;
            let mut vertex = floor.vertices[0].clone();
            vertex.normal = [0., 1., 0.];
            floor.vertices = [[-1., -1.], [-1., 1.], [1., 1.], [1., -1.]]
                .map(|[x, z]| {
                    let mut v = vertex.clone();
                    v.position = [
                        b.center[0] + x * b.radius,
                        b.min[1],
                        b.center[2] + z * b.radius,
                    ];
                    v
                })
                .to_vec();
            floor.indices = vec![0, 1, 2, 0, 2, 3];
            let data = crate::render::ModelData {
                bounds: *b,
                materials: vec![fallback_material()],
                meshes: vec![floor],
                textures: vec![],
            };
            let ground = capture.ctx.create_model(&data, Default::default());
            for (name, enabled) in [("character-lit", false), ("character-contact", true)] {
                let frame = capture.draw_models(
                    &[&ground, &dressed],
                    [0.55, 0.35, 2.6, -0.1],
                    ModelRenderOptions {
                        light_yaw: 0.9,
                        shadows_enabled: enabled,
                        ao_mode: if enabled { AoMode::Ssao } else { AoMode::Off },
                        ..options
                    },
                )?;
                frame_tests::save_family_frame(name, samples, &frame)?;
            }
        }
        for (name, debug_mode) in [
            ("flow26", ModelDebugMode::Flow0),
            ("flow27", ModelDebugMode::Flow1),
        ] {
            frame_tests::save_family_frame(
                name,
                samples,
                &capture.draw(
                    &dressed,
                    camera,
                    ModelRenderOptions {
                        debug_mode,
                        ..options
                    },
                )?,
            )?;
        }
        // Only disqualify the body as a donor. Its own draws and skin color stay intact.
        let paths: Vec<_> = model
            .materials
            .iter_mut()
            .map(|m| {
                if m.path.as_deref().is_some_and(|p| p.contains("/obj/body/")) {
                    m.path.take()
                } else {
                    None
                }
            })
            .collect();
        let flat = capture.ctx.create_model(&model, actor.options.clone());
        let before = capture.draw(&flat, camera, options)?;
        compare(&format!("c1401-e0170-{samples}x"), &before, &after)?;
        for (mat, path) in model.materials.iter_mut().zip(paths) {
            if path.is_some() {
                mat.path = path;
            }
        }
        // Collapse only the fabric's second UVs, keeping all three maps bound.
        let mut control = model.clone();
        for part in control
            .meshes
            .iter_mut()
            .filter(|m| m.material_slot == slot)
        {
            for v in &mut part.vertices {
                v.uv2 = [0.; 2];
            }
        }
        let mut constant = capture.ctx.create_model(&control, actor.options.clone());
        let (mut center, _) = dressed.bounds_sphere();
        center[1] = 0.66;
        constant.set_bounds_sphere(center, 0.36);
        dressed.set_bounds_sphere(center, 0.36);
        let close = camera;
        let before = capture.draw(&constant, close, options)?;
        let after = capture.draw(&dressed, close, options)?;
        compare(&format!("c1401-uv2-{samples}x"), &before, &after)?;
    }
    Ok(())
}

#[test]
fn retail_lightshaft_common_and_instance() -> Result<()> {
    let mut game = game()?;
    let mut weather = WorldEnvironment::from_lvb(
        &mut game,
        "bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb",
        0,
        0,
        1,
    )?
    .sample(21660.)?;
    weather.height_fog = None;
    weather.key = glam::Vec3::ONE;
    weather.direction = -glam::Vec3::Z;
    let options = ModelRenderOptions {
        weather: Some(weather),
        background_color: Some([0., 0., 0., 1.]),
        bloom: false,
        ..Default::default()
    };
    let mut capture = Capture::new(1)?;
    for (name, path) in [
        (
            "type0",
            "bg/ffxiv/sea_s1/dun/s1d4/bgparts/s1d4_u2_shaf1.mdl",
        ),
        (
            "type1",
            "bgcommon/hou/common/lightshaft/bgparts/com_lightshaft_00.mdl",
        ),
    ] {
        let model = mesh(&mut game, path)?;
        let shaft = capture.ctx.create_model(&model, Default::default());
        let camera = [0.4, 0.65, 3., 0.];
        let before = capture.draw(&shaft, camera, options)?;
        let studio = capture.draw(
            &shaft,
            camera,
            ModelRenderOptions {
                key_light_intensity: 0.1,
                ..options
            },
        )?;
        assert!(
            studio == before,
            "shaft brightness must be independent of the studio light"
        );
        let dim = capture.draw(
            &shaft,
            camera,
            ModelRenderOptions {
                adapted_luminance: Some(0.25),
                ..options
            },
        )?;
        compare(&format!("shaft-{name}-common"), &before, &dim)?;
        shaft.set_lightshaft_instance(&capture.ctx, [255, 64, 32], 1., None);
        let warm = capture.draw(&shaft, camera, options)?;
        compare(&format!("shaft-{name}-rgb"), &before, &warm)?;
        shaft.set_lightshaft_instance(&capture.ctx, [255, 64, 32], 1., Some(0.01));
        let far = capture.draw(&shaft, camera, options)?;
        compare(&format!("shaft-{name}-fade"), &warm, &far)?;
    }
    Ok(())
}

#[test]
fn retail_vertical_fog_view_angles() -> Result<()> {
    let mut game = game()?;
    let mut capture = Capture::new(1)?;
    let plate = mesh(&mut game, "bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl")?;
    let model = capture.ctx.create_model(&plate, Default::default());
    for (name, id, time) in [("day", 4, 61200.), ("night", 1, 0.)] {
        let weather = WorldEnvironment::from_lvb(
            &mut game,
            "bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb",
            0,
            0,
            id,
        )?
        .sample(time)?;
        let expected = if id == 4 {
            [20., 3., 600.]
        } else {
            [100., 0.5, 700.]
        };
        assert_eq!(weather.height_fog.unwrap().distance.to_array(), expected);
        let options = ModelRenderOptions {
            weather: Some(weather),
            vertical_fog_opacity: [0.35, 0.8],
            vertical_fog_sky: true,
            bloom: false,
            ..Default::default()
        };
        for (angle, pitch) in [("down", 0.65), ("level", 0.), ("up", -0.1)] {
            let camera = [0.4, pitch, 3., if pitch < 0. { 0.4 } else { 0. }];
            let before = capture.draw(
                &model,
                camera,
                ModelRenderOptions {
                    vertical_fog_sky: false,
                    ..options
                },
            )?;
            let after = capture.draw(&model, camera, options)?;
            compare(&format!("fog-{name}-{angle}"), &before, &after)?;
            if name == "day" && angle == "down" {
                // Isolate PS0 max(R, H) by zeroing only the two height densities.
                let mut isolated = weather;
                let fog = isolated.height_fog.as_mut().unwrap();
                fog.density = 0.;
                fog.second_density_percent = 0.;
                let ramp = capture.draw(
                    &model,
                    camera,
                    ModelRenderOptions {
                        weather: Some(isolated),
                        ..options
                    },
                )?;
                let mut no_ramp = isolated;
                no_ramp.height_fog.as_mut().unwrap().distance_opacity = 0.;
                let control = capture.draw(
                    &model,
                    camera,
                    ModelRenderOptions {
                        weather: Some(no_ramp),
                        ..options
                    },
                )?;
                compare("fog-day-ramp", &control, &ramp)?;
            }
        }
    }
    Ok(())
}

#[test]
fn retail_skin_kernel_matches_profile_zero() -> Result<()> {
    let mut game = game()?;
    let spm = game.read("common/graphics/chara_shader_param.spm")?;
    let profile = &spm[0x1e0..0x1f0];
    for (value, expected) in
        profile
            .chunks_exact(4)
            .zip([0u32, 0.5f32.to_bits(), 1f32.to_bits(), 0])
    {
        assert_eq!(u32::from_le_bytes(value.try_into()?), expected);
    }
    let tex = game.read("common/graphics/texture/-sss_kernel_ssst.tex")?;
    let header = icexiv_data::tex::Tex::parse(&tex)?;
    assert_eq!((header.width(), header.height()), (32, 64));
    for (name, profile) in [
        ("const KERNEL", 0),
        ("const PROFILE_5", 5),
        ("const PROFILE_6", 6),
    ] {
        let kernel = include_str!("../../../shaders/sss.wesl")
            .split_once(name)
            .unwrap()
            .1.split_once(");")
            .unwrap()
            .0;
        let mut values = kernel.lines().skip(1).flat_map(|line| {
            line.trim()
                .strip_prefix("vec4<f32>(")
                .unwrap()
                .strip_suffix("),")
                .unwrap()
                .split(',')
                .map(|s| s.trim().parse::<f32>().unwrap())
        });
        let start = 80 + (profile * 32 + 13) * 8;
        for word in tex[start..start + 9 * 8].chunks_exact(2) {
            assert_eq!(
                values.next(),
                Some(half::f16::from_le_bytes(word.try_into()?).to_f32())
            );
        }
        assert!(values.next().is_none());
    }
    Ok(())
}

#[test]
fn retail_skin_alpha_cutout_1x_4x() -> Result<()> {
    let mut game = game()?;
    for samples in [1, 4] {
        let mut capture = Capture::new(samples)?;
        for (race, id, zoom) in [
            ("c0801", "f0209", 1.65),
            ("c0101", "f0001", 3.0),
            ("c0201", "f0001", 3.0),
        ] {
            let mut face = mesh(
                &mut game,
                &format!("chara/human/{race}/obj/face/{id}/model/{race}{id}_fac.mdl"),
            )?;
            let index = face.meshes[0].material_index as usize;
            assert_eq!(face.materials[index].alpha_mode, MaterialAlphaMode::Mask);
            assert_eq!(face.materials[index].alpha_threshold, 0.5);
            let mut draw = |data: &LoadedModel, skin_screen_diffusion| {
                let instance = capture.ctx.create_model(
                    data,
                    PreparedModelOptions::default().with_enabled_attribute_mask(u32::MAX),
                );
                capture.draw(
                    &instance,
                    [0.15, 0.08, zoom, 0.],
                    ModelRenderOptions {
                        light_yaw: 1.6,
                        skin_screen_diffusion,
                        bloom: false,
                        ..Default::default()
                    },
                )
            };
            let after = draw(&face, true)?;
            // Reproduce the old forced-opaque path on the exact same geometry.
            face.materials[index].alpha_mode = MaterialAlphaMode::Opaque;
            let before = draw(&face, true)?;
            compare(&format!("{race}{id}-{samples}x"), &before, &after)?;
            if id == "f0209" {
                // Isolate the fragment decision from diffusion across adjacent pixels.
                let opaque = draw(&face, false)?;
                face.materials[index].alpha_mode = MaterialAlphaMode::Mask;
                let clipped = draw(&face, false)?;
                // Independent reference without the last 180 nose/cheek triangles.
                let indices = &mut face.meshes[0].indices;
                assert_eq!(indices.len(), 9852);
                indices.truncate(9852 - 180 * 3);
                let base = draw(&face, true)?;
                compare(&format!("spots-{samples}x"), &base, &after)?;
                let bare_face = draw(&face, false)?;
                let mut restored = 0;
                let mut retained = 0;
                let delta = |x: &[u8], y: &[u8]| (0..3).map(|i| x[i].abs_diff(y[i])).max().unwrap();
                for ((old, new), bare) in opaque.chunks_exact(4)
                    .zip(clipped.chunks_exact(4))
                    .zip(bare_face.chunks_exact(4))
                {
                    if delta(old, bare) >= 8 {
                        restored += usize::from(delta(new, bare) <= 2);
                        retained += usize::from(delta(old, new) <= 2);
                    }
                }
                eprintln!("{samples}x restored={restored} retained={retained}");
                assert!(restored > 7000 && (100..400).contains(&retained));
            }
        }
    }
    Ok(())
}

#[test]
fn retail_color_table_regression() -> Result<()> {
    use crate::assets::{chara_assemble::CharacterCustomize, crest::CompanyCrest, loaders::*};
    use std::time::Instant;
    let mut game = game()?;
    let templates = StainingTemplates::from_load_results(
        game.read("chara/base_material/stainingtemplate.stm")
            .map_err(|e| e.to_string()),
        game.read("chara/base_material/stainingtemplate_gud.stm")
            .map_err(|e| e.to_string()),
    );
    for name in [
        "top", "dressed", "legacy", "legacy16", "modern", "weapon", "compat", "crest", "water",
        "bg",
    ] {
        let now = Instant::now();
        let mut source = match name {
            "dressed" => {
                let cust = CharacterCustomize {
                    race: 6,
                    gender: 0,
                    tribe: 11,
                    age: 1,
                    head: 1,
                    hair: 1,
                    height: 50,
                    ..Default::default()
                };
                let req = DressedCharacterLoadRequest::new(cust, "aura").with_equipment(vec![
                    DressedEquipmentPiece {
                        item_id: 30690,
                        item_name: "top".into(),
                        model_main: 131744,
                        model_sub: 0,
                        equip_slot_category: 4,
                        stain_ids: [0; 2],
                    },
                ]);
                load_dressed_character_with_skeleton_from_resource(&mut game, &req)?
                    .0
                    .model
            }
            "legacy16" => {
                StandaloneSpec::Mesh {
                    model: "chara/demihuman/d1015/obj/equipment/e0001/model/d1015e0001_top.mdl"
                        .into(),
                    materials: Default::default(),
                    variant: 2,
                    sklb: None,
                }
                .load(&mut game, None)?
                .model
            }
            "legacy" => mesh(
                &mut game,
                "chara/monster/m8100/obj/body/b0001/model/m8100b0001.mdl",
            )?,
            "modern" => mesh(&mut game, "chara/equipment/e6220/model/c0101e6220_top.mdl")?,
            "water" => mesh(
                &mut game,
                "bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl",
            )?,
            "bg" => mesh(
                &mut game,
                "bgcommon/hou/outdoor/general/0117/bgparts/gar_b0_m0117.mdl",
            )?,
            "weapon" | "compat" => {
                StandaloneSpec::Weapon {
                    model_main: if name == "compat" {
                        "4295032946".into()
                    } else {
                        (5004u64 | (8 << 16) | (4 << 32)).to_string()
                    },
                    model_sub: None,
                    stain_ids: [0; 2],
                    item_id: if name == "compat" { 45068 } else { 0 },
                    resident: false,
                    hidden_attributes: Vec::new(),
                }
                .load(&mut game, None)?
                .model
            }
            _ => {
                StandaloneSpec::Equipment {
                    model_main: "131744".into(),
                    model_sub: None,
                    equip_slot_category: 4,
                    race_id: 101,
                    stain_ids: [0; 2],
                    item_id: 30690,
                }
                .load(&mut game, None)?
                .model
            }
        };
        if name == "crest" {
            let crest = CompanyCrest {
                frame_icon: 90433,
                charge_icon: 92037,
                ordinary: 1,
                field_color: [255, 0, 0],
                ordinary_color: [0, 255, 0],
                border_color: [0, 0, 255],
            }
            .compose(&mut game)?;
            for m in &mut source.materials {
                m.crest_texture = Some(source.textures.len());
            }
            source.textures.push(crest);
        }
        let load = now.elapsed();
        eprintln!(
            "CASE {name} {load:?} {:?}",
            source
                .materials
                .iter()
                .map(|m| (
                    &m.shader_package_name,
                    m.color_table_rows.as_ref().map(Vec::len),
                    m.index_texture,
                    m.value_mode,
                    m.specular_texture,
                    m.emissive_texture
                ))
                .collect::<Vec<_>>()
        );
        let now = Instant::now();
        let stained = apply_model_stains(&source, [1, 2], &templates);
        eprintln!("STAIN {name} {:?}", now.elapsed());
        assert_eq!(
            source.textures, stained.textures,
            "{name} dye must not rebuild textures"
        );
        if !matches!(name, "water" | "bg") {
            let expected = if name == "legacy16" { 16 } else { 32 };
            assert!(
                source
                    .materials
                    .iter()
                    .any(|m| m.active_color_table().is_some_and(|t| t.len() == expected)),
                "{name}"
            );
        }
        for samples in [1, 4] {
            let mut capture = Capture::new(samples)?;
            let mut model = capture.ctx.create_model(&source, Default::default());
            let camera = [0.35, 0.08, 1.95, 0.02];
            let before = capture.draw(&model, camera, Default::default())?;
            let uploaded = {
                let cache = capture.ctx.gpu.material_textures.lock().unwrap();
                let (count, bytes) = cache.live_usage();
                eprintln!(
                    "MEM {name} {samples} {} {:?}",
                    cache.uploaded_bytes,
                    (count, bytes)
                );
                assert_eq!(cache.uploaded_bytes, bytes);
                if name == "top" {
                    assert!(bytes <= 9 * 1024 * 1024 && count <= 13);
                }
                if name == "dressed" {
                    assert!(bytes <= 48 * 1024 * 1024 && count <= 32);
                }
                cache.uploaded_bytes
            };
            let now = Instant::now();
            model.update_materials(&capture.ctx, &stained);
            eprintln!("UPDATE {name} {samples} {:?}", now.elapsed());
            let after = capture.draw(&model, camera, Default::default())?;
            assert_eq!(
                capture.ctx.gpu.material_textures.lock().unwrap().uploaded_bytes,
                uploaded,
                "{name} reuploaded a texture"
            );
            if matches!(name, "top" | "weapon") {
                assert!(before != after, "{name} dye has no effect");
            }
            let fresh = capture.ctx.create_model(&stained, Default::default());
            let fresh_frame = capture.draw(&fresh, camera, Default::default())?;
            assert!(
                after == fresh_frame,
                "{name} {samples}x restain differs from a fresh instance"
            );
            if let Ok(dir) = std::env::var("XIV_TABLE_REFERENCE") {
                let reference = std::fs::read(format!("{dir}/{name}-{samples}-base.rgba"))?;
                assert_eq!(before.len(), reference.len());
                assert!(
                    before == reference,
                    "{name} {samples}x original frame differs"
                );
            }
            if let Ok(dir) = std::env::var("XIV_TABLE_CAPTURE") {
                for (phase, pixels) in [("base", before), ("dye", after)] {
                    std::fs::write(format!("{dir}/{name}-{samples}-{phase}.rgba"), pixels)?;
                }
            }
        }
    }
    Ok(())
}

#[path = "frame_tests.rs"]
mod frame_tests;

#[test]
fn retail_modern_sheen_responds_to_the_key_with_ambient_off() -> Result<()> {
    let mut capture = Capture::new(4)?;
    let mut model = mesh(
        &mut game()?,
        "chara/equipment/e0900/model/c0201e0900_top.mdl",
    )?;
    let mut render = |rate, key| {
        for material in &mut model.materials {
            if let Some(rows) = &mut material.color_table_rows {
                for row in rows {
                    row.sheen_rate = rate;
                    row.sheen_aperture = 1.;
                    row.metalness = 0.;
                }
            }
        }
        let instance = capture.ctx.create_model(&model, Default::default());
        capture.draw(
            &instance,
            [0.35, 0.06, 1.75, 0.],
            ModelRenderOptions {
                key_light_intensity: key,
                ambient_intensity: 0.,
                bloom: false,
                ..Default::default()
            },
        )
    };
    assert_eq!(render(0., 0.)?, render(1., 0.)?);
    let plain = render(0., 1.)?;
    let sheen = render(1., 1.)?;
    assert!(
        plain
            .iter()
            .zip(sheen)
            .filter(|(a, b)| b.saturating_sub(**a) > 8)
            .count()
            > 100
    );
    Ok(())
}

#[test]
fn retail_legacy_studio_highlights_keep_headroom() -> Result<()> {
    let mut capture = Capture::new(4)?;
    // #30690 selects v0002 on e0672. The silver armor uses v0001.
    for (id, variant) in [("0672", 2), ("0160", 1)] {
        let model = StandaloneSpec::Mesh {
            model: format!("chara/equipment/e{id}/model/c0201e{id}_top.mdl"),
            materials: Default::default(),
            variant,
            sklb: None,
        }
        .load(&mut game()?, None)?
        .model;
        let instance = capture.ctx.create_model(&model, Default::default());
        let pixels = capture.draw(
            &instance,
            [0.35, 0.06, 1.75, 0.],
            ModelRenderOptions {
                bloom: false,
                ..Default::default()
            },
        )?;
        // Measure the brightest neutral highlight after the display transform.
        // Even the small silver buttons on dark leather should remain distinct.
        let peak = pixels
            .chunks_exact(4)
            .filter(|p| p[3] > 0)
            .map(|p| p[0].min(p[1]).min(p[2]))
            .max()
            .unwrap();
        assert!((90..225).contains(&peak), "e{id} neutral peak={peak}");
    }
    Ok(())
}

#[test]
fn retail_hair_highlights_and_strand_direction_are_independent() -> Result<()> {
    let mut capture = Capture::new(1)?;
    let mut source = mesh(
        &mut game()?,
        "chara/human/c0201/obj/hair/h0001/model/c0201h0001_hir.mdl",
    )?;
    let mut draw = |source: &mut LoadedModel, highlights| {
        for material in &mut source.materials {
            if material.shader_package_name.as_deref() == Some("hair.shpk") {
                material.character_colors = Some(ModelMaterialCharacterColors {
                    decal_texture: None,
                    colors: crate::render::CharacterAppearanceColors {
                        main: [0.07, 0.07, 0.07, 1.],
                        mesh: [1., 0., 0., 1.],
                        highlights,
                        ..Default::default()
                    },
                });
            }
        }
        let model = capture.ctx.create_model(source, Default::default());
        capture.draw(
            &model,
            [0.35, 0.06, 1.75, 0.],
            ModelRenderOptions {
                bloom: false,
                ..Default::default()
            },
        )
    };
    let plain = draw(&mut source, false)?;
    let red = draw(&mut source, true)?;
    assert!(
        plain
            .chunks_exact(4)
            .zip(red.chunks_exact(4))
            .any(|(a, b)| b[0].saturating_sub(a[0]) > 32)
    );
    for mesh in &mut source.meshes {
        for v in &mut mesh.vertices {
            v.flow0 = None;
        }
    }
    let fallback = draw(&mut source, false)?;
    assert!(plain.iter().zip(fallback).any(|(&a, b)| a.abs_diff(b) > 4));
    Ok(())
}

#[test]
fn retail_point_light_reflects_on_metal_without_diffuse() -> Result<()> {
    let mut capture = Capture::new(1)?;
    let mut source = mesh(
        &mut game()?,
        "chara/equipment/e0900/model/c0201e0900_top.mdl",
    )?;
    for material in &mut source.materials {
        if let Some(rows) = &mut material.color_table_rows {
            for row in rows {
                row.metalness = 1.;
                row.shader_index = 0;
                row.sheen_rate = 0.;
                row.roughness = 0.5;
            }
        }
    }
    let model = capture.ctx.create_model(&source, Default::default());
    let mut draw = |power| {
        capture.draw(
            &model,
            [0.35, 0.06, 1.75, 0.],
            ModelRenderOptions {
                bloom: false,
                key_light_intensity: 0.,
                ambient_intensity: 0.,
                vfx_point_position: [[0.4, 1.6, 0.55, 2.], [0.; 4]],
                vfx_point_color: [[4., 1., 0.25, power], [0.; 4]],
                ..Default::default()
            },
        )
    };
    let off = draw(0.)?;
    let on = draw(0.6)?;
    assert!(
        off.iter()
            .zip(on)
            .filter(|(a, b)| b.saturating_sub(**a) > 8)
            .count()
            > 100
    );
    Ok(())
}

#[test]
fn retail_shader_types_match_fallback_and_marschner_stays_finite() -> Result<()> {
    use crate::assets::formats::spm;
    let bytes = game()?.read(spm::PATH)?;
    assert_eq!(spm::parse(&bytes), Some(spm::retail()));
    gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    // Include parallel, antiparallel and grazing directions at zero roughness.
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("strand angular sweep"),
        source: wgpu::ShaderSource::Wgsl(
            concat!(
                include_str!(concat!(env!("OUT_DIR"), "/model_organic.wgsl")),
                r#"
@group(0) @binding(31) var<storage,read_write> samples_out: array<vec4<f32>>;
@compute @workgroup_size(1)
fn probe(@builtin(global_invocation_id) id: vec3<u32>) {
    let a = f32(id.x)/16.-1.;
    let b = f32(id.y)/16.-1.;
    let t = vec3<f32>(1.,0.,0.);
    let v = vec3<f32>(a,sqrt(1.-a*a),0.);
    let l = vec3<f32>(b,sqrt(1.-b*b),0.);
    let shifts = vec4<f32>(0.8,radians(vec3<f32>(13.,14.,15.)));
    let lobes = marschner(t,v,l,f32(id.z)*0.5,vec3<f32>(0.,0.1,1.),1.,shifts,vec2<f32>(0.7,0.3));
    samples_out[id.x+33u*(id.y+33u*id.z)] = vec4<f32>(lobes,0.);
}"#
            )
            .into(),
        ),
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
        size: 33 * 33 * 3 * 16,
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
        pass.dispatch_workgroups(33, 33, 3);
    }
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &buffer.slice(..), move |r| {
        tx.send(r.map(|b| b.to_vec())).unwrap();
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    let bytes = rx.recv()??;
    let rgb = bytemuck::cast_slice::<u8, [f32; 4]>(&bytes);
    assert!(rgb.iter().flatten().all(|v| v.is_finite() && *v >= 0.));
    assert!(rgb.iter().any(|v| v[2] > v[1] && v[1] > v[0] && v[0] > 0.));
    Ok(())
}

#[test]
fn skin_mrt_preserves_freckles_and_msaa_coverage() -> Result<()> {
    let face = mesh(
        &mut game()?,
        "chara/human/c0801/obj/face/f0209/model/c0801f0209_fac.mdl",
    )?;
    let mut capture = Capture::new(4)?;
    let model = capture.ctx.create_model(&face, Default::default());
    let camera = [0.35, 0.08, 2.45, 0.];
    let options = ModelRenderOptions {
        background_color: Some([0.; 4]),
        bloom_strength: 0.,
        ..Default::default()
    };
    let off = capture.draw(
        &model,
        camera,
        ModelRenderOptions {
            skin_screen_diffusion: false,
            ..options
        },
    )?;
    let hdr = |c: &Capture| {
        gpu::read_texture_rgba16f(&c.ctx, c.ctx.hdr_scene_texture().unwrap(), SIDE, SIDE)
            .map_err(anyhow::Error::msg)
    };
    let before = hdr(&capture)?;
    let on = capture.draw(&model, camera, options)?;
    let after = hdr(&capture)?;
    assert!(!capture.ctx.has_blur_pipeline());
    assert!(!capture.ctx.frame_stats().passes.contains(&"Bloom"));
    let albedo = gpu::read_texture_rgba16f(
        &capture.ctx,
        capture.ctx.scattering_attachments()[1].1,
        SIDE,
        SIDE,
    )
    .map_err(anyhow::Error::msg)?;
    let mut edges = [0; 3];
    let mut gradients = [0u64; 2];
    for (i, pixel) in albedo.iter().enumerate() {
        let samples = (pixel[3] * 4.).floor() as usize;
        let offset = 4 * i;
        if (1..4).contains(&samples) {
            edges[samples - 1] += 1;
            // Coverage in HDR is independent of tone mapping and bloom.
            assert_eq!(before[i][3], after[i][3], "pixel {i} HDR coverage");
        }
        // Evaluate sharp albedo transitions within fully covered skin.
        if samples == 4
            && i % SIDE as usize != 0
            && albedo[i - 1][3] >= 1.
            && (pixel[0] - albedo[i - 1][0]).abs() > 0.03
        {
            for (sum, image) in gradients.iter_mut().zip([&off, &on]) {
                *sum += u64::from(image[offset].abs_diff(image[offset - 4]));
            }
        }
    }
    eprintln!("skin edges {edges:?} gradients {gradients:?}");
    assert!(edges.iter().all(|&count| count > 0));
    assert!(gradients[0] > 0 && gradients[1] * 10 >= gradients[0] * 9);
    Ok(())
}

#[test]
fn hdr_starblur_preserves_transparent_background_and_neutral_tone() -> Result<()> {
    let mut capture = Capture::new(4)?;
    let mut mat = fallback_material();
    mat.render_mode = MaterialRenderMode::Opaque;
    mat.alpha_mode = MaterialAlphaMode::Opaque;
    mat.render_backfaces = true;
    mat.emissive_color = [3.; 3];
    let data = crate::render::ModelData {
        bounds: Default::default(),
        meshes: vec![test_mesh("normal", 0.)],
        materials: vec![mat],
        textures: Vec::new(),
    };
    let model = capture.ctx.create_model(&data, Default::default());
    let camera = [0., 0., 2.8, 0.];
    let options = ModelRenderOptions {
        ambient_intensity: 0.,
        key_light_intensity: 0.,
        ..Default::default()
    };
    let off = capture.draw(
        &model,
        camera,
        ModelRenderOptions {
            bloom_strength: 0.,
            ..options
        },
    )?;
    assert!(!capture.ctx.has_blur_pipeline());
    let on = capture.draw(&model, camera, options)?;
    assert!(capture.ctx.has_blur_pipeline());
    let alpha = capture.draw(
        &model,
        camera,
        ModelRenderOptions {
            background_color: Some([0.; 4]),
            ..options
        },
    )?;
    let mut halo = 0;
    let mut neutral = 0;
    for ((before, after), clear) in off
        .chunks_exact(4)
        .zip(on.chunks_exact(4))
        .zip(alpha.chunks_exact(4))
    {
        if clear[3] == 0 {
            assert_eq!(clear, [0; 4]);
            halo += usize::from(after[0] > before[0]);
        }
        if before[0] >= 250 && before[0] == before[1] && before[1] == before[2] {
            neutral += 1;
        }
    }
    assert!(halo > 0 && neutral > 0, "halo {halo}, neutral {neutral}");
    Ok(())
}

#[test]
fn uniform_skin_energy_survives_partial_msaa_coverage() -> Result<()> {
    let mut capture = Capture::new(4)?;
    let mut mat = fallback_material();
    mat.shader_package_name = Some("skin.shpk".into());
    mat.render_mode = MaterialRenderMode::Opaque;
    mat.alpha_mode = MaterialAlphaMode::Opaque;
    mat.render_backfaces = true;
    let mut triangle = test_mesh("normal", 0.);
    for vertex in &mut triangle.vertices {
        vertex.normal = [0., 0., 1.];
    }
    let data = crate::render::ModelData {
        bounds: Default::default(),
        meshes: vec![triangle],
        materials: vec![mat],
        textures: Vec::new(),
    };
    let model = capture.ctx.create_model(&data, Default::default());
    let mut draw = |enabled| -> Result<_> {
        capture.draw(
            &model,
            [0.25, 0.15, 2.8, 0.],
            ModelRenderOptions {
                background_color: Some([0.; 4]),
                skin_screen_diffusion: enabled,
                ao_mode: AoMode::Off,
                shadows_enabled: false,
                bloom: false,
                ..Default::default()
            },
        )?;
        gpu::read_texture_rgba16f(
            &capture.ctx,
            capture.ctx.hdr_scene_texture().unwrap(),
            SIDE,
            SIDE,
        )
        .map_err(anyhow::Error::msg)
    };
    let off = draw(false)?;
    let on = draw(true)?;
    let mut edges = 0;
    assert!(capture.ctx.optical_passes().0);
    for (a, b) in off.iter().zip(on) {
        assert_eq!(a[3], b[3]);
        if a[3] > 0. && a[3] < 1. {
            edges += 1;
            for c in 0..3 {
                assert!((a[c] - b[c]).abs() < 0.005, "edge energy {a:?} {b:?}");
            }
        }
    }
    assert!(edges > 0);
    Ok(())
}

#[path = "instance_optics_tests.rs"]
mod instance_optics_tests;
#[path = "scattering_tests.rs"]
mod scattering_tests;
#[path = "motion_tests.rs"]
mod motion_tests;
