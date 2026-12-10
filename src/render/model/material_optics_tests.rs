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
        let [yaw, pitch, zoom, pan] = camera;
        self.ctx.render_scene(
            &[model],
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

fn compare(name: &str, before: &[u8], after: &[u8]) -> Result<()> {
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
                if let Some(optics) = &mut m.water_optics {
                    let index = m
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
