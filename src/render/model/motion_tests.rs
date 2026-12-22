use super::*;
use crate::render::CombatStatusOverride::*;
use glam::{Mat4, Vec3};

fn motion(c: &Capture) -> Result<Vec<[f32; 2]>> {
    let (t, _) = c.ctx.motion_textures().unwrap();
    let bytes = gpu::read_texture_rgba(&c.ctx, t, SIDE, SIDE)?;
    Ok(bytes
        .chunks_exact(4)
        .map(|b| {
            let read = |i| half::f16::from_le_bytes([b[i], b[i + 1]]).to_f32();
            [read(0), read(2)]
        })
        .collect())
}

fn options() -> ModelRenderOptions {
    ModelRenderOptions {
        bloom: false,
        ao_mode: AoMode::Gtao,
        ao_temporal: true,
        ..Default::default()
    }
}

#[test]
fn motion_cuts_and_independent_ao_history() -> Result<()> {
    let mut c = Capture::new(4)?;
    let gear = mesh(
        &mut game()?,
        "chara/equipment/e0840/model/c1101e0840_top.mdl",
    )?;
    let mut model = c.ctx.create_model(&gear, Default::default());
    let cam = [0., 0., 2., 0.];
    let mut o = options();
    let check = |c: &mut Capture, model: &ModelInstance, yaw, o, stationary| -> Result<_> {
        let rgba = c.draw(model, [yaw, 0., 2., 0.], o)?;
        let v = motion(c)?;
        let moving = v.iter().filter(|p| **p != [0.; 2]).count();
        eprintln!("motion yaw={yaw} nonzero={moving}");
        assert_eq!(moving == 0, stationary);
        assert!(v.iter().flatten().all(|x| x.is_finite()));
        Ok(rgba)
    };
    check(&mut c, &model, 0., o, true)?;
    check(&mut c, &model, 0., o, true)?;
    assert_eq!(c.ctx.frame_ledger().effective_samples, 1);
    assert!(
        !c.ctx
            .frame_ledger()
            .targets
            .iter()
            .any(|t| t.name == "TAA history")
    );
    check(&mut c, &model, 0.03, o, false)?;
    let (center, radius) = model.bounds_sphere();
    let vp = |yaw| {
        Mat4::from_cols_array_2d(
            &camera_uniform(center, radius, [SIDE; 2], yaw, 0., 2., [0.; 2], o).view_proj,
        )
    };
    let reprojection = vp(0.) * vp(0.03).inverse();
    let depth = gpu::read_texture_rgba(&c.ctx, c.ctx.motion_textures().unwrap().1, SIDE, SIDE)?;
    let mut max_error = 0f32;
    for (i, (z, v)) in depth.chunks_exact(4).zip(motion(&c)?).enumerate() {
        let z = f32::from_le_bytes(z.try_into()?);
        if z == 1. {
            assert_eq!(v, [0.; 2]);
            continue;
        }
        let x = (i as u32 % SIDE) as f32 + 0.5;
        let y = (i as u32 / SIDE) as f32 + 0.5;
        let p = Vec3::new(2. * x / SIDE as f32 - 1., 1. - 2. * y / SIDE as f32, z);
        let d = reprojection.project_point3(p) - p;
        max_error = max_error
            .max((0.5 * d.x - v[0]).abs())
            .max((-0.5 * d.y - v[1]).abs());
    }
    eprintln!("rotation max error {} pixels", max_error * SIDE as f32);
    assert!(max_error * (SIDE as f32) < 0.1);
    check(&mut c, &model, 1., o, true)?;
    o.history_cut = true;
    let cut = check(&mut c, &model, 0.95, o, true)?;
    let single = c.draw(
        &model,
        [0.95, 0., 2., 0.],
        ModelRenderOptions {
            ao_temporal: false,
            quality_tier: QualityTier::Medium,
            ..o
        },
    )?;
    assert_eq!(single.len(), cut.len());
    assert!(c.ctx.motion_textures().is_none());
    o.history_cut = false;
    assert!(check(&mut c, &model, 0.95, o, true)? == cut);
    o.taa_enabled = true;
    check(&mut c, &model, 0.91, o, true)?;
    check(&mut c, &model, 0.91, o, true)?;
    model.set_world(
        &c.ctx,
        &Mat4::from_translation(Vec3::X * 0.03).to_cols_array(),
    );
    check(&mut c, &model, 0.91, o, false)?;
    model.optics.combat_status = Some(Frozen { strength: 0.8 });
    check(&mut c, &model, 0.9, o, true)?;
    o.lod_override = Some(0);
    check(&mut c, &model, 0.88, o, true)?;
    let resized = gpu::create_target_texture(c.ctx.device(), 257, 193, c.ctx.format());
    c.ctx.render_frame(
        &[&model],
        &resized.create_view(&Default::default()),
        None,
        [257, 193],
        0.87,
        0.,
        2.,
        [0.; 2],
        o,
        &[],
        &[],
        &[],
    )?;
    let (speed, _) = c.ctx.motion_textures().unwrap();
    let bytes = gpu::read_texture_rgba(&c.ctx, speed, 257, 193)?;
    assert!(bytes.iter().all(|v| *v == 0));
    check(&mut c, &model, 0.87, o, true)?;
    o.output_color_mode = OutputColorMode::GameSqrtUnorm;
    check(&mut c, &model, 0.86, o, true)?;
    o.quality_tier = QualityTier::Medium;
    check(&mut c, &model, 0.84, o, true)?;
    let fresh = c.ctx.create_model(&gear, Default::default());
    check(&mut c, &fresh, 0.82, o, true)?;
    c.ctx.reset_temporal_history();
    check(&mut c, &fresh, 0.80, o, true)?;
    c.draw(
        &model,
        cam,
        ModelRenderOptions {
            quality_tier: QualityTier::Low,
            ..o
        },
    )?;
    assert!(c.ctx.motion_textures().is_none());
    assert!(
        !c.ctx
            .frame_ledger()
            .targets
            .iter()
            .any(|t| t.name.contains("history"))
    );
    Ok(())
}

