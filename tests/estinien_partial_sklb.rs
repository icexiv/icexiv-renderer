//! Regression tests for Issue #19: Estinien (1016761 / c0501e9105_met.mdl) and
//! equipment/character partial SKLB discovery + safe fallback binding.
#![cfg(not(target_arch = "wasm32"))]

use anyhow::Result;
use icexiv_renderer::assets::{
    Resource, ResourceError, SqPackResource,
    chara::assemble::CharacterCustomize,
    loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
};
use icexiv_renderer::scene::{EntityBundle, actor::ActorAssets, standalone::StandaloneSpec};

fn game_dir() -> String {
    std::env::var("XIV_GAME_DIR")
        .unwrap_or_else(|_| format!("{}/LinuxGames/ffxiv/game", std::env::var("HOME").unwrap()))
}

fn estinien_request() -> Result<DressedCharacterLoadRequest> {
    // Exact customize & equipment from NPC 1016761 (埃斯蒂尼安, Issue #19 diagnostic report).
    let customize = CharacterCustomize::from_bytes(&[
        2, 0, 1, 50, 3, 208, 5, 1, 74, 6, 161, 0, 0, 1, 2, 6, 129, 4, 0, 1, 0, 50, 1, 50, 0, 1,
    ])
    .map_err(anyhow::Error::msg)?;
    Ok(DressedCharacterLoadRequest::new(customize, "estinien_1016761").with_equipment(vec![
        DressedEquipmentPiece {
            item_id: 0,
            item_name: "头部".into(),
            model_main: 140177, // e9105 v2
            model_sub: 0,
            equip_slot_category: 3,
            stain_ids: [0, 0],
        },
        DressedEquipmentPiece {
            item_id: 0,
            item_name: "身体".into(),
            model_main: 74651, // e9115 v1
            model_sub: 0,
            equip_slot_category: 4,
            stain_ids: [0, 0],
        },
        DressedEquipmentPiece {
            item_id: 0,
            item_name: "手部".into(),
            model_main: 74651, // e9115 v1
            model_sub: 0,
            equip_slot_category: 5,
            stain_ids: [0, 0],
        },
        DressedEquipmentPiece {
            item_id: 0,
            item_name: "腿部".into(),
            model_main: 458788, // e0036 v7
            model_sub: 0,
            equip_slot_category: 7,
            stain_ids: [0, 0],
        },
        DressedEquipmentPiece {
            item_id: 0,
            item_name: "脚部".into(),
            model_main: 458788, // e0036 v7
            model_sub: 0,
            equip_slot_category: 8,
            stain_ids: [0, 0],
        },
    ]))
}

struct BlockingResource<'a> {
    inner: &'a mut SqPackResource,
    blocked: &'a str,
}

impl Resource for BlockingResource<'_> {
    fn read(&mut self, path: &str) -> icexiv_renderer::assets::storage::resource::Result<Vec<u8>> {
        if path.eq_ignore_ascii_case(self.blocked) {
            return Err(ResourceError::FileNotFound {
                path: path.to_owned(),
            });
        }
        self.inner.read(path)
    }

    fn exists(&mut self, path: &str) -> bool {
        if path.eq_ignore_ascii_case(self.blocked) {
            return false;
        }
        self.inner.exists(path)
    }
}

