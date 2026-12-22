use super::*;
use crate::prelude::{Assets, EntitySpec, RenderFrame, Renderer, Scene};
use crate::scene::EntityBundle;

fn helmet(game: &mut SqPackResource, set: u32, variant: u32) -> Result<EntityBundle> {
    let spec = StandaloneSpec::Equipment {
        model_main: (set | (variant << 16)).to_string(),
        model_sub: None,
        equip_slot_category: 3,
        race_id: 101,
        stain_ids: [0; 2],
        item_id: 0,
    };
    EntityBundle::load_standalone(game, &spec, None)
}

struct Image {
    rgba: Vec<u8>,
    hdr: Vec<[f32; 4]>,
}

fn draw(
    r: &mut Renderer,
    c: &Capture,
    scene: &Scene,
    assets: &Assets,
    label: &str,
    dark: bool,
) -> Result<Image> {
    let mut frame = RenderFrame {
        viewport: [SIDE; 2],
        options: ModelRenderOptions {
            key_light_intensity: if dark { 0. } else { 1. },
            ambient_intensity: if dark { 0. } else { 1. },
            vfx_enabled: false,
            ..preview()
        },
        ..Default::default()
    };
    frame.camera.yaw = 0.55;
    frame.camera.pitch = 0.07;
    frame.camera.zoom = if label.starts_with("e0002_v0147") {
        4.6
    } else {
        2.85
    };
    let target = c.target.create_view(&Default::default());
    r.render(&target, scene, assets, frame)?;
    let rgba = gpu::read_texture_rgba(r.context(), &c.target, SIDE, SIDE)?;
    let hdr = gpu::read_texture_rgba16f(
        r.context(),
        r.context().hdr_scene_texture().unwrap(),
        SIDE,
        SIDE,
    )?;
    if !label.is_empty() {
        save(label, &rgba)?;
        if let Some(dir) = std::env::var_os("XIV_OPTICS_IMAGES") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{label}.f32")),
                bytemuck::cast_slice(&hdr),
            )?;
        }
    }
    Ok(Image { rgba, hdr })
}

