use super::*;
use crate::assets::{avfx::*, resource::Platform, sqpack::read_entry};
use std::{fs::File, path::Path, sync::Arc};

#[derive(Debug)]
struct EmptyWorld;

impl VfxGroundRaycast for EmptyWorld {
    fn hit_segment(&self, _: [f32; 3], _: [f32; 3]) -> Option<VfxGroundHit> {
        None
    }
}

fn document(
    game: &Path,
    archive: &str,
    offset: u64,
    caster_x: f32,
    elements: &[VfxBinderTargetSnapshot],
    camera: VfxCameraViewSnapshot,
) -> Result<VfxPlayback> {
    let mut dat = File::open(game.join("sqpack").join(archive))?;
    let file = AvfxFile::parse(&read_entry(Platform::Win32, &mut dat, offset)?)?;
    let object = VfxBinderObjectSnapshot::IDENTITY;
    let target = VfxBinderTargetObjectSnapshot {
        object: Some(object),
        targets: elements.to_vec(),
        vfx_scale: 1.,
    };
    let runtime = VfxRuntime::new(&file)
        .with_client_binder_random_state(
            VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]),
            VfxClientTrigMode::Sse2,
        )
        .with_client_binder_curve_defaults(VfxClientBinderCurveDefaults {
            empty_scalar_random_type: 0,
            vector_random_fallback: [0.; 3],
        })
        .with_client_color_curve_defaults(VfxClientColorCurveDefaults {
            empty_random_type: 0,
            empty_rgba: [1.; 4],
        })
        .with_client_particle_constructor()
        .with_binder_object_snapshot(object)
        .and_then(|r| r.with_binder_target_snapshot(elements))
        .and_then(|r| r.with_binder_target_objects(&[target]))
        .and_then(|r| {
            r.with_binder_listener(VfxBinderListener::Action {
                command_matrix: VfxBinderMatrix {
                    position: [caster_x, 0., 0.],
                    ..VfxBinderMatrix::IDENTITY
                },
                caster_point: -1,
                target_points: vec![-1],
                collision: Arc::new(EmptyWorld),
            })
        })
        .and_then(|r| r.with_preview_camera_host_rotation([0.; 3]))
        .and_then(|r| r.with_preview_camera_view(camera))
        .map_err(anyhow::Error::msg)?;
    Ok(VfxPlayback::new(runtime))
}