#[test]
#[ignore = "requires XIV_GAME_DIR"]
fn retail_estinien_and_partial_sklb_edge_cases_load_cleanly() -> Result<()> {
    let mut game = SqPackResource::from_existing(game_dir());
    let req = estinien_request()?;

    // 1. Estinien (1016761) loads cleanly with direct non-EST partial SKLB m9105 attached.
    let actor = ActorAssets::load(&mut game, &req)?;
    let bundle: EntityBundle = actor.into();
    let mut scene = icexiv_renderer::prelude::Scene::new();
    let mut assets = icexiv_renderer::prelude::Assets::new();
    let id = scene.spawn(&mut assets, Default::default(), bundle)?;
    let m9105 = "chara/human/c0501/skeleton/met/m9105/skl_c0501m9105.sklb";
    let attached = scene
        .entity(id)
        .unwrap()
        .actor_partial_rigs()
        .find(|(p, _)| *p == m9105)
        .map(|(_, sk)| sk);
    let sk = attached.expect("skl_c0501m9105.sklb must be attached for Estinien");
    assert!(sk.bone_index("j_ex_met_va").is_some());
    assert!(sk.bone_index("j_ex_met_vb").is_some());
    assert!(
        scene.entity(id).unwrap().visor_state().is_some(),
        "Estinien GMP visor must remain enabled"
    );

    // 2. Standalone e9105 helmet also loads and attaches m9105.
    let standalone = EntityBundle::load_standalone(
        &mut game,
        &StandaloneSpec::Equipment {
            model_main: "140177".into(),
            model_sub: None,
            equip_slot_category: 3,
            race_id: 501,
            stain_ids: [0, 0],
            item_id: 0,
        },
        None,
    )?;
    let sid = scene.spawn(&mut assets, Default::default(), standalone)?;
    assert!(
        scene
            .entity(sid)
            .unwrap()
            .actor_partial_rigs()
            .any(|(p, _)| p == m9105),
        "standalone e9105 must attach skl_c0501m9105.sklb"
    );

    // 3. Simulating an older VFS snapshot missing skl_c0501m9105.sklb falls back cleanly without crashing.
    {
        let mut blocked = BlockingResource {
            inner: &mut game,
            blocked: m9105,
        };
        let fallback_actor = ActorAssets::load(&mut blocked, &req)?;
        let fid = scene.spawn(&mut assets, Default::default(), fallback_actor)?;
        assert!(
            !scene
                .entity(fid)
                .unwrap()
                .actor_partial_rigs()
                .any(|(p, _)| p == m9105),
        );
    }

    // 4. Other retail edge cases across equipment & hair:
    //    - e5054_met (no partial SKLB anywhere in SqPack)
    //    - e0030_met on Male Viera c1701 (missing race EST/SKLB)
    //    - e6081_met on Female Roegadyn c1201 (Maya c_ex_met_a_* + e_kao)
    //    - e0495_top on Male Highlander c0301 (Maya e_buki_kosi_l)
    //    - c0801h0204 (secondary hair SKLB h0167 beyond EST h0002)
    //    - c0401h0010 (Maya e_kao in hair)
    //    - c0801h0123 (stray "skeleton" bone in hair)
    let make_cust = |race: u8, tribe: u8, gender: u8, head: u8, hair: u8| CharacterCustomize {
        race,
        tribe,
        gender,
        age: 1,
        height: 50,
        head,
        hair,
        ..Default::default()
    };
    let eq_piece = |slot: u32, set: u64| DressedEquipmentPiece {
        item_id: 0,
        item_name: String::new(),
        model_main: set | (1 << 16),
        model_sub: 0,
        equip_slot_category: slot,
        stain_ids: [0, 0],
    };

    for (label, cust, equip) in [
        ("c0101_e5054_met", make_cust(1, 1, 0, 1, 1), vec![eq_piece(3, 5054)]),
        ("c1701_e0030_met", make_cust(8, 15, 0, 1, 1), vec![eq_piece(3, 30)]),
        ("c1201_e6081_met", make_cust(3, 5, 1, 1, 1), vec![eq_piece(3, 6081)]),
        ("c0301_e0495_top", make_cust(1, 2, 0, 1, 1), vec![eq_piece(4, 495)]),
        ("c0101_e9140_met", make_cust(1, 1, 0, 1, 1), vec![eq_piece(3, 9140)]),
        ("c0401_h0010_hir", make_cust(1, 2, 1, 1, 10), vec![]),
        ("c0801_h0123_hir", make_cust(4, 7, 1, 1, 123), vec![]),
    ] {
        let r = DressedCharacterLoadRequest::new(cust, label).with_equipment(equip);
        ActorAssets::load(&mut game, &r)
            .map_err(|e| anyhow::anyhow!("{label} failed to load: {e:#}"))?;
    }

    // Secondary hair SKLB discovery: c0801h0204 must attach h0167!
    let r_h204 = DressedCharacterLoadRequest::new(make_cust(4, 7, 1, 1, 204), "c0801_h0204");
    let a_h204 = ActorAssets::load(&mut game, &r_h204)?;
    let id_h204 = scene.spawn(&mut assets, Default::default(), a_h204)?;
    assert!(
        scene
            .entity(id_h204)
            .unwrap()
            .actor_partial_rigs()
            .any(|(p, _)| p == "chara/human/c0801/skeleton/hair/h0167/skl_c0801h0167.sklb"),
        "c0801h0204 must attach secondary hair partial SKLB h0167"
    );

    Ok(())
}