#[test]
fn retail_visor_roundtrip() -> Result<()> {
    let mut game = game()?;
    let c = Capture::new(1)?;
    let mut r = Renderer::new(
        c.ctx.device().clone(),
        c.ctx.queue().clone(),
        c.ctx.format(),
        Default::default(),
    )?;
    r.capture_surface_draws(true);
    for (set, variant) in [
        (2, 1),
        (2, 141),
        (2, 147),
        (36, 1),
        (836, 1),
        (836, 2),
        (110, 1),
        (110, 2),
    ] {
        let label = format!("e{set:04}_v{variant:04}");
        let bundle = helmet(&mut game, set, variant)?;
        let parts = bundle
            .model
            .meshes
            .iter()
            .filter(|m| {
                m.submesh
                    .as_ref()
                    .is_some_and(|s| s.attribute_names.iter().any(|n| n == "atr_vsr"))
            })
            .count();
        eprintln!(
            "HELMET {label} vsr={parts} materials={:?}",
            bundle
                .model
                .materials
                .iter()
                .map(|m| (&m.path, &m.shader_package_name))
                .collect::<Vec<_>>()
        );
        if set == 110 {
            let rows = bundle.model.materials[0].active_color_table().unwrap();
            let lit: Vec<_> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.emissive.iter().any(|v| *v > 0.))
                .map(|(i, r)| (i, r.emissive))
                .collect();
            eprintln!("ROWS {label} {lit:?}");
            assert_eq!(
                lit.iter().map(|p| p.0).collect::<Vec<_>>(),
                if variant == 1 { vec![10, 11] } else { vec![11] }
            );
        }
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let id = scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        scene.advance(&assets, 0.)?;
        let initial = scene.entity(id).unwrap();
        let model = initial.model;
        let joints = initial
            .actor_partial_rigs()
            .flat_map(|(_, rig)| rig.bone_names.iter())
            .filter(|n| n.starts_with("j_ex_met_v"))
            .collect::<Vec<_>>();
        eprintln!("JOINTS {label} {joints:?} {:?}", initial.visor_state());
        let joints_count = joints.len();
        let off = draw(&mut r, &c, &scene, &assets, &format!("{label}_off"), false)?;
        let start = r.stats();
        let usual: Vec<_> = r
            .context()
            .surface_draws()
            .iter()
            .map(|d| d.batch)
            .collect();
        let handle = r.instance_handle(&scene, id);
        let entry =
            crate::assets::formats::gmp::Gmp::parse(&game.read(crate::assets::formats::gmp::PATH)?)
                .unwrap()
                .entry(set as usize)
                .unwrap();
        let mut mid = None;
        scene.set_visor(&assets, id, true, false)?;
        for (ticks, stage) in [(0, "start"), (4, "mid"), (5, "on")] {
            scene.step_ticks(&assets, ticks)?;
            let entity = scene.entity(id).unwrap();
            eprintln!(
                "STATE {label} {stage} {:?} {}",
                entity.visor_state().unwrap().angles.map(f32::to_degrees),
                entity.visor_state().unwrap().scalar
            );
            let image = draw(
                &mut r,
                &c,
                &scene,
                &assets,
                &format!("{label}_{stage}"),
                false,
            )?;
            let diff = delta(&format!("{label}_{stage}"), &off.rgba, &image.rgba);
            let state = entity.visor_state().unwrap();
            let dt = match stage {
                "start" => 0.,
                "mid" => 4. / 60.,
                _ => 9. / 60.,
            };
            let expected = entry.radians().map(|a| {
                if entry.smooth() {
                    a.min(dt * entry.angular_speed())
                } else {
                    a
                }
            });
            for (actual, goal) in state.angles.into_iter().zip(expected) {
                assert!((actual - goal).abs() < 1e-5);
            }
            assert_eq!(state.transitioning, entry.smooth() && stage != "on");
            if (stage == "start" && set != 836) || (set == 2 && variant != 147) {
                assert_eq!(diff, 0);
            }
            if stage == "mid" {
                mid = Some(image.rgba.clone());
            }
            if stage == "on" && (set != 2 || variant == 147) {
                assert!(diff > 100);
                assert_eq!(mid.as_ref().unwrap() == &image.rgba, set == 836);
            }
        }
        let on = draw(&mut r, &c, &scene, &assets, &format!("{label}_on"), false)?;
        let raised: Vec<_> = r
            .context()
            .surface_draws()
            .iter()
            .map(|d| d.batch)
            .collect();
        eprintln!("BATCH {label} {usual:?} {raised:?}");
        if set == 836 {
            assert!(raised.len() < usual.len() && raised.iter().all(|n| usual.contains(n)));
        } else {
            assert_eq!(usual, raised);
        }
        scene.set_visor(&assets, id, false, false)?;
        scene.step_ticks(&assets, 9)?;
        let back = draw(&mut r, &c, &scene, &assets, &format!("{label}_back"), false)?;
        assert_eq!(delta(&format!("{label}_back"), &off.rgba, &back.rgba), 0);
        assert!(off.rgba == back.rgba && off.hdr == back.hdr);
        scene.set_visor(&assets, id, true, true)?;
        let snap = draw(&mut r, &c, &scene, &assets, &format!("{label}_snap"), false)?;
        assert!(snap.rgba == on.rgba);
        let end = r.stats();
        assert_eq!(model, scene.entity(id).unwrap().model);
        assert_eq!(handle, r.instance_handle(&scene, id));
        assert_eq!(start.asset_cache_misses, end.asset_cache_misses);
        assert_eq!(start.uploaded_bytes, end.uploaded_bytes);
        eprintln!(
            "CACHE {label} {} {} {} {}",
            start.asset_cache_misses,
            end.asset_cache_misses,
            start.uploaded_bytes,
            end.uploaded_bytes
        );
        if set == 836 {
            assert!(parts > 0);
        }
        if set == 2 && variant == 147 {
            assert_eq!(joints_count, 3);
        }
        if set == 110 {
            let emission_on = draw(
                &mut r,
                &c,
                &scene,
                &assets,
                &format!("{label}_emit_on"),
                true,
            )?;
            scene.set_visor(&assets, id, false, true)?;
            let emission_off = draw(
                &mut r,
                &c,
                &scene,
                &assets,
                &format!("{label}_emit_off"),
                true,
            )?;
            scene
                .entity_mut(id)
                .unwrap()
                .optics
                .dynamic_emissive_multiplier = [0., 0., 0., 1.];
            let base = draw(&mut r, &c, &scene, &assets, &format!("{label}_base"), false)?;
            let mut energy = [0f64; 3];
            let mut dim = [0f64; 3];
            let mut count = 0;
            let mut other = 0;
            let mut alpha = 0;
            let mut non = 0;
            let mut max_error = 0f32;
            let mut max_base = 0f32;
            for i in 0..off.hdr.len() {
                let a = emission_off.hdr[i];
                let b = emission_on.hdr[i];
                let j = i * 4;
                if a[..3].iter().any(|v| *v > 0.) {
                    count += 1;
                    for k in 0..3 {
                        energy[k] += a[k] as f64;
                        dim[k] += b[k] as f64;
                        max_error = max_error.max((b[k] - a[k] * 0.09).abs());
                        let predicted = base.hdr[i][k] + (off.hdr[i][k] - base.hdr[i][k]) * 0.09;
                        max_base = max_base.max((on.hdr[i][k] - predicted).abs());
                    }
                } else if off.hdr[i][3] > 0. {
                    non += 1;
                    other += usize::from(off.rgba[j..j + 3] != on.rgba[j..j + 3]);
                }
                alpha += usize::from(off.rgba[j + 3] != on.rgba[j + 3]);
            }
            eprintln!(
                "ENERGY {label} {count} {non} {other} {alpha} {energy:?} {dim:?} ratio={}",
                dim.iter().sum::<f64>() / energy.iter().sum::<f64>()
            );
            let ratio = dim.iter().sum::<f64>() / energy.iter().sum::<f64>();
            assert!(count > 500 && non > 10000 && other == 0 && alpha == 0);
            assert!((ratio - 0.09).abs() < 0.0001);
            assert!(
                max_error < 0.0002 && max_base < 0.001,
                "{max_error} {max_base}"
            );
            eprintln!("ERRORS {label} {max_error} {max_base}");
            delta(&format!("{label}_base"), &base.rgba, &off.rgba);
        }
    }
    Ok(())
}

