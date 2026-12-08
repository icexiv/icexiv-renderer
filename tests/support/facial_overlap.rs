use super::viewport::Viewport;
use anyhow::{Result, ensure};
use icexiv_renderer::{
    animation::PapPose,
    assets::{Resource, SqPackResource, SyncResource},
    prelude::{Camera, ModelRenderOptions, RenderFrame},
    scene::{
        InstanceId,
        actor::face::{FaceClip, FaceLayer},
        timeline::{ActionPlayer, Preview},
    },
};
use std::{collections::BTreeMap, path::PathBuf};

/// Compare the two real facial commands while the same fishing PAP moves the body.
pub fn hooking(
    player: &mut Viewport,
    actor: InstanceId,
    game: &mut SqPackResource,
    pixels: impl Fn() -> Result<Vec<u8>>,
) -> Result<()> {
    let sklb = game.read("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb")?;
    let pap = game.read("chara/human/c0101/animation/a0001/bt_fsh_emp/fishing/hooking.pap")?;
    let draw_face = |player: &mut Viewport| -> Result<()> {
        let frame = RenderFrame {
            camera: Camera {
                zoom: 1.15,
                pan: [0.075, 0.60],
                ..Default::default()
            },
            viewport: player.size,
            options: ModelRenderOptions {
                vfx_enabled: false,
                ..Default::default()
            },
        };
        player.renderer.step_and_render(
            player.target,
            &mut player.scene,
            &player.assets,
            frame,
            0.,
        )?;
        Ok(())
    };
    let mut controls = Vec::new();
    let out = std::env::var_os("FACE_CAPTURE_DIR").map(PathBuf::from);
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir)?;
    }
    for mask in 0..4 {
        let entity = player.scene.entity(actor).unwrap();
        let names = player
            .assets
            .skeleton(entity.skeleton.unwrap())?
            .bone_names
            .clone();
        let preview: Preview = serde_json::from_str(r#"{"units_per_second":30,"bindings":[]}"#)?;
        let clips: Vec<FaceClip> =
            serde_json::from_str(include_str!("../fixtures/face/hooking.json"))?;
        let clips = clips
            .into_iter()
            .enumerate()
            .filter(|(i, _)| mask & (1 << i) != 0)
            .map(|(_, c)| c)
            .collect();
        let face = pollster::block_on(FaceLayer::load(
            entity,
            clips,
            &preview,
            &SyncResource::new(game.clone()),
        ))?;
        let (action, draws) =
            ActionPlayer::load(vec![], preview, |_| anyhow::bail!("unexpected effect"))?;
        player.scene.play_action(actor, action, draws)?;
        player.scene.set_action_face_layer(actor, face)?;
        let mut body = PapPose::named(&sklb, pap.clone(), b"cblm_hook_fs")?;
        player.scene.set_action_pose_sampler(actor, move |t| {
            body.sample(t).unwrap();
            Ok(body
                .local_pose(names.iter().map(|name| name.as_bytes()))
                .unwrap())
        })?;
        let mut frames = BTreeMap::new();
        for frame in [9, 10, 34, 35, 38, 41, 42, 59, 60, 38] {
            player
                .scene
                .seek_action(&player.assets, actor, f64::from(frame) / 30.)?;
            draw_face(player)?;
            let rgba = pixels()?;
            let hand = player
                .scene
                .entity_world(&player.assets, actor, Some("n_buki_r"))?;
            if let Some(dir) = &out {
                let f = std::fs::File::create(dir.join(format!("hook-{mask}-{frame}.png")))?;
                let mut encoder = png::Encoder::new(f, player.size[0], player.size[1]);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder.write_header()?.write_image_data(&rgba)?;
            }
            if let Some(previous) = frames.insert(frame, (rgba.clone(), hand)) {
                ensure!(
                    previous == (rgba, hand),
                    "backward seek changed frame {frame}"
                );
            }
        }
        player.scene.reset();
        player.scene.seek_action(&player.assets, actor, 38. / 30.)?;
        draw_face(player)?;
        ensure!(pixels()? == frames[&38].0, "replay changed overlap");
        player.scene.end_action(actor)?;
        controls.push(frames);
    }
    for frame in [9, 10, 34, 35, 38, 41, 42, 59, 60] {
        let (both, hand) = &controls[3][&frame];
        let diffs = [0, 1, 2].map(|mask| {
            let (single, other_hand) = &controls[mask][&frame];
            assert_eq!(hand, other_hand, "face moved the hand");
            both.chunks_exact(4)
                .zip(single.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
        });
        eprintln!("hooking frame {frame}, pixels vs body/flash/salute: {diffs:?}");
        match frame {
            9 | 10 | 60 => assert_eq!(diffs, [0; 3]),
            34 | 35 => assert_eq!(diffs[1], 0),
            38 | 41 => assert!(diffs.iter().all(|d| *d > 0)),
            42 | 59 => assert_eq!(diffs[2], 0),
            _ => unreachable!(),
        }
    }
    ensure!(
        controls[3][&10].1 != controls[3][&38].1,
        "body PAP did not move the hand"
    );
    Ok(())
}
