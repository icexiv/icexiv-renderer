use super::ModelRenderOptions;
use crate::assets::{LoadedModel, SqPackResource, loaders::load_exact_model};
use crate::render::test_support::{ModelSnapshotOptions, render_model_snapshot_with_options};
use crate::scene::world_environment::WorldEnvironment;
use anyhow::{Context, Result, ensure};
use std::{env, path::PathBuf};

fn source() -> Result<SqPackResource> {
    Ok(SqPackResource::from_existing(
        env::var_os("XIV_GAME_DIR").context("XIV_GAME_DIR")?,
    ))
}

fn render(name: &str, model: &LoadedModel, options: ModelRenderOptions) -> Result<Vec<u8>> {
    let directory = env::var_os("XIV_BG_OUTPUT")
        .map(PathBuf::from)
        .unwrap_or_else(|| env::temp_dir().join("icexiv-bg-env"));
    let snapshot = render_model_snapshot_with_options(
        ModelSnapshotOptions::new(name)
            .with_viewport(384, 384)
            .with_camera(
                0.4,
                0.65,
                if name.starts_with("bg-") { 12. } else { 3. },
                [0.; 2],
            )
            .with_output_dir(directory)
            .with_render_options(options),
        model,
    )?;
    Ok(image::open(snapshot.png_path)?.into_rgba8().into_raw())
}

fn differs(label: &str, a: &[u8], b: &[u8]) -> Result<()> {
    let count = a
        .chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    let max = a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    let mean = a
        .iter()
        .zip(b)
        .map(|(a, b)| f64::from(a.abs_diff(*b)))
        .sum::<f64>()
        / a.len() as f64;
    println!("{label} changed={count} max={max} mean_rgba={mean:.6}");
    ensure!(count > 4, "{label} changes only {count} pixels");
    Ok(())
}

#[test]
fn retail_bg_noise_layers_and_ranges() -> Result<()> {
    let mut game = source()?;
    for (mode, path) in [
        (1, "bg/ex1/03_abr_a2/fld/a2f1/bgparts/a2f1_t2_iwa04.mdl"),
        (2, "bg/ffxiv/cos_c1/hou/c1w3/bgparts/c1w3_t0_lnd01.mdl"),
        (3, "bg/ffxiv/fst_f1/fld/f1f1/bgparts/f1f1_b2_tree1.mdl"),
    ] {
        let mut model = load_exact_model(&mut game, path.into(), Default::default(), 1)?;
        let mut hits = 0;
        for mat in &mut model.materials {
            if let Some(bg) = &mut mat.package.bg_surface {
                if bg.noise_layers == mode {
                    hits += 1;
                    println!("mode={mode} {:?} range={:?}", mat.path, bg.noise_range);
                } else {
                    bg.noise_layers = 0;
                }
            }
        }
        ensure!(hits > 0);
        model.meshes.retain(|mesh| {
            model.materials[mesh.material_slot]
                .bg_surface
                .is_some_and(|bg| bg.noise_layers == mode)
        });
        ensure!(!model.meshes.is_empty());
        let label = format!("bg-{mode}");
        let on = render(&format!("{label}-on"), &model, Default::default())?;
        let mut off = model.clone();
        for bg in off
            .materials
            .iter_mut()
            .filter_map(|m| m.bg_surface.as_mut())
        {
            bg.noise_layers = 0;
        }
        let before = render(&format!("{label}-off"), &off, Default::default())?;
        differs(&label, &before, &on)?;
        if mode == 1 {
            for bg in model
                .materials
                .iter_mut()
                .filter_map(|m| m.bg_surface.as_mut())
            {
                bg.noise_range = [50., 100., 50., 100.];
            }
            differs(
                "authored-range",
                &on,
                &render("bg-1-default-range", &model, Default::default())?,
            )?;
        }
    }
    Ok(())
}

