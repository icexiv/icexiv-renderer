//! Compare color grading, depth of field and temporal resolve on retail assets.
use anyhow::{Context, Result};
use icexiv_renderer::assets::{
    formats::havok::animation::load_animation_set_from_pap_bytes, sample_animation_pose,
};
use icexiv_renderer::{
    prelude::*,
    scene::{
        actor::{ActorAssets, ActorRequest},
        standalone::StandaloneSpec,
        world_environment::WorldEnvironment,
    },
};
use std::{fs, path::PathBuf};
use wgpu as w;
#[path = "support/snapshot_pixels.rs"]
mod snapshot_pixels;
use snapshot_pixels::{read_pixels, save};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mut source =
        SqPackResource::from_existing(PathBuf::from(args.next().context("game directory")?));
    let out = PathBuf::from(args.next().context("output directory")?);
    fs::create_dir_all(&out)?;
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    eprintln!("{:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    const SIDE: u32 = 768;
    let size = w::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: 1,
    };
    let target = |size| {
        device.create_texture(&w::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
            view_formats: &[],
        })
    };
    let texture = target(size);
    let view = texture.create_view(&Default::default());
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let request: ActorRequest = serde_json::from_str(include_str!("c0101-actor.json"))?;
    let actor = ActorAssets::load(&mut source, &request.dressed()?)?;
    let pap = source.read("chara/human/c0101/animation/a0001/bt_common/resident/idle.pap")?;
    let clips = load_animation_set_from_pap_bytes(&pap, &actor.skeleton)?;
    let pose = sample_animation_pose(&clips, 1, 750., &actor.skeleton);
    let spawn = |x, y, z| EntitySpec {
        transform: glam::Mat4::from_translation(glam::vec3(x, y, z)),
        ..Default::default()
    };
    let id = scene.spawn(&mut assets, spawn(-0.65, 0., 0.9), actor)?;
    scene.apply_actor_pose(&assets, id, &pose)?;
    let crystal = StandaloneSpec::Furniture {
        furniture_kind: "indoor".into(),
        model_key: 1503,
    }
    .load(&mut source, None)?;
    scene.spawn(&mut assets, spawn(0.85, 0., -0.9), crystal)?;
    let mut frame = RenderFrame {
        viewport: [SIDE; 2],
        camera: Camera {
            yaw: 0.,
            pitch: 0.06,
            zoom: 1.85,
            pan: [-0.16, -0.08],
            ..Default::default()
        },
        ..Default::default()
    };
    let eye = renderer.camera_view(&scene, &assets, frame)?.inverse_view;
    let focus =
        (glam::Vec3::from(eye.position) - glam::vec3(-0.65, 1., 0.9)).dot(eye.basis[2].into());
    eprintln!("focus {focus}");
    let mut capture =
        |name: &str, scene: &mut Scene, frame: RenderFrame, frames: u32| -> Result<()> {
            for _ in 0..frames {
                renderer.step_and_render(&view, scene, &assets, frame, 0.)?;
            }
            save(
                &out.join(format!("{name}.png")),
                SIDE,
                &read_pixels(&device, &queue, &texture, size)?,
            )
        };
    capture("off", &mut scene, frame, 1)?;
    frame.options.depth_of_field = Some(DepthOfField {
        focus_distance: focus,
        focus_range: 0.35,
        near_radius: 18.,
        far_radius: 48.,
    });
    capture("dof", &mut scene, frame, 1)?;
    frame.options.depth_of_field = None;
    frame.options.taa_enabled = true;
    capture("taa", &mut scene, frame, 32)?;
    frame.options.taa_enabled = false;
    for owner in [1, 7] {
        let env = WorldEnvironment::from_lvb(
            &mut source,
            "bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb",
            0,
            0,
            owner,
        )?;
        scene.set_weather(Some(env.sample(21660.)?));
        for (name, strength) in [("off", 0.), ("lut", 1.)] {
            frame.options.color_grade_strength = strength;
            capture(&format!("weather-{owner}-{name}"), &mut scene, frame, 1)?;
        }
    }
    // Supersampled reference for measuring the silhouette independently of TAA.
    scene.set_weather(None);
    frame.options.color_grade_strength = 0.;
    let reference_side = 2 * SIDE;
    frame.viewport = [reference_side; 2];
    let reference = target(w::Extent3d {
        width: reference_side,
        height: reference_side,
        ..size
    });
    renderer.render(
        &reference.create_view(&Default::default()),
        &scene,
        &assets,
        frame,
    )?;
    save(
        &out.join("reference-2x.png"),
        reference_side,
        &read_pixels(&device, &queue, &reference, reference.size())?,
    )?;
    Ok(())
}
