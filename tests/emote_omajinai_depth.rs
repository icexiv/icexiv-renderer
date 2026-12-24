//! Headless GPU regression test for Issue #21: emote #167 "祝祷" (omajinai) VFX occlusion.
//! Loads the exact actor (c1401) + sp07_loop.pap + vfx/emote_sp/omajinai/eff/em_omajinai0f.avfx
//! from local SqPack and verifies back-view occlusion and front-view visibility.

use anyhow::{Result, ensure};
use icexiv_renderer::animation::PapPose;
use icexiv_renderer::assets::chara::assemble::CharacterCustomize;
use icexiv_renderer::assets::loaders::DressedCharacterLoadRequest;
use icexiv_renderer::assets::storage::resource::{Resource, SqPackResource};
use icexiv_renderer::prelude::{Assets, Camera, EntitySpec, ModelRenderOptions, RenderFrame, Renderer, Scene};
use icexiv_renderer::scene::actor::ActorAssets;
use icexiv_renderer::scene::timeline::{ActionPlayer, BindTarget, Event, Preview};
use serde_json::json;
use std::path::PathBuf;

fn save_rgba_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(file, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(rgba)?;
    Ok(())
}

#[test]
#[ignore = "needs XIV_GAME_DIR and a GPU adapter"]
fn emote_omajinai_vfx_occluded_from_back_and_visible_from_front() -> Result<()> {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run_omajinai_check)?
        .join()
        .expect("omajinai check thread panicked")
}

