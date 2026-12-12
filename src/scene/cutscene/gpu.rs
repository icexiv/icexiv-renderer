#[path = "../../../examples/support/snapshot_pixels.rs"]
mod snapshot_pixels;
use super::player::CutscenePlayer;
use crate::{
    assets::{
        chara::assemble::CharacterCustomize, formats::tmb::WeaponState,
        loaders::DressedCharacterLoadRequest,
    },
    prelude::*,
    scene::{
        actor::ActorAssets,
        prop::PropAssets,
        timeline::script::{HostCommand, Script},
    },
};
use anyhow::Result;
use glam::{Mat4, Vec3};

fn compare(name: &str, frames: &[Vec<u8>]) -> Result<()> {
    if let Some(dir) = std::env::var_os("TMB_CAPTURE_DIR") {
        for (i, rgba) in frames.iter().enumerate() {
            snapshot_pixels::save(
                &std::path::Path::new(&dir).join(format!("{name}-{i}.png")),
                256,
                rgba,
            )?;
        }
    }
    for pair in frames.windows(2) {
        let n = pair[0]
            .chunks_exact(4)
            .zip(pair[1].chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        eprintln!("{name} {n} pixels");
        assert!(n > 10);
    }
    Ok(())
}

#[test]
fn retail_cutscene_shots_placements_and_arrow() -> Result<()> {
    if std::env::var("XIV_ALLOW_GPU_TESTS").as_deref() != Ok("1") {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run)?
        .join()
        .unwrap()
}
fn run() -> Result<()> {
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let inst = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(inst.request_adapter(&Default::default()))?;
    eprintln!("{}", adapter.get_info().name);
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let size = wgpu::Extent3d {
        width: 256,
        height: 256,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    let view = tex.create_view(&Default::default());
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let mut draw = |scene: &mut Scene, assets: &Assets, camera: Camera| -> Result<Vec<u8>> {
        renderer.step_and_render(
            &view,
            scene,
            assets,
            RenderFrame {
                camera,
                viewport: [256; 2],
                ..Default::default()
            },
            0.,
        )?;
        snapshot_pixels::read_pixels(&device, &queue, &tex, size)
    };
    let mut load_actor = || {
        ActorAssets::load(
            &mut game,
            &DressedCharacterLoadRequest::new(
                CharacterCustomize {
                    race: 1,
                    tribe: 1,
                    age: 1,
                    head: 1,
                    hair: 1,
                    height: 50,
                    ..Default::default()
                },
                "timeline",
            ),
        )
    };
    let id = scene.spawn(&mut assets, EntitySpec::default(), load_actor()?)?;
    let reference = scene.spawn(&mut assets, EntitySpec::default(), load_actor()?)?;
    scene.set_transform(reference, Mat4::from_translation(Vec3::X * -0.9))?;
    scene.set_visible(reference, false)?;
    // Use a fixed studio host and reduce the authored camera to orbit controls.
    // A second, stationary actor makes displacement observable despite orbit auto-centering.
    for (stem, index, cut, movement) in [
        ("clsarm60010", 8, 120., 130.),
        ("clsgld60010", 6, 100., 145.),
    ] {
        let raw = game.read(&format!("cut/ex1/{}/{stem}/{stem}.cutb", &stem[..6]))?;
        let mut player = CutscenePlayer::parse(&raw, index, &[])?;
        let mut frames = Vec::new();
        for f in [cut - 1., cut] {
            let shot = player.seek(f)?.camera.unwrap();
            frames.push(draw(
                &mut scene,
                &assets,
                Camera {
                    yaw: shot.rotation_degrees[1].to_radians(),
                    pitch: shot.rotation_degrees[0].to_radians().sin(),
                    zoom: 8. * shot.fov_radians(),
                    ..Default::default()
                },
            )?);
        }
        compare(stem, &frames)?;
        let key = 0xff000008;
        let a = player.seek(movement - 1.)?.actors[&key];
        let b = player.seek(movement)?.actors[&key];
        let origin = Vec3::from(a.translation);
        let scale = (Vec3::from(b.translation) - origin).length().max(1.);
        scene.set_visible(reference, true)?;
        let mut poses = Vec::new();
        for pose in [a, b, a] {
            let offset = (Vec3::from(pose.translation) - origin) / scale;
            scene.set_transform(
                id,
                Mat4::from_translation(offset) * Mat4::from_rotation_y(pose.rotation[1]),
            )?;
            poses.push(draw(
                &mut scene,
                &assets,
                Camera {
                    zoom: 3.5,
                    ..Default::default()
                },
            )?);
        }
        assert_eq!(poses[0], poses[2]);
        compare(&format!("{stem}-move"), &poses)?;
        scene.set_transform(id, Mat4::IDENTITY)?;
        scene.set_visible(reference, false)?;
    }
    let script = Script::parse(&game.read("chara/action/rol_common/rol023.tmb")?, 0, &[])?;
    let mut frames = Vec::new();
    for f in [12, 13, 18] {
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let mut bow = PropAssets::load(&mut game, 601 | (1 << 16) | (1 << 32), false)?;
        let visible = script
            .active_commands(2, f)
            .find_map(|op| match op {
                HostCommand::Weapon(WeaponState::Arrow(v)) => Some(v),
                _ => None,
            })
            .unwrap_or(true);
        assert_eq!(visible, f != 13);
        if !visible {
            // Preserve bounds and the orbit center while suppressing only arrow triangles.
            let mut hidden = 0;
            for mesh in &mut bow.model.meshes {
                if mesh
                    .submesh
                    .as_ref()
                    .is_some_and(|s| s.attribute_names.iter().any(|a| a == "atr_arrow"))
                {
                    hidden += mesh.indices.len();
                    mesh.indices.fill(0);
                }
            }
            assert!(hidden > 0);
        }
        scene.spawn(&mut assets, EntitySpec::default(), bow)?;
        frames.push(draw(
            &mut scene,
            &assets,
            Camera {
                yaw: 0.7,
                zoom: 3.,
                ..Default::default()
            },
        )?);
    }
    assert_eq!(frames[0], frames[2]);
    compare("arrow", &frames)
}
