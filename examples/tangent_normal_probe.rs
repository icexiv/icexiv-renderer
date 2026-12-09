//! Capture regression frames for bitangent skinning, SHPK normal-Y alignment,
//! and ColorTable Tile / Detail / Multi blending.
//! Usage: tangent_normal_probe <GAME_DIR> <OUT_DIR>
#[path = "support/snapshot_pixels.rs"]
mod snapshot_pixels;

use anyhow::{Result, ensure};
use icexiv_renderer::assets::storage::resource::SqPackResource;
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::standalone::{StandaloneAnimation, StandaloneSpec};
use snapshot_pixels::{read_pixels, save};
use std::{fs, path::PathBuf};
use wgpu as w;

const SIDE: u32 = 512;

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).map(PathBuf::from).collect();
    ensure!(
        args.len() == 2,
        "usage: tangent_normal_probe <GAME_DIR> <OUT_DIR>"
    );
    let game_dir = &args[0];
    let out_dir = &args[1];
    fs::create_dir_all(out_dir)?;

    let instance = w::Instance::new(w::InstanceDescriptor {
        backends: w::Backends::VULKAN,
        ..w::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    eprintln!("GPU adapter: {:?}", adapter.get_info());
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
    let mut source = SqPackResource::from_existing(game_dir);

    let capture = |renderer: &mut Renderer,
                   scene: &Scene,
                   assets: &Assets,
                   name: &str,
                   camera: Camera,
                   options: ModelRenderOptions|
     -> Result<()> {
        renderer.render(
            &view,
            scene,
            assets,
            RenderFrame {
                viewport: [SIDE; 2],
                camera,
                options,
            },
        )?;
        let pixels = read_pixels(&device, &queue, &tex, size)?;
        save(&out_dir.join(format!("{name}.png")), SIDE, &pixels)?;
        Ok(())
    };

    // 1. #10074 Minion Alphinaud (m8100b0001.mdl, characterlegacy.shpk, cbnm_id0 @ 0.7333s)
    {
        let spec = StandaloneSpec::Mesh {
            model: "chara/monster/m8100/obj/body/b0001/model/m8100b0001.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: Some("chara/monster/m8100/skeleton/base/b0001/skl_m8100b0001.sklb".into()),
        };
        let anim = StandaloneAnimation {
            pap: "chara/monster/m8100/animation/a0001/bt_common/resident/monster.pap".into(),
            record: "cbnm_id0".into(),
        };
        let bundle = spec.load(&mut source, Some(&anim))?;
        for m in &bundle.model.materials {
            eprintln!(
                "alphinaud mat: {:?} shpk={:?} value_mode={:?}",
                m.path, m.shader_package_name, m.value_mode
            );
        }
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        scene.advance(&assets, 0.7333)?;

        capture(
            &mut renderer,
            &scene,
            &assets,
            "alphinaud_front",
            Camera {
                yaw: 0.25,
                pitch: 0.12,
                zoom: 2.35,
                pan: [0.0, 0.02],
                ..Default::default()
            },
            ModelRenderOptions::default(),
        )?;
        capture(
            &mut renderer,
            &scene,
            &assets,
            "alphinaud_closeup",
            Camera {
                yaw: -0.35,
                pitch: 0.14,
                zoom: 1.55,
                pan: [0.0, 0.16],
                ..Default::default()
            },
            ModelRenderOptions::default(),
        )?;
        capture(
            &mut renderer,
            &scene,
            &assets,
            "alphinaud_normal_debug",
            Camera {
                yaw: 0.25,
                pitch: 0.12,
                zoom: 2.35,
                pan: [0.0, 0.02],
                ..Default::default()
            },
            ModelRenderOptions {
                debug_mode: ModelDebugMode::Normal,
                ..Default::default()
            },
        )?;
    }

    // 2. Other characterlegacy.shpk equipment (e6050 top, rigged on c0101 skeleton)
    {
        let spec = StandaloneSpec::Mesh {
            model: "chara/equipment/e6050/model/c0101e6050_top.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: Some("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb".into()),
        };
        let bundle = spec.load(&mut source, None)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        scene.advance(&assets, 0.0)?;
        capture(
            &mut renderer,
            &scene,
            &assets,
            "legacy_e6050",
            Camera {
                yaw: 0.45,
                pitch: 0.15,
                zoom: 2.4,
                ..Default::default()
            },
            ModelRenderOptions::default(),
        )?;
    }

    // 3. 7.0 character.shpk equipment (e6220 top, 32-row ColorTable + Tile Normal/ORB)
    {
        let spec = StandaloneSpec::Mesh {
            model: "chara/equipment/e6220/model/c0101e6220_top.mdl".into(),
            materials: Default::default(),
            variant: 1,
            sklb: Some("chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb".into()),
        };
        let bundle = spec.load(&mut source, None)?;
        for m in &bundle.model.materials {
            eprintln!(
                "e6220 mat: {:?} shpk={:?} tile_arr={:?} rows={}",
                m.path,
                m.shader_package_name,
                m.texture_arrays.tile_normal.is_some(),
                m.color_table_rows.as_ref().map_or(0, Vec::len)
            );
        }
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        scene.advance(&assets, 0.0)?;
        capture(
            &mut renderer,
            &scene,
            &assets,
            "chara70_e6220",
            Camera {
                yaw: 0.45,
                pitch: 0.15,
                zoom: 2.35,
                ..Default::default()
            },
            ModelRenderOptions::default(),
        )?;
    }

    // 4. BG Detail + AlphaMulti furniture (m0072 & m0105)
    for (label, mdl, yaw, zoom) in [
        (
            "bg_detail_m0072",
            "bgcommon/hou/indoor/general/0072/bgparts/fun_b0_m0072.mdl",
            0.55,
            2.3,
        ),
        (
            "bg_detail_m0105",
            "bgcommon/hou/indoor/general/0105/bgparts/fun_b0_m0105.mdl",
            0.55,
            2.3,
        ),
    ] {
        let spec = StandaloneSpec::Mesh {
            model: mdl.into(),
            materials: Default::default(),
            variant: 1,
            sklb: None,
        };
        let bundle = spec.load(&mut source, None)?;
        for m in &bundle.model.materials {
            eprintln!(
                "{label} mat: {:?} shpk={:?} mode={:?} det=({}, {}) det_arr={}",
                m.path,
                m.shader_package_name,
                m.value_mode,
                m.detail_id,
                m.multi_detail_id,
                m.texture_arrays.detail_normal.is_some()
            );
        }
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        scene.advance(&assets, 0.0)?;
        capture(
            &mut renderer,
            &scene,
            &assets,
            label,
            Camera {
                yaw,
                pitch: 0.22,
                zoom,
                ..Default::default()
            },
            ModelRenderOptions::default(),
        )?;
    }

    eprintln!("Saved all renders to {}", out_dir.display());
    Ok(())
}