#[test]
#[ignore = "requires XIV_GAME_DIR Win32 2026.11.03 and native wgpu"]
fn retail_screen_slots_resolve_overlapping_documents() -> Result<()> {
    let dir = std::path::PathBuf::from(std::env::var("XIV_GAME_DIR")?);
    let mut game = SqPackResource::from_existing(&dir);
    let (mut scene, texture) = scene_target()?;
    let view = texture.create_view(&Default::default());
    character(&mut game, &mut scene, 1, 2)?;
    scene.draw(&view, 2., 0.)?;
    let camera = scene.renderer.camera_view(
        &scene.scene,
        &scene.assets,
        RenderFrame {
            viewport: [96; 2],
            camera: Camera {
                yaw: 0.,
                pitch: 0.2,
                zoom: 2.,
                ..Default::default()
            },
            ..Default::default()
        },
    )?;
    let elements = scene
        .scene
        .entity(scene.owner())
        .unwrap()
        .bind_elements(&scene.assets)?;
    let sample = |archive: &str, offset, frame, trigger, x| -> Result<VfxPlayback> {
        let mut playback = document(&dir, archive, offset, x, &elements, camera)?;
        if let Some(number) = trigger {
            ensure!(
                playback
                    .trigger_document(0, number)
                    .map_err(anyhow::Error::msg)?,
                "missing authored zone trigger"
            );
        }
        for tick in 0..=frame {
            playback.update_to(tick as f32 / 30.);
        }
        ensure!(
            playback.fallback_reason().is_none(),
            "offset {offset}: {:?}",
            playback.fallback_reason()
        );
        Ok(playback)
    };
    let streams = Arc::new(crate::render::model::document::ParticleStreams::default());
    let lower = streams.register();
    let upper = streams.register();
    let high = sample("ex1/020101.win32.dat0", 12983936, 3, None, 200.)?;
    let ctx = &mut scene.renderer.context;
    let mut top = ctx.create_vfx_particles(&[], &[]);
    top.append_scene_effects(1, &upper, &high, [0.; 3]);
    ensure!(
        top.scene_effects
            .iter()
            .any(|(_, _, e)| matches!(e.kind, VfxSceneEffectKind::RadialBlur { .. }))
    );
    let near = sample("ex1/020101.win32.dat0", 12983936, 3, None, 0.)?;
    let mut near_top = ctx.create_vfx_particles(&[], &[]);
    near_top.append_scene_effects(1, &upper, &near, [0.; 3]);
    let instances: Vec<_> = scene
        .renderer
        .instances
        .values()
        .map(|s| &s.instance)
        .collect();
    let mut batch = ctx.create_vfx_particles(&[], &[]);
    let mut color_top = ctx.create_vfx_particles(&[], &[]);
    let mut render = |batches: &[&crate::render::VfxParticles]| -> Result<Vec<u8>> {
        ctx.render_scene_with_vfx_batches(
            &instances,
            &view,
            &scene.renderer.depth.as_ref().unwrap().1,
            [96; 2],
            0.,
            0.2,
            2.,
            [0.; 2],
            Default::default(),
            batches,
            &[],
            &[],
        );
        Ok(test_support::read_texture_rgba(ctx, &texture, 96, 96)?)
    };
    let baseline = render(&[])?;
    let high_only = render(&[&near_top])?;
    for (name, archive, offset, frame, trigger) in [
        ("radial", "ffxiv/080000.win32.dat0", 346388224, 12, None),
        ("gaussian", "ffxiv/080000.win32.dat0", 3494358016, 4, None),
        (
            "directional",
            "ffxiv/080000.win32.dat0",
            3274499712,
            5,
            None,
        ),
        (
            "chromatic",
            "ex5/020501.win32.dat0",
            3876745344,
            17,
            Some(3),
        ),
    ] {
        let playback = sample(archive, offset, frame, trigger, 0.)?;
        batch.scene_effects.clear();
        batch.append_scene_effects(1, &lower, &playback, [0.; 3]);
        batch.scene_effects.retain(|(_, _, e)| {
            matches!(
                (name, e.kind),
                ("radial", VfxSceneEffectKind::RadialBlur { .. })
                    | ("directional", VfxSceneEffectKind::DirectionalBlur { .. })
                    | ("chromatic", VfxSceneEffectKind::ChromaticAberration { .. })
                    | ("gaussian", VfxSceneEffectKind::GaussianBlur { .. })
            )
        });
        ensure!(
            !batch.scene_effects.is_empty(),
            "{name} missing its callback at {frame}"
        );
        let alone = render(&[&batch])?;
        let overlap = render(&[&top, &batch])?;
        let near_overlap = render(&[&near_top, &batch])?;
        ensure!(near_overlap == render(&[&batch, &near_top])?);
        if name == "chromatic" {
            let later = sample(archive, offset, 60, trigger, 0.)?;
            color_top.append_scene_effects(1, &upper, &later, [0.; 3]);
            let upper_color = render(&[&color_top])?;
            ensure!(upper_color != alone && upper_color != baseline);
            ensure!(render(&[&color_top, &batch])? == upper_color);
            ensure!(
                near_overlap != high_only && near_overlap != alone,
                "both slots must contribute"
            );
        } else {
            ensure!(
                near_overlap == high_only && near_overlap != alone,
                "highest live blur must win"
            );
        }
        if let Some(path) = std::env::var_os("XIV_SCREEN_SLOT_CAPTURE") {
            image::save_buffer(
                Path::new(&path).join(format!("{name}.png")),
                &overlap,
                96,
                96,
                image::ColorType::Rgba8,
            )?;
        }
        let changed = alone
            .chunks_exact(4)
            .zip(baseline.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        eprintln!(
            "{name} lower-only changed {changed} pixels, overlap matches lower {}",
            overlap == alone
        );
        ensure!(changed > 0, "{name} has no visible contribution");
        ensure!(
            overlap == alone,
            "{name} differs with an out-of-range higher priority blur"
        );
    }
    drop(upper);
    ensure!(render(&[&near_top, &batch])? == render(&[&batch])?);
    Ok(())
}

#[path = "bindings_collision.rs"]
mod bindings_collision;