#[test]
fn visor_selector_and_slot_gates() -> Result<()> {
    let mut game = game()?;
    let c = Capture::new(1)?;
    let mut r = Renderer::new(
        c.ctx.device().clone(),
        c.ctx.queue().clone(),
        c.ctx.format(),
        Default::default(),
    )?;
    // Reuse the same emitting row and UV coverage under each character
    // package to test both paths of the final emissive selection.
    for package in ["character.shpk", "characterinc.shpk"] {
        let mut bundle = helmet(&mut game, 110, 1)?;
        for m in &mut bundle.model.materials {
            m.shader_package_name = Some(package.into());
        }
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let id = scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        let off = draw(&mut r, &c, &scene, &assets, "", true)?;
        scene.set_visor(&assets, id, true, true)?;
        let on = draw(&mut r, &c, &scene, &assets, "", true)?;
        let red = |img: &Image| img.hdr.iter().map(|p| f64::from(p[0])).sum::<f64>();
        let ratio = red(&on) / red(&off);
        eprintln!("PACKAGE {package} ratio={ratio}");
        assert!((ratio - 0.09).abs() < 0.0001);
    }
    for (head, selector) in [(true, 1), (true, 2), (true, 3), (false, 0)] {
        let mut bundle = helmet(&mut game, 110, 1)?;
        for m in &mut bundle.model.materials {
            m.dynamic_material_selector = selector;
        }
        if !head {
            for mesh in &mut bundle.model.meshes {
                mesh.path = mesh.path.replace("_met.mdl", "_top.mdl");
            }
        }
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        let id = scene.spawn(&mut assets, EntitySpec::default(), bundle)?;
        let off = draw(&mut r, &c, &scene, &assets, "", true)?;
        scene.set_visor(&assets, id, true, true)?;
        let on = draw(&mut r, &c, &scene, &assets, "", true)?;
        assert_eq!(scene.entity(id).unwrap().visor_state().unwrap().scalar, 0.3);
        assert!(off.hdr.iter().any(|p| p[0] > 0.1));
        assert!(off.hdr == on.hdr);
        eprintln!("GATE head={head} selector={selector} unchanged");
    }
    Ok(())
}