#[test]
fn retail_bg_waving_changes_with_phase() -> Result<()> {
    let model = load_exact_model(
        &mut source()?,
        "bg/ffxiv/fst_f1/cnt/f1c7/bgparts/f1c7_p1_tree1.mdl".into(),
        Default::default(),
        1,
    )?;
    ensure!(
        model
            .meshes
            .iter()
            .flat_map(|m| &m.vertices)
            .any(|v| v.color1.is_some_and(|c| c[0] > 0.))
    );
    let mut options = ModelRenderOptions {
        material_wind: [1., 0., 0.3],
        bg_wind_speed: 2.,
        ..Default::default()
    };
    let before = render("wind-t0", &model, options)?;
    options.uv_scroll_time = 1.;
    differs("wind", &before, &render("wind-t1", &model, options)?)
}

#[test]
fn retail_vertical_fog_layer_changes_with_time() -> Result<()> {
    let model = load_exact_model(
        &mut source()?,
        "bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl".into(),
        Default::default(),
        1,
    )?;
    ensure!(
        model
            .materials
            .iter()
            .any(|m| m.vertical_fog.is_some() && m.mask_texture.is_some())
    );
    let mut options = ModelRenderOptions {
        vertical_fog_opacity: [0.35, 0.8],
        vertical_fog_tints: [[0.6, 0.8, 1.], [1., 0.6, 0.4]],
        ..Default::default()
    };
    let before = render("fog-t0", &model, options)?;
    options.uv_scroll_time = 20.;
    differs("fog-time", &before, &render("fog-t20", &model, options)?)?;
    options.vertical_fog_opacity = [0.; 2];
    differs("fog-gate", &before, &render("fog-off", &model, options)?)
}

#[test]
fn retail_lightshaft_type1_sun_direction_and_color() -> Result<()> {
    let mut game = source()?;
    let model = load_exact_model(
        &mut game,
        "bgcommon/hou/common/lightshaft/bgparts/com_lightshaft_00.mdl".into(),
        Default::default(),
        1,
    )?;
    ensure!(
        model
            .materials
            .iter()
            .any(|m| m.lightshaft_type_raw == Some(0xc6017195))
    );
    let mut weather = WorldEnvironment::from_lvb(
        &mut game,
        "bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb",
        0,
        0,
        1,
    )?
    .sample(21660.)?;
    // Isolate the two VS inputs with a uniform background and no post-process grading.
    weather.height_fog = None;
    weather.key = glam::Vec3::ONE;
    weather.direction = -glam::Vec3::Z;
    let options = |w| ModelRenderOptions {
        weather: Some(w),
        background_color: Some([0., 0., 0., 1.]),
        ..Default::default()
    };
    let reference = render("shaft-aligned", &model, options(weather))?;
    weather.direction = glam::Vec3::new(-0.6, 0., -0.8);
    let tilted = render("shaft-tilted", &model, options(weather))?;
    differs("shaft-direction", &reference, &tilted)?;
    weather.key = glam::Vec3::new(0.95, 0.22, 0.12);
    differs(
        "shaft-color",
        &tilted,
        &render("shaft-warm", &model, options(weather))?,
    )
}

#[test]
fn retail_vertical_fog_sky_lut_day_and_night() -> Result<()> {
    let mut game = source()?;
    let model = load_exact_model(
        &mut game,
        "bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl".into(),
        Default::default(),
        1,
    )?;
    for (scenario, weather_id, time) in [("day", 4, 61200.), ("night", 1, 0.)] {
        let weather = WorldEnvironment::from_lvb(
            &mut game,
            "bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb",
            0,
            0,
            weather_id,
        )?
        .sample(time)?;
        println!(
            "{scenario} {:?} {:?}",
            weather.direction, weather.height_fog
        );
        ensure!(weather.height_fog.is_some());
        for msaa_samples in [1, 4] {
            let mut options = ModelRenderOptions {
                weather: Some(weather),
                vertical_fog_opacity: [0.35, 0.8],
                vertical_fog_sky: false,
                msaa_samples,
                ..Default::default()
            };
            let name = format!("fog-{scenario}-{msaa_samples}x");
            let before = render(&format!("{name}-before"), &model, options)?;
            options.vertical_fog_sky = true;
            differs(
                &name,
                &before,
                &render(&format!("{name}-sky"), &model, options)?,
            )?;
        }
    }
    Ok(())
}