#[cfg(feature = "gpu-tests")]
mod gpu {
    use super::*;
    use icexiv_renderer::assets::formats::havok::animation::{
        load_animation_set_from_pap_bytes, sample_animation_pose,
    };
    use icexiv_renderer::prelude::*;
    use wgpu as w;

    const SIDE: u32 = 512;

    fn gpu_context() -> Result<(w::Device, w::Queue, w::Texture, w::TextureView, Renderer)> {
        assert_eq!(
            std::env::var("XIV_ALLOW_GPU_TESTS").as_deref(),
            Ok("1"),
            "native GPU tests require XIV_ALLOW_GPU_TESTS=1"
        );
        let instance = w::Instance::new(w::InstanceDescriptor {
            backends: w::Backends::VULKAN,
            ..w::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
            required_limits: Renderer::required_limits(adapter.limits()),
            ..Default::default()
        }))?;
        let format = w::TextureFormat::Rgba8UnormSrgb;
        let size = w::Extent3d {
            width: SIDE,
            height: SIDE,
            depth_or_array_layers: 1,
        };
        let tex = device.create_texture(&w::TextureDescriptor {
            label: Some("issue19-estinien-gpu-test"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: w::TextureDimension::D2,
            format,
            usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
        Ok((device, queue, tex, view, renderer))
    }

    fn readback(device: &w::Device, queue: &w::Queue, tex: &w::Texture) -> Result<Vec<u8>> {
        let row = SIDE * 4;
        let buf = device.create_buffer(&w::BufferDescriptor {
            label: None,
            size: u64::from(row * SIDE),
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &buf,
                layout: w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(SIDE),
                },
            },
            w::Extent3d {
                width: SIDE,
                height: SIDE,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(w::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = device.poll(w::PollType::wait_indefinitely());
        rx.recv()??;
        let data = slice.get_mapped_range().to_vec();
        buf.unmap();
        Ok(data)
    }

    fn save_png_if_requested(name: &str, rgba: &[u8]) -> Result<()> {
        let Some(dir) = std::env::var_os("XIV_ISSUE19_SHOTS_DIR") else {
            return Ok(());
        };
        std::fs::create_dir_all(&dir)?;
        let path = std::path::Path::new(&dir).join(name);
        image::save_buffer(&path, rgba, SIDE, SIDE, image::ColorType::Rgba8)?;
        Ok(())
    }

    fn non_bg_pixels(rgba: &[u8]) -> usize {
        let bg = &rgba[..4];
        rgba.chunks_exact(4).filter(|p| *p != bg).count()
    }

    fn diff_pixels(a: &[u8], b: &[u8]) -> usize {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(x, y)| x != y)
            .count()
    }

    #[test]
    #[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
    fn gpu_estinien_1016761_renders_helmet_and_visor_cleanly() -> Result<()> {
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(run_estinien_gpu)?
            .join()
            .expect("estinien GPU test thread panicked")
    }

    fn run_estinien_gpu() -> Result<()> {
        let mut game = SqPackResource::from_existing(game_dir());
        let (device, queue, tex, view, mut renderer) = gpu_context()?;
        let req = estinien_request()?;

        let mut render_shot =
            |scene: &Scene, assets: &Assets, yaw: f32, pitch: f32, zoom: f32, pan: [f32; 2]| -> Result<Vec<u8>> {
                renderer.render(
                    &view,
                    scene,
                    assets,
                    RenderFrame {
                        viewport: [SIDE, SIDE],
                        camera: Camera {
                            yaw,
                            pitch,
                            zoom,
                            pan,
                            ..Default::default()
                        },
                        options: Default::default(),
                    },
                )?;
                readback(&device, &queue, &tex)
            };

        // 1. Full Estinien (1016761) in retail c0501 idle pose with direct m9105 SKLB.
        let actor_assets = ActorAssets::load(&mut game, &req)?;
        let pap = game.read("chara/human/c0501/animation/a0001/bt_common/resident/idle.pap")?;
        let anim_set = load_animation_set_from_pap_bytes(&pap, &actor_assets.skeleton)?;
        let idle_idx = anim_set
            .animations
            .iter()
            .position(|a| a.name == "cbnm_id0")
            .unwrap_or(0);
        let idle_pose = sample_animation_pose(&anim_set, idle_idx, 0.0, &actor_assets.skeleton);

        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let actor_id = scene.spawn(&mut assets, EntitySpec::default(), actor_assets)?;
        scene.apply_actor_pose(&assets, actor_id, &idle_pose)?;

        let full_closed = render_shot(&scene, &assets, 0.35, 0.06, 2.7, [0.0, 0.0])?;
        assert!(non_bg_pixels(&full_closed) > 15_000, "Estinien full body did not render");
        save_png_if_requested("estinien_full_closed.png", &full_closed)?;

        // Head close-up: visor closed vs visor open
        let head_closed = render_shot(&scene, &assets, 0.42, 0.04, 0.72, [0.0, 0.62])?;
        assert!(non_bg_pixels(&head_closed) > 15_000, "Estinien head close-up did not render");
        save_png_if_requested("estinien_head_closed.png", &head_closed)?;

        scene.set_visor(&assets, actor_id, true, true)?;
        let head_open = render_shot(&scene, &assets, 0.42, 0.04, 0.72, [0.0, 0.62])?;
        save_png_if_requested("estinien_head_visor_open.png", &head_open)?;
        let visor_diff = diff_pixels(&head_closed, &head_open);
        assert!(
            visor_diff > 1_000,
            "Estinien /visor toggle must move helmet visor (diff_pixels={visor_diff})"
        );

        // 2. Same Estinien in idle pose with skl_c0501m9105.sklb blocked (simulating VFS fallback):
        //    must render cleanly with identical closed-pose helmet geometry tracking animated j_kao.
        let m9105 = "chara/human/c0501/skeleton/met/m9105/skl_c0501m9105.sklb";
        let fallback_actor = {
            let mut blocked = BlockingResource {
                inner: &mut game,
                blocked: m9105,
            };
            ActorAssets::load(&mut blocked, &req)?
        };
        let mut fb_scene = Scene::new();
        let mut fb_assets = Assets::new();
        let fb_actor = fb_scene.spawn(&mut fb_assets, EntitySpec::default(), fallback_actor)?;
        fb_scene.apply_actor_pose(&fb_assets, fb_actor, &idle_pose)?;
        let head_fallback = render_shot(&fb_scene, &fb_assets, 0.42, 0.04, 0.72, [0.0, 0.62])?;
        save_png_if_requested("estinien_head_fallback_no_sklb.png", &head_fallback)?;
        let fb_diff = diff_pixels(&head_closed, &head_fallback);
        assert!(
            fb_diff == 0,
            "VFS-fallback closed helmet should match real SKLB idle pose (diff_pixels={fb_diff})"
        );

        Ok(())
    }
}