fn run_omajinai_check() -> Result<()> {
    let dir = std::env::var("XIV_GAME_DIR")?;
    let shot_dir = std::env::var_os("OMAJINAI_SHOT_DIR").map(PathBuf::from);
    let shot_prefix = std::env::var("OMAJINAI_SHOT_PREFIX").unwrap_or_else(|_| "run".into());
    let mut game = SqPackResource::from_existing(&dir);

    // Exact customize bytes from issue-21.json (Au Ra Raen female, c1401).
    let customize_bytes: [u8; 26] = [
        6, 1, 1, 50, 11, 1, 1, 0, 16, 90, 90, 0, 12, 36, 0, 90, 4, 0, 1, 0, 43, 50, 0, 50, 0, 0,
    ];
    let customize = CharacterCustomize::from_bytes(&customize_bytes)
        .map_err(|e| anyhow::anyhow!("parse customize bytes: {e}"))?;
    let req = DressedCharacterLoadRequest::new(customize, "actor");
    let actor_assets = ActorAssets::load(&mut game, &req)?;

    // Animation: sp07_loop.pap retargeted from c0801 base skeleton.
    let pap_bytes = game.read("chara/human/c0801/animation/a0001/bt_common/emote_sp/sp07_loop.pap")?;
    let sklb_bytes = game.read("chara/human/c0801/skeleton/base/b0001/skl_c0801b0001.sklb")?;
    let loop_clip = PapPose::named(&sklb_bytes, pap_bytes, b"cbem_sp07_2lp")?;

    // Exact C012 effect event & preview from issue-21.json.
    let event: Event = serde_json::from_value(json!({
        "avfx": "vfx/emote_sp/omajinai/eff/em_omajinai0f.avfx",
        "chain": [
            {
                "ability_delay": 0, "actor": 2, "actor_start": 0, "command": 4,
                "conditions": null, "duration": 146, "start": 0,
                "tmb": "chara/action/emote_sp/sp07_loop.tmb", "track": 3, "track_start": 0
            },
            {
                "ability_delay": 0, "actor": 2, "actor_start": 0, "command": 12,
                "conditions": [[1,2,0],[19,268435508,0],[14,0,0],[17,3,0],[2,1,0],[13,0,0],[17,0,0],[2,1,0]],
                "duration": 30, "start": 1,
                "tmb": "chara/human/c0801/animation/a0001/bt_common/emote_sp/sp07_loop.pap",
                "track": 6, "track_start": 0
            }
        ],
        "color": [1, 1, 1, 1],
        "position": [0, 0, 0],
        "rotation_radians": [0, 0, 0],
        "scale": [1, 1, 1],
        "targets": [
            {"id": -1, "kind": 0, "origin": 1},
            {"id": -1, "kind": 0, "origin": 2}
        ],
        "visibility": 3
    }))?;
    let preview: Preview = serde_json::from_value(json!({
        "bindings": [
            {"position": [0, 0, 0], "target": {"id": -1, "kind": 0, "origin": 1}},
            {"position": [0, 0, 0], "target": {"id": -1, "kind": 0, "origin": 2}}
        ],
        "enabled_tracks": [
            ["chara/human/c0801/animation/a0001/bt_common/emote_sp/sp07_loop.pap", 6]
        ],
        "units_per_second": 30
    }))?;
    let (player, action_assets) = ActionPlayer::load(vec![event], preview, |p| Ok(game.read(p)?))?;

    let inst = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(inst.request_adapter(&Default::default()))?;
    eprintln!("Adapter: {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        required_features: adapter.features() & wgpu::Features::TEXTURE_COMPRESSION_BC,
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    const SIDE: u32 = 512;
    let size = wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("omajinai target"),
        size,
        format,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let read_pixels = || -> Result<Vec<u8>> {
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(SIDE * SIDE * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * SIDE),
                    rows_per_image: Some(SIDE),
                },
            },
            size,
        );
        let idx = queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::PollType::Wait { submission_index: Some(idx), timeout: None })?;
        rx.recv()??;
        Ok(buf.slice(..).get_mapped_range().to_vec())
    };

    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let actor = scene.spawn(&mut assets, EntitySpec::default(), actor_assets)?;
    scene.set_actor_clip(&assets, actor, loop_clip, None)?;
    scene.play_action(actor, player, action_assets)?;
    scene.bind_action_endpoint(actor, BindTarget { origin: 1, kind: 0, id: -1 }, actor, None)?;

    // Exact back camera from issue-21.json (web zoom=1 corresponds to camera zoom ~2.5).
    let back_cam = Camera {
        yaw: -3.1180016,
        pitch: 0.3702884,
        zoom: 2.5,
        pan: [0.0, 0.0],
        ..Default::default()
    };
    let front_cam = Camera {
        yaw: 0.0,
        pitch: 0.25,
        zoom: 2.5,
        pan: [0.0, 0.0],
        ..Default::default()
    };

    // Advance 60 frames (1.0s) into the C012 window (start=1, duration=30 @ 30Hz -> active 0.033s..1.033s).
    for tick in 0..60 {
        let frame = RenderFrame {
            viewport: [SIDE, SIDE],
            camera: back_cam,
            options: ModelRenderOptions { vfx_enabled: true, ..Default::default() },
        };
        renderer.step_and_render(&view, &mut scene, &assets, frame, if tick == 0 { 0.0 } else { 1.0 / 60.0 })?;
    }

    // Print diagnostics about hands, torso, and sampled VFX particles.
    for bone in ["n_hara", "j_mune", "j_kao", "j_te_l", "j_te_r"] {
        if let Ok(m) = scene.entity_world(&assets, actor, Some(bone)) {
            let p = m.w_axis;
            eprintln!("bone {bone:8}: ({:.4}, {:.4}, {:.4})", p.x, p.y, p.z);
        }
    }
    if let Some(action) = scene.action(actor) {
        let (quads, meshes) = action.sample();
        eprintln!("Sampled quads: {}, meshes: {}", quads.len(), meshes.len());
        for (i, q) in quads.iter().enumerate() {
            eprintln!(
                "  quad[{i:2}] ptcl={} type={:?} pos=({:.3},{:.3},{:.3}) size=({:.3},{:.3}) DsDt={} DsDw={} DsSp={} DOTy={} DpOf={:.5} color=({:.2},{:.2},{:.2},{:.2})",
                q.particle_index, q.particle_type,
                q.position[0], q.position[1], q.position[2],
                q.size[0], q.size[1],
                q.depth_test, q.depth_write, q.soft_particle,
                q.depth_offset_type, q.depth_offset,
                q.color[0], q.color[1], q.color[2], q.color[3]
            );
        }
    }

    let render_shot = |renderer: &mut Renderer, scene: &mut Scene, cam: Camera, vfx: bool, msaa: u32| -> Result<Vec<u8>> {
        let frame = RenderFrame {
            viewport: [SIDE, SIDE],
            camera: cam,
            options: ModelRenderOptions {
                vfx_enabled: vfx,
                msaa_samples: msaa,
                ..Default::default()
            },
        };
        renderer.step_and_render(&view, scene, &assets, frame, 0.0)?;
        read_pixels()
    };

    for msaa in [4u32, 1u32] {
        let back_vfx = render_shot(&mut renderer, &mut scene, back_cam, true, msaa)?;
        let back_no_vfx = render_shot(&mut renderer, &mut scene, back_cam, false, msaa)?;
        let front_vfx = render_shot(&mut renderer, &mut scene, front_cam, true, msaa)?;
        let front_no_vfx = render_shot(&mut renderer, &mut scene, front_cam, false, msaa)?;

        if msaa == 4 {
            if let Some(dir) = &shot_dir {
                save_rgba_png(&dir.join(format!("{shot_prefix}_back.png")), SIDE, SIDE, &back_vfx)?;
                save_rgba_png(&dir.join(format!("{shot_prefix}_back_no_vfx.png")), SIDE, SIDE, &back_no_vfx)?;
                save_rgba_png(&dir.join(format!("{shot_prefix}_front.png")), SIDE, SIDE, &front_vfx)?;
                save_rgba_png(&dir.join(format!("{shot_prefix}_front_no_vfx.png")), SIDE, SIDE, &front_no_vfx)?;
            }
        }

        // Measure how much the VFX changes pixels strictly inside the character's back torso/head
        // silhouette vs front torso/hands silhouette.
        let bg = [back_no_vfx[0], back_no_vfx[1], back_no_vfx[2]];
        let is_char = |px: &[u8]| {
            (px[0] as i32 - bg[0] as i32).abs()
                + (px[1] as i32 - bg[1] as i32).abs()
                + (px[2] as i32 - bg[2] as i32).abs()
                > 18
        };
        let mut back_torso_total = 0usize;
        let mut back_torso_bright_diff = 0usize;
        let mut back_torso_mae = 0.0f64;
        let mut front_torso_total = 0usize;
        let mut front_torso_bright_diff = 0usize;
        let mut front_torso_mae = 0.0f64;

        // Upper torso/head region in the center of the 512x512 frame (x in 192..320, y in 96..288).
        for y in 96..288 {
            for x in 192..320 {
                let idx = (y * SIDE as usize + x) * 4;
                if is_char(&back_no_vfx[idx..idx + 4]) {
                    back_torso_total += 1;
                    let dr = (back_vfx[idx] as i32 - back_no_vfx[idx] as i32).abs();
                    let dg = (back_vfx[idx + 1] as i32 - back_no_vfx[idx + 1] as i32).abs();
                    let db = (back_vfx[idx + 2] as i32 - back_no_vfx[idx + 2] as i32).abs();
                    let diff = (dr + dg + db) as f64 / 3.0;
                    back_torso_mae += diff;
                    if diff > 25.0 {
                        back_torso_bright_diff += 1;
                    }
                }
                if is_char(&front_no_vfx[idx..idx + 4]) {
                    front_torso_total += 1;
                    let dr = (front_vfx[idx] as i32 - front_no_vfx[idx] as i32).abs();
                    let dg = (front_vfx[idx + 1] as i32 - front_no_vfx[idx + 1] as i32).abs();
                    let db = (front_vfx[idx + 2] as i32 - front_no_vfx[idx + 2] as i32).abs();
                    let diff = (dr + dg + db) as f64 / 3.0;
                    front_torso_mae += diff;
                    if diff > 25.0 {
                        front_torso_bright_diff += 1;
                    }
                }
            }
        }
        let back_ratio = back_torso_bright_diff as f64 / back_torso_total.max(1) as f64;
        let back_mae = back_torso_mae / back_torso_total.max(1) as f64;
        let front_ratio = front_torso_bright_diff as f64 / front_torso_total.max(1) as f64;
        let front_mae = front_torso_mae / front_torso_total.max(1) as f64;
        eprintln!(
            "MSAA {msaa}x BACK upper torso/head: total={back_torso_total} bright_diff={back_torso_bright_diff} ({:.1}%) mae={back_mae:.2}",
            100.0 * back_ratio
        );
        eprintln!(
            "MSAA {msaa}x FRONT upper torso/head: total={front_torso_total} bright_diff={front_torso_bright_diff} ({:.1}%) mae={front_mae:.2}",
            100.0 * front_ratio
        );
        ensure!(
            back_torso_total > 5000 && front_torso_total > 5000,
            "MSAA {msaa}x character silhouette unexpectedly small"
        );
        // Before the Issue #21 fix, unscaled Forward-Z DpOf pushed omajinai particles ~1.37m
        // toward the camera and bled across >50% of the character's back (mae ~43.8).
        ensure!(
            back_ratio < 0.08 && back_mae < 8.0,
            "MSAA {msaa}x back view VFX bled through torso/head: bright={:.1}% mae={back_mae:.2}",
            100.0 * back_ratio
        );
        ensure!(
            front_ratio > 0.30 && front_mae > 25.0,
            "MSAA {msaa}x front view should show bright omajinai VFX: bright={:.1}% mae={front_mae:.2}",
            100.0 * front_ratio
        );
    }
    Ok(())
}
