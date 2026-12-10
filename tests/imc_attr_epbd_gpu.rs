#![cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]

use anyhow::Result;
use icexiv_renderer::assets::{
    SqPackResource,
    chara::assemble::CharacterCustomize,
    loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
};
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::{EntityBundle, actor::ActorAssets, standalone::StandaloneSpec};
use wgpu as w;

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
        width: 256,
        height: 256,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&w::TextureDescriptor {
        label: Some("imc-epbd-gpu-test"),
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
    let side = 256u32;
    let row = side * 4;
    let buf = device.create_buffer(&w::BufferDescriptor {
        label: None,
        size: u64::from(row * side),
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
                rows_per_image: Some(side),
            },
        },
        w::Extent3d {
            width: side,
            height: side,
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
fn gpu_30690_standalone_and_dressed_preserves_waist_and_hides_variant_a() -> Result<()> {
    let game_dir = std::env::var("XIV_GAME_DIR")
        .unwrap_or_else(|_| format!("{}/LinuxGames/ffxiv/game", std::env::var("HOME").unwrap()));
    let mut game = SqPackResource::from_existing(&game_dir);
    let (device, queue, tex, view, mut renderer) = gpu_context()?;

    // Standalone #30690 vs #30685 (subset 2 vs subset 1) must both render cleanly and differ.
    let mut render_standalone = |item_id: u32, model_main: &str| -> Result<Vec<u8>> {
        let spec = StandaloneSpec::Equipment {
            model_main: model_main.into(),
            model_sub: None,
            equip_slot_category: 4,
            race_id: 101,
            stain_ids: [0, 0],
            item_id,
        };
        let bundle = EntityBundle::load_standalone(&mut game, &spec, None)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        renderer.render(
            &view,
            &scene,
            &assets,
            RenderFrame {
                viewport: [256, 256],
                camera: Camera {
                    yaw: 0.35,
                    pitch: 0.08,
                    zoom: 1.95,
                    pan: [0.0, 0.02],
                    ..Default::default()
                },
                options: Default::default(),
            },
        )?;
        readback(&device, &queue, &tex)
    };
    let sub2 = render_standalone(30690, "131744")?;
    let sub1 = render_standalone(30685, "66208")?;
    assert!(non_bg_pixels(&sub2) > 4000);
    assert!(non_bg_pixels(&sub1) > 4000);
    assert!(diff_pixels(&sub2, &sub1) > 500, "subset 1 and subset 2 must differ visually");

    // Dressed #30690 on Au Ra M with short vs long gloves.
    let aura_m = CharacterCustomize {
        race: 6,
        gender: 0,
        tribe: 11,
        age: 1,
        head: 1,
        hair: 1,
        height: 50,
        ..Default::default()
    };
    let top = DressedEquipmentPiece {
        item_id: 30690,
        item_name: "寄叶五三式强袭军装".into(),
        model_main: 131744,
        model_sub: 0,
        equip_slot_category: 4,
        stain_ids: [0, 0],
    };
    let long_glv = DressedEquipmentPiece {
        item_id: 10182,
        item_name: "e0160长手套".into(),
        model_main: 65696,
        model_sub: 0,
        equip_slot_category: 5,
        stain_ids: [0, 0],
    };
    let actor = ActorAssets::load(
        &mut game,
        &DressedCharacterLoadRequest::new(aura_m, "gpu-30690").with_equipment(vec![top, long_glv]),
    )?;
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    scene.spawn(&mut assets, EntitySpec::default(), actor)?;
    renderer.render(
        &view,
        &scene,
        &assets,
        RenderFrame {
            viewport: [256, 256],
            camera: Camera {
                yaw: 0.35,
                pitch: 0.06,
                zoom: 2.05,
                pan: [0.0, 0.16],
                ..Default::default()
            },
            options: Default::default(),
        },
    )?;
    let dressed = readback(&device, &queue, &tex)?;
    assert!(non_bg_pixels(&dressed) > 5000);
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn gpu_epbd_cross_race_headgear_renders_c1501_and_c1801() -> Result<()> {
    let game_dir = std::env::var("XIV_GAME_DIR")
        .unwrap_or_else(|_| format!("{}/LinuxGames/ffxiv/game", std::env::var("HOME").unwrap()));
    let mut game = SqPackResource::from_existing(&game_dir);
    let (device, queue, tex, view, mut renderer) = gpu_context()?;

    let hat = DressedEquipmentPiece {
        item_id: 43404,
        item_name: "晨野遮阳帽".into(),
        model_main: 66336,
        model_sub: 0,
        equip_slot_category: 3,
        stain_ids: [0, 0],
    };
    for (race, gender, tribe) in [(7u8, 0u8, 13u8), (8, 1, 15)] {
        let cust = CharacterCustomize {
            race,
            gender,
            tribe,
            age: 1,
            head: 1,
            hair: 1,
            height: 50,
            ..Default::default()
        };
        let actor = ActorAssets::load(
            &mut game,
            &DressedCharacterLoadRequest::new(cust, "epbd-gpu").with_equipment(vec![hat.clone()]),
        )?;
        assert!(actor.model.meshes.iter().any(|m| m.path.contains("e0800_met")));
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), actor)?;
        renderer.render(
            &view,
            &scene,
            &assets,
            RenderFrame {
                viewport: [256, 256],
                camera: Camera {
                    yaw: 0.50,
                    pitch: 0.05,
                    zoom: 1.0,
                    pan: [0.0, 0.52],
                    ..Default::default()
                },
                options: Default::default(),
            },
        )?;
        let pixels = readback(&device, &queue, &tex)?;
        assert!(non_bg_pixels(&pixels) > 4000, "race {race} rendered blank");
    }
    Ok(())
}

#[path = "../examples/support/outfit_cases.rs"]
mod outfit_cases;

fn changed_in_rect(a: &[u8], b: &[u8], rect: [usize; 4]) -> usize {
    let [left, top, width, height] = rect;
    (top..top + height)
        .map(|y| {
            let start = 4 * (y * 256 + left);
            let end = start + 4 * width;
            diff_pixels(&a[start..end], &b[start..end])
        })
        .sum()
}

#[test]
fn gpu_dressed_slots_bind_wearer_skin_and_cover_limb_junctions() -> Result<()> {
    use icexiv_renderer::assets::chara::assemble::skin_race_for;

    if std::env::var("XIV_ALLOW_GPU_TESTS").as_deref() != Ok("1") {
        return Ok(());
    }
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let (device, queue, tex, view, mut renderer) = gpu_context()?;
    for (label, request, camera) in outfit_cases::outfit_cases() {
        let race = request.customize.race_code();
        let skin = skin_race_for(race);
        let actor = ActorAssets::load(&mut game, &request)?;
        let legs = request
            .equipment
            .iter()
            .any(|piece| piece.equip_slot_category == 7);
        let replaced = if legs { "e0001_dwn" } else { "e0001_top" };
        assert!(
            actor
                .model
                .meshes
                .iter()
                .all(|m| !m.path.contains(replaced)),
            "{label}"
        );
        let mut arm_meshes = Vec::new();
        let mut cloth_meshes = Vec::new();
        let mut has_leg_skin = false;
        for (i, mesh) in actor.model.meshes.iter().enumerate() {
            let path = actor.model.materials[mesh.material_slot].path.as_deref();
            if mesh.material_name.ends_with("b0001_a.mtrl") {
                let expected = format!(
                    "chara/human/c{skin:04}/obj/body/b0001/material/v0001/mt_c{skin:04}b0001_a.mtrl"
                );
                assert_eq!(path, Some(expected.as_str()), "{label} {}", mesh.path);
                assert_eq!(
                    actor.model.materials[mesh.material_slot]
                        .shader_package_name
                        .as_deref(),
                    Some("skin.shpk"),
                    "{label} {}",
                    mesh.path,
                );
                has_leg_skin |= mesh.path.contains("_dwn.mdl");
                if mesh.path.contains("e0672_top") {
                    arm_meshes.push(i);
                }
            } else if mesh.path.contains("e0672_top") {
                let version = if request.equipment[0].item_id == 30685 {
                    "v0001"
                } else {
                    "v0002"
                };
                assert!(path.unwrap().contains(version), "{label}: {path:?}");
                cloth_meshes.push(i);
            }
        }
        if label.contains("skirt") {
            assert!(has_leg_skin, "{label} must exercise the leg material");
        }
        if !legs {
            assert!(
                !arm_meshes.is_empty() && !cloth_meshes.is_empty(),
                "{label}"
            );
        }
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let id = scene.spawn(&mut assets, EntitySpec::default(), actor)?;
        if label == "c1301-30690" {
            // Exercise the borrowed c0101 top with c1301 skin across a context rebuild.
            renderer.capture_surface_draws(true);
            let mut submissions = Vec::new();
            let mut frames = Vec::new();
            for samples in [1, 4] {
                renderer.set_setting("msaa", RenderSettingValue::Int(samples))?;
                renderer.render(
                    &view,
                    &scene,
                    &assets,
                    RenderFrame {
                        viewport: [256; 2],
                        camera,
                        options: Default::default(),
                    },
                )?;
                submissions.push(
                    renderer.context().surface_draws().iter()
                        .map(|draw| (draw.batch, draw.indices.clone()))
                        .collect::<Vec<_>>(),
                );
                frames.push(readback(&device, &queue, &tex)?);
            }
            assert!(!submissions[0].is_empty());
            assert_eq!(submissions[0], submissions[1]);
            assert!(non_bg_pixels(&frames[1]) > 1000);
            assert!(diff_pixels(&frames[0], &frames[1]) > 0);
            renderer.set_setting("msaa", RenderSettingValue::Int(1))?;
            renderer.capture_surface_draws(false);
        }
        let mut frame = |hidden| -> Result<Vec<u8>> {
            scene
                .entity_mut(id)
                .unwrap()
                .prepared_options
                .hidden_mesh_indices = hidden;
            renderer.render(
                &view,
                &scene,
                &assets,
                RenderFrame {
                    viewport: [256; 2],
                    camera,
                    options: Default::default(),
                },
            )?;
            readback(&device, &queue, &tex)
        };
        let full = frame(None)?;
        assert!(non_bg_pixels(&full) > 1000, "{label}");
        if race != 1301 {
            continue;
        }

        // Follow center lines through both wrist or ankle joints in the fixed reference camera.
        let is_covered = |x: usize, y: usize| full[4 * (256 * y + x)..][..3] != full[..3];
        if legs {
            for y in 190..245 {
                assert!(
                    is_covered(107, y) && is_covered(154, y),
                    "{label} ankle y={y}"
                );
            }
        } else {
            for y in 80..105 {
                let left = 59 - (y - 80) * 9 / 10;
                let right = 222 + (y - 80) * 9 / 10;
                assert!(
                    is_covered(left, y) && is_covered(right, y),
                    "{label} wrist y={y}"
                );
            }
            if request.equipment.len() == 1 {
                let no_arms = frame(Some(arm_meshes))?;
                let no_cloth = frame(Some(cloth_meshes))?;
                let abdomen = [102, 49, 42, 18];
                assert_eq!(changed_in_rect(&full, &no_arms, abdomen), 0, "{label}");
                assert!(changed_in_rect(&full, &no_cloth, abdomen) > 650, "{label}");
                for (x, y) in [(51, 86), (230, 86)] {
                    let forearm = [x, y, 1, 1];
                    assert_eq!(
                        changed_in_rect(&full, &no_arms, forearm),
                        1,
                        "{label} {forearm:?}"
                    );
                    let start = 4 * (y * 256 + x);
                    assert_eq!(&no_arms[start..start + 3], &no_arms[..3], "{label} {forearm:?}");
                }
                for rect in [[43, 51, 36, 40], [199, 51, 35, 40]] {
                    let owned = changed_in_rect(&full, &no_arms, rect);
                    eprintln!("{label} arm {rect:?} owned={owned}");
                    assert!(owned > 250, "{label}: {owned}");
                }
            }
        }
    }
    Ok(())
}
