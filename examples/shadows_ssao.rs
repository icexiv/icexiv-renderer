//! Render a fixed skinned pose and crystal furnishing with a diffuse ground receiver.
//! Usage: shadows_ssao GAME/game OUTPUT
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

fn floor(half: f32) -> Result<ModelAsset> {
    let vertices = [
        [-half, 0., -half],
        [-half, 0., half],
        [half, 0., half],
        [half, 0., -half],
    ]
    .map(|p| {
        serde_json::json!({
        "position":p,"normal":[0,1,0],"bitangent":[0,0,1,1],"color":[1,1,1,1]})
    });
    Ok(ModelAsset {
        meshes: vec![serde_json::from_value(serde_json::json!({
        "path":"ground.mdl","partIndex":0,"materialIndex":0,"materialName":"ground","color":[0.55,0.55,0.55],
        "vertices":vertices,"indices":[0,1,2,0,2,3]}))?],
        ..Default::default()
    })
}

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
    let texture = device.create_texture(&w::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    let env = WorldEnvironment::from_lvb(
        &mut source,
        "bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb",
        0,
        0,
        1,
    )?;
    for actor_scene in [true, false] {
        let mut assets = Assets::new();
        let mut scene = Scene::new();
        let name = if actor_scene { "actor" } else { "furniture" };
        let half = if actor_scene {
            let request: ActorRequest = serde_json::from_str(include_str!("c0101-actor.json"))?;
            let actor = ActorAssets::load(&mut source, &request.dressed()?)?;
            let pap =
                source.read("chara/human/c0101/animation/a0001/bt_common/resident/idle.pap")?;
            let clips = load_animation_set_from_pap_bytes(&pap, &actor.skeleton)?;
            let pose = sample_animation_pose(&clips, 1, 750., &actor.skeleton);
            let id = scene.spawn(&mut assets, Default::default(), actor)?;
            scene.apply_actor_pose(&assets, id, &pose)?;
            1.35
        } else {
            let bundle = StandaloneSpec::Furniture {
                furniture_kind: "indoor".into(),
                model_key: 1503,
            }
            .load(&mut source, None)?;
            let b = bundle.model.bounds;
            eprintln!("furniture bounds {b:?}");
            scene.spawn(&mut assets, Default::default(), bundle)?;
            b.radius * 1.2
        };
        scene.add_entity(EntitySpec {
            model: assets.insert_model(floor(half)?),
            ..Default::default()
        })?;
        for (light, time) in if actor_scene {
            vec![("studio", None)]
        } else {
            vec![("morning", Some(36000.)), ("afternoon", Some(50400.))]
        } {
            scene.set_weather(time.map(|t| env.sample(t)).transpose()?);
            let frame = RenderFrame {
                viewport: [SIDE; 2],
                camera: Camera {
                    yaw: 0.35,
                    pitch: 0.22,
                    zoom: 2.2,
                    pan: [0., 0.25],
                    ..Default::default()
                },
                ..Default::default()
            };
            for (mode, shadows, ao) in [
                ("off", false, false),
                ("csm", true, false),
                ("csm-ao", true, true),
            ] {
                renderer.set_setting("shadowsEnabled", RenderSettingValue::Bool(shadows))?;
                renderer.set_setting("ssaoEnabled", RenderSettingValue::Bool(ao))?;
                renderer.step_and_render(&view, &mut scene, &assets, frame, 0.)?;
                save(
                    &out.join(format!("{name}-{light}-{mode}.png")),
                    SIDE,
                    &read_pixels(&device, &queue, &texture, size)?,
                )?;
            }
        }
    }
    Ok(())
}