#[test]
fn visor_dressed_swap_and_pose() -> Result<()> {
    use crate::assets::{
        CharacterCustomize, DressedCharacterLoadRequest, loaders::DressedEquipmentPiece,
    };
    use crate::scene::actor::ActorAssets;
    let mut game = game()?;
    let mut actor = |set: u32, variant: u32| -> Result<ActorAssets> {
        let customize = CharacterCustomize {
            race: 1,
            gender: 0,
            tribe: 1,
            age: 1,
            head: 1,
            hair: 1,
            height: 50,
            ..Default::default()
        };
        let mut request = DressedCharacterLoadRequest::new(customize, "visor test");
        if set > 0 {
            request = request.with_equipment(vec![DressedEquipmentPiece {
                item_id: 10000 + set,
                item_name: format!("e{set:04}"),
                model_main: u64::from(set | (variant << 16)),
                model_sub: 0,
                equip_slot_category: 3,
                stain_ids: [0; 2],
            }]);
        }
        ActorAssets::load(&mut game, &request)
    };
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let mut spec = EntitySpec::default();
    spec.optics.visor_enabled = true;
    let id = scene.spawn(&mut assets, spec, actor(2, 147)?)?;
    let initial = scene.entity(id).unwrap();
    assert_eq!(
        initial.visor_state().unwrap().angles,
        [90f32.to_radians(), 75f32.to_radians(), 75f32.to_radians()]
    );
    let (path, sk) = initial
        .actor_partial_rigs()
        .find(|(_, s)| s.bone_index("j_ex_met_va").is_some())
        .unwrap();
    let (path, sk) = (path.to_owned(), sk.clone());
    let index = sk.bone_index("j_ex_met_va").unwrap();
    let mut trs = sk
        .rest_pose
        .iter()
        .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
        .collect::<Vec<_>>();
    let base =
        glam::Quat::from_array(sk.rest_pose[index].rotation) * glam::Quat::from_rotation_x(0.25);
    trs[index * 10 + 3..index * 10 + 7].copy_from_slice(&base.to_array());
    scene.set_actor_partial_locals(id, &path, &trs)?;
    let joint = vec![format!("\0{path}#{index}")];
    let matrices = |scene: &Scene| {
        scene
            .entity(id)
            .unwrap()
            .actor_joint_matrices(&joint)
            .unwrap()
    };
    let open = matrices(&scene);
    let c = Capture::new(1)?;
    let mut renderer = Renderer::new(
        c.ctx.device().clone(),
        c.ctx.queue().clone(),
        c.ctx.format(),
        Default::default(),
    )?;
    let mut portrait = |label: &str, scene: &Scene, assets: &Assets| -> Result<Vec<u8>> {
        let mut frame = RenderFrame {
            viewport: [SIDE; 2],
            options: preview(),
            ..Default::default()
        };
        frame.camera.zoom = 1.25;
        frame.camera.pan = [0., 0.8];
        frame.camera.yaw = 0.7;
        let target = c.target.create_view(&Default::default());
        renderer.render(&target, scene, assets, frame)?;
        let image = gpu::read_texture_rgba(renderer.context(), &c.target, SIDE, SIDE)?;
        save(label, &image)?;
        Ok(image)
    };
    let opened = portrait("actor_open", &scene, &assets)?;
    scene.set_visor(&assets, id, false, true)?;
    let closed = matrices(&scene);
    assert_ne!(open, closed);
    let shut = portrait("actor_closed", &scene, &assets)?;
    assert!(delta("actor_open", &shut, &opened) > 50);
    scene.set_visor(&assets, id, true, false)?;
    let clock = scene.clock().host_tick;
    scene.advance_visors(&assets, 0.07)?;
    assert!(
        scene
            .entity(id)
            .unwrap()
            .visor_state()
            .unwrap()
            .transitioning
    );
    scene.advance_visors(&assets, 0.07)?;
    assert_eq!(scene.clock().host_tick, clock);
    assert!(opened == portrait("actor_back", &scene, &assets)?);
    assert_eq!(matrices(&scene), open);
    scene.set_actor_partial_locals(id, &path, &trs)?;
    assert_eq!(matrices(&scene), open);
    scene.replace(&mut assets, id, actor(2, 147)?)?;
    assert_eq!(matrices(&scene), closed);
    scene.replace(&mut assets, id, actor(110, 1)?)?;
    let e = scene.entity(id).unwrap();
    assert!(!e.optics.visor_enabled);
    assert_eq!(e.visor_state().unwrap().scalar, 1.);
    scene.set_visor(&assets, id, true, true)?;
    assert_eq!(scene.entity(id).unwrap().visor_state().unwrap().scalar, 0.3);
    scene.replace(&mut assets, id, actor(0, 0)?)?;
    let e = scene.entity(id).unwrap();
    assert!(!e.optics.visor_enabled && e.visor_state().is_none());
    assert_eq!(e.optics.dynamic_emissive_multiplier, [1.; 4]);
    portrait("actor_unmounted", &scene, &assets)?;
    eprintln!("SWAP {path} joint={index} open={open:?} closed={closed:?}");
    Ok(())
}