struct Dance {
    scene: crate::scene::Scene,
    assets: crate::assets::Assets,
    id: crate::scene::InstanceId,
    clip: crate::animation::PapPose,
}
impl Dance {
    fn new(actor: crate::scene::actor::ActorAssets) -> Result<Self> {
        let mut g = game()?;
        let sk = g.read("chara/human/c1101/skeleton/base/b0001/skl_c1101b0001.sklb")?;
        let pap = g.read("chara/human/c1101/animation/a0001/bt_common/emote/dance01_loop.pap")?;
        let clip = crate::animation::PapPose::new(&sk, pap, 0)?;
        let mut scene = crate::scene::Scene::new();
        let mut assets = crate::assets::Assets::new();
        let id = scene.spawn(&mut assets, crate::scene::EntitySpec::default(), actor)?;
        Ok(Self {
            scene,
            assets,
            id,
            clip,
        })
    }
}
fn pose(c: &Capture, m: &mut ModelInstance, p: &mut Dance, t: f64) -> Result<()> {
    p.clip.sample(t)?;
    let sk = p
        .assets
        .skeleton(p.scene.entity(p.id).unwrap().skeleton.unwrap())?;
    let rest = sk
        .rest_pose
        .iter()
        .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale))
        .collect::<Vec<_>>();
    let locals = p
        .clip
        .retargeted_local_pose(sk.bone_names.iter().map(String::as_bytes), &rest)?;
    p.scene.set_actor_locals(&p.assets, p.id, &locals)?;
    let matrices = p
        .scene
        .entity(p.id)
        .unwrap()
        .actor_joint_matrices(m.joint_names())
        .unwrap();
    m.update_joint_matrices(&c.ctx, &matrices);
    Ok(())
}

#[test]
fn pap_motion_and_stealth_coverage() -> Result<()> {
    let a = super::instance_optics_tests::dressed_actor()?;
    let mut c = Capture::new(1)?;
    let mut model =
        c.ctx
            .create_model_with_skeleton(&a.model, a.options.clone(), Some(&a.skeleton));
    let mut p = Dance::new(a)?;
    let o = ModelRenderOptions {
        taa_enabled: true,
        shadows_enabled: true,
        ..options()
    };
    for (t, moving) in [(0., false), (0., false), (0.08, true), (0.08, false)] {
        pose(&c, &mut model, &mut p, t)?;
        c.draw(&model, [0., 0., 2.1, 0.], o)?;
        let v = motion(&c)?;
        let count = v.iter().filter(|v| **v != [0.; 2]).count();
        eprintln!("dance {t} nonzero {count}");
        assert_eq!(count > 0, moving);
    }
    model.optics.combat_status = Some(Stealth { strength: 1. });
    c.draw(&model, [0., 0., 2.1, 0.], o)?;
    assert_eq!(c.ctx.caster_coverage()?, [0, 0]);
    let depth = gpu::read_texture_rgba(&c.ctx, c.ctx.motion_textures().unwrap().1, SIDE, SIDE)?;
    assert!(depth.chunks_exact(4).all(|b| b == 1f32.to_le_bytes()));
    Ok(())
}

#[test]
fn independent_combat_previews_on_a_shared_asset() -> Result<()> {
    let a = super::scattering_tests::fur_actor()?;
    let mut c = Capture::new(4)?;
    let mut left = c.ctx.create_model(&a.model, a.options);
    let mut right = ModelInstance::from_asset(&c.ctx, left.shared_asset().clone(), None);
    let radius = left.bounds_sphere().1;
    for (m, x) in [(&mut left, -1.), (&mut right, 1.)] {
        m.set_world(
            &c.ctx,
            &Mat4::from_translation(Vec3::X * x * radius).to_cols_array(),
        );
    }
    let cam = [0., 0., 5.5, 0.];
    let o = ModelRenderOptions {
        bloom: false,
        ..Default::default()
    };
    let baseline = c.draw_models(&[&left, &right], cam, o)?;
    for status in [
        HitFlash {
            strength: 0.4,
            color: [1., 0.8, 0.6],
        },
        Frozen { strength: 1. },
        Petrified { strength: 1. },
        Stealth { strength: 0.5 },
        Metallize { strength: 1. },
    ] {
        right.optics.combat_status = Some(status);
        let rgba = c.draw_models(&[&left, &right], cam, o)?;
        assert!(baseline != rgba, "{status:?}");
        assert!(
            rgba.chunks_exact(SIDE as usize * 4)
                .zip(baseline.chunks_exact(SIDE as usize * 4))
                .all(|(a, b)| a[..SIDE as usize * 2] == b[..SIDE as usize * 2])
        );
        assert!(c.ctx.motion_textures().is_none());
        assert_eq!(c.ctx.frame_ledger().effective_samples, 4);
    }
    right.optics.combat_status = None;
    assert!(baseline == c.draw_models(&[&left, &right], cam, o)?);
    Ok(())
}
