//! Render retail ActionTimeline 3829 and 5748 plus the same e0149 headpiece on three wearers.
#[path = "support/snapshot_pixels.rs"]
mod snapshot_pixels;
use anyhow::{Result, ensure};
use icexiv_renderer::assets::storage::resource::SqPackResource;
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::timeline::ActionPlayer;
use snapshot_pixels::{read_pixels, save};
use std::{fs, path::PathBuf};
use wgpu as w;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    ensure!(
        args.len() == 3,
        "usage: polish_capture MANIFEST_DIRECTORY OUTPUT_DIRECTORY"
    );
    let src = PathBuf::from(&args[1]);
    let out = PathBuf::from(&args[2]);
    fs::create_dir_all(&out)?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::VULKAN,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    println!("{:?}", adapter.get_info());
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
    use icexiv_renderer::assets::{
        Resource, SyncResource,
        chara::assemble::CharacterCustomize,
        loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
    };
    use icexiv_renderer::scene::actor::{ActorAssets, face::FaceLayer};
    for (race, tribe) in [(3, 5), (5, 9), (6, 11), (1, 1)] {
        let customize = CharacterCustomize {
            race,
            tribe,
            age: 1,
            head: if race == 1 { 1 } else { 0 },
            hair: 1,
            height: 50,
            ..Default::default()
        };
        let mut req = DressedCharacterLoadRequest::new(customize, "polish");
        if race != 1 {
            req = req.with_equipment(vec![DressedEquipmentPiece {
                item_id: 149,
                item_name: "e0149".into(),
                model_main: 65536 + 149,
                model_sub: 0,
                equip_slot_category: 3,
                stain_ids: [0; 2],
            }]);
        }
        let actor = ActorAssets::load(&mut game, &req)?;
        eprintln!(
            "race {race} {:?}",
            actor
                .model
                .meshes
                .iter()
                .find(|m| m.path.contains("e0149"))
                .map(|m| &m.path)
        );
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let owner = scene.spawn(&mut assets, EntitySpec::default(), actor)?;
        let render = |renderer: &mut Renderer,
                      scene: &Scene,
                      assets: &Assets,
                      label: &str,
                      camera: Camera|
         -> Result<()> {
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
            save(
                &out.join(format!("{label}.png")),
                SIDE,
                &read_pixels(&device, &queue, &tex, size)?,
            )?;
            Ok(())
        };
        if race != 1 {
            render(
                &mut renderer,
                &scene,
                &assets,
                &format!("race{race}"),
                Camera {
                    yaw: 0.35,
                    zoom: 2.2,
                    pan: [0., 0.35],
                    ..Default::default()
                },
            )?;
            continue;
        }
        for id in [5748, 3829] {
            let manifest: serde_json::Value =
                serde_json::from_slice(&fs::read(src.join(format!("{id}.json")))?)?;
            let mut preview: serde_json::Value =
                serde_json::from_str(include_str!("stone-preview.json"))?;
            preview["controllers"] = if id == 3829 {
                serde_json::json!([{"occurrence":0,"manager_ready":false}])
            } else {
                serde_json::json!([])
            };
            let mut events = vec![];
            if id == 3829 {
                events.push(serde_json::from_value(manifest["effects"][0].clone())?);
            }
            let (p, d) =
                ActionPlayer::load(events, serde_json::from_value(preview.clone())?, |path| {
                    Ok(game.read(path)?)
                })?;
            scene.play_action(owner, p, d)?;
            if id == 5748 {
                let clips = manifest["clips"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|c| manifest["papLayers"][c["name"].as_str().unwrap()] == "face")
                    .map(|c| {
                        let n = c["name"].as_str().unwrap();
                        let mut c = c.clone();
                        c["pap"] = manifest["paps"][n].clone();
                        c["sklb"] = manifest["papSkeletons"][n].clone();
                        serde_json::from_value(c)
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let layer = pollster::block_on(FaceLayer::load(
                    scene.entity(owner).unwrap(),
                    clips,
                    &serde_json::from_value(preview)?,
                    &SyncResource::new(game.clone()),
                ))?;
                scene.set_action_face_layer(owner, layer)?;
            }
            let mut replay = false;
            for frame in if id == 3829 {
                vec![0, 1, 2, 31, 32, 33]
            } else {
                vec![140, 151, 152, 155, 159, 160, 161, 152]
            } {
                if id == 3829 && frame == 33 {
                    scene.action_mut(owner).unwrap().set_controller_input(
                        serde_json::from_value(
                            serde_json::json!({"occurrence":0,"manager_ready":true}),
                        )?,
                    )?;
                }
                scene.seek_action(&assets, owner, frame as f64 / 30.)?;
                if id == 3829 {
                    eprintln!(
                        "frame {frame}: {:?}",
                        scene.action(owner).unwrap().controller_status(0)
                    );
                }
                let camera = if id == 5748 {
                    Camera {
                        zoom: 1.15,
                        pan: [0.075, 0.60],
                        ..Default::default()
                    }
                } else {
                    Camera {
                        zoom: 3.2,
                        ..Default::default()
                    }
                };
                let name = format!("{id}-{frame}");
                let path = out.join(format!("{name}.png"));
                let prior = if id == 5748 && frame == 152 && replay {
                    Some(fs::read(&path)?)
                } else {
                    None
                };
                render(&mut renderer, &scene, &assets, &name, camera)?;
                if let Some(prior) = prior {
                    ensure!(prior == fs::read(path)?, "rewind changed facial output");
                }
                if frame == 161 {
                    replay = true;
                }
            }
            if id == 3829 {
                scene.seek_action(&assets, owner, 2. / 30.)?;
                scene.action_mut(owner).unwrap().end_commands();
                for frame in [3, 4] {
                    if frame == 4 {
                        scene.action_mut(owner).unwrap().set_controller_input(
                            serde_json::from_value(
                                serde_json::json!({"occurrence":0,"manager_ready":true}),
                            )?,
                        )?;
                    }
                    scene.seek_action(&assets, owner, frame as f64 / 30.)?;
                    let status = scene.action(owner).unwrap().controller_status(0).unwrap();
                    eprintln!("early end frame {frame}: {status:?}");
                    render(
                        &mut renderer,
                        &scene,
                        &assets,
                        &format!("stop-{frame}"),
                        Camera {
                            zoom: 3.2,
                            ..Default::default()
                        },
                    )?;
                }
            }
        }
    }
    Ok(())
}
