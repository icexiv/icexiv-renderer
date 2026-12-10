//! Capture before/after GPU screenshots for IMC attribute name mapping (#30690 + weapon)
//! and cross-race PBD / EPBD headgear deformation (Hrothgar M c1501 / Viera F c1801).
#[path = "support/outfit_cases.rs"]
mod outfit_cases;
#[path = "support/snapshot_pixels.rs"]
mod snapshot_pixels;

use anyhow::{Result, ensure};
use icexiv_renderer::assets::{
    SqPackResource,
    chara::assemble::CharacterCustomize,
    loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
};
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::{
    EntityBundle,
    actor::ActorAssets,
    standalone::StandaloneSpec,
};
use snapshot_pixels::{read_pixels, save};
use std::{fs, path::PathBuf};
use wgpu as w;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    ensure!(
        args.len() == 3 || ((4..=5).contains(&args.len()) && args[3] == "outfit"),
        "usage: imc_epbd_capture PREFIX OUTPUT_DIRECTORY [outfit [CASE]]"
    );
    let prefix = &args[1];
    let out = PathBuf::from(&args[2]);
    fs::create_dir_all(&out)?;

    let game_dir = std::env::var("XIV_GAME_DIR")
        .unwrap_or_else(|_| format!("{}/LinuxGames/ffxiv/game", std::env::var("HOME").unwrap()));
    let mut game = SqPackResource::from_existing(&game_dir);

    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::VULKAN,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    println!("GPU adapter: {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    const SIDE: u32 = 512;
    let size = w::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&w::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let mut renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;

    let mut render_scene = |scene: &Scene, assets: &Assets, name: &str, camera: Camera| -> Result<()> {
        renderer.render(
            &view,
            scene,
            assets,
            RenderFrame {
                viewport: [SIDE; 2],
                camera,
                options: Default::default(),
            },
        )?;
        let path = out.join(format!("{prefix}_{name}.png"));
        save(&path, SIDE, &read_pixels(&device, &queue, &tex, size)?)?;
        println!("saved {}", path.display());
        Ok(())
    };

    if args.len() >= 4 {
        let mut matched = false;
        for (label, request, camera) in outfit_cases::outfit_cases() {
            if args.get(4).is_some_and(|case| case != &label) {
                continue;
            }
            matched = true;
            let actor = ActorAssets::load(&mut game, &request)?;
            let bindings: std::collections::BTreeSet<_> = actor.model.meshes.iter()
                .filter(|mesh| mesh.lod.level == 0 && mesh.material_name.contains("b0001"))
                .map(|mesh| {
                    let model = mesh.path.split('#').next().unwrap();
                    (model, actor.model.materials[mesh.material_slot].path.as_deref())
                })
                .collect();
            println!("{label} skin bindings: {bindings:?}");
            let mut scene = Scene::new();
            let mut assets = Assets::new();
            scene.spawn(&mut assets, EntitySpec::default(), actor)?;
            render_scene(&scene, &assets, &label, camera)?;
        }
        ensure!(matched, "unknown outfit case");
        return Ok(());
    }

    // 1. Standalone #30690 (c0101) - front & 3/4 view
    {
        let spec = StandaloneSpec::Equipment {
            model_main: "131744".into(),
            model_sub: None,
            equip_slot_category: 4,
            race_id: 101,
            stain_ids: [0, 0],
            item_id: 30690,
        };
        let bundle = EntityBundle::load_standalone(&mut game, &spec, None)?;
        let tri_count: usize = bundle
            .model
            .meshes
            .iter()
            .filter(|m| m.lod.level == 0)
            .map(|m| m.indices.len() / 3)
            .sum();
        println!(
            "standalone #30690 c0101 LOD0 meshes={} tris={tri_count}",
            bundle.model.meshes.iter().filter(|m| m.lod.level == 0).count()
        );
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        render_scene(
            &scene,
            &assets,
            "30690_standalone_c0101",
            Camera {
                yaw: 0.35,
                pitch: 0.08,
                zoom: 1.95,
                pan: [0.0, 0.02],
                ..Default::default()
            },
        )?;
    }

    // 2. Dressed #30690 on Au Ra Male 6-0 (c1301 -> c0101) and Au Ra Female 6-1 (c1401 -> c0201)
    let top_30690 = DressedEquipmentPiece {
        item_id: 30690,
        item_name: "寄叶五三式强袭军装".into(),
        model_main: 131744,
        model_sub: 0,
        equip_slot_category: 4,
        stain_ids: [0, 0],
    };
    let short_glv_30691 = DressedEquipmentPiece {
        item_id: 30691,
        item_name: "寄叶五三式强袭手套".into(),
        model_main: 197279,
        model_sub: 0,
        equip_slot_category: 5,
        stain_ids: [0, 0],
    };
    let long_glv_e0160 = DressedEquipmentPiece {
        item_id: 10182,
        item_name: "e0160长手套".into(),
        model_main: 65696,
        model_sub: 0,
        equip_slot_category: 5,
        stain_ids: [0, 0],
    };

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
    let aura_f = CharacterCustomize {
        race: 6,
        gender: 1,
        tribe: 11,
        age: 1,
        head: 1,
        hair: 1,
        height: 50,
        ..Default::default()
    };

    for (label, customize, equipment) in [
        ("30690_aura_m", aura_m, vec![top_30690.clone()]),
        ("30690_aura_f", aura_f, vec![top_30690.clone()]),
        (
            "30690_aura_m_short_glv",
            aura_m,
            vec![top_30690.clone(), short_glv_30691.clone()],
        ),
        (
            "30690_aura_m_long_glv",
            aura_m,
            vec![top_30690.clone(), long_glv_e0160.clone()],
        ),
    ] {
        let req = DressedCharacterLoadRequest::new(customize, label).with_equipment(equipment);
        let actor = ActorAssets::load(&mut game, &req)?;
        let top_tris: usize = actor
            .model
            .meshes
            .iter()
            .filter(|m| m.lod.level == 0 && m.path.contains("e0672_top"))
            .map(|m| m.indices.len() / 3)
            .sum();
        println!("{label}: e0672_top LOD0 tris={top_tris}");
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), actor)?;
        render_scene(
            &scene,
            &assets,
            label,
            Camera {
                yaw: 0.35,
                pitch: 0.06,
                zoom: 2.05,
                pan: [0.0, 0.16],
                ..Default::default()
            },
        )?;
    }

    // 3. Cross-race EPBD headgear samples: Hrothgar M (race=7, gender=0, tribe=13 -> c1501)
    //    and Viera F (race=8, gender=1, tribe=15 -> c1801) wearing e0800_met & e0149_met
    let hroth_m = CharacterCustomize {
        race: 7,
        gender: 0,
        tribe: 13,
        age: 1,
        head: 1,
        hair: 1,
        height: 50,
        ..Default::default()
    };
    let viera_f = CharacterCustomize {
        race: 8,
        gender: 1,
        tribe: 15,
        age: 1,
        head: 1,
        hair: 1,
        height: 50,
        ..Default::default()
    };
    let hat_e0800 = DressedEquipmentPiece {
        item_id: 43404,
        item_name: "晨野遮阳帽".into(),
        model_main: 66336,
        model_sub: 0,
        equip_slot_category: 3,
        stain_ids: [0, 0],
    };
    let hat_e0149 = DressedEquipmentPiece {
        item_id: 7228,
        item_name: "旧化的宵光头冠".into(),
        model_main: 65685,
        model_sub: 0,
        equip_slot_category: 3,
        stain_ids: [0, 0],
    };
    for (label, customize, hat, cam) in [
        (
            "epbd_c1501_e0800",
            hroth_m,
            hat_e0800.clone(),
            Camera {
                yaw: 0.55,
                pitch: 0.05,
                zoom: 0.95,
                pan: [0.0, 0.52],
                ..Default::default()
            },
        ),
        (
            "epbd_c1801_e0800",
            viera_f,
            hat_e0800.clone(),
            Camera {
                yaw: 0.45,
                pitch: 0.05,
                zoom: 1.05,
                pan: [0.0, 0.52],
                ..Default::default()
            },
        ),
        (
            "epbd_c1501_e0149",
            hroth_m,
            hat_e0149.clone(),
            Camera {
                yaw: 0.55,
                pitch: 0.05,
                zoom: 0.95,
                pan: [0.0, 0.52],
                ..Default::default()
            },
        ),
        (
            "epbd_c1801_e0149",
            viera_f,
            hat_e0149.clone(),
            Camera {
                yaw: 0.45,
                pitch: 0.05,
                zoom: 1.05,
                pan: [0.0, 0.52],
                ..Default::default()
            },
        ),
    ] {
        let req = DressedCharacterLoadRequest::new(customize, label).with_equipment(vec![hat]);
        let actor = ActorAssets::load(&mut game, &req)?;
        let hat_path = actor
            .model
            .meshes
            .iter()
            .find(|m| m.path.contains("_met.mdl"))
            .map(|m| m.path.clone());
        println!("{label}: race_code={} hat_path={hat_path:?}", customize.race_code());
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), actor)?;
        render_scene(&scene, &assets, label, cam)?;
    }

    Ok(())
}
