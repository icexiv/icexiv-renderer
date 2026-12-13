use super::*;
use crate::assets::furniture::{FurnitureModelKind, collision::load_collision, furniture_sgb_path};
use glam::{Mat4, Vec3};

fn install(game: &mut SqPackResource, scene: &mut Fixture, bytes: &[u8], point: i16) -> Result<()> {
    let host = BindTarget {
        origin: 1,
        kind: 0,
        id: point,
    };
    let event = Event {
        chain: vec![Link {
            tmb: "contact".into(),
            actor: 0,
            track: 0,
            command: 1,
            actor_start: 0,
            track_start: 0,
            start: 0,
            duration: 180,
            ability_delay: 0,
            conditions: None,
        }],
        targets: [host; 2],
        avfx: "vfx/test/eff/contact.avfx".into(),
        color: [1.; 4],
        visibility: 0,
        scale: [1.; 3],
        position: [0.; 3],
        rotation_radians: [0.; 3],
    };
    let preview = serde_json::from_value(
        json!({"units_per_second":30,"enabled_tracks":[["contact",0]],"bindings":[{"target":{"origin":1,"kind":0,"id":point},"position":[0,0,0]}]}),
    )?;
    let (player, assets) = ActionPlayer::load(vec![event], preview, |p| {
        if p.ends_with("contact.avfx") {
            Ok(bytes.to_vec())
        } else {
            Ok(game.read(p)?)
        }
    })?;
    scene.scene.play_action(scene.owner(), player, assets)?;
    if point >= 0 {
        scene
            .scene
            .bind_action_endpoint(scene.owner(), host, scene.owner(), None)?;
    }
    scene.scene.reset();
    Ok(())
}

const SIDE: u32 = 256;
fn draw(f: &mut Fixture, tex: &wgpu::Texture, dt: f64) -> Result<Vec<u8>> {
    f.renderer.step_and_render(
        &tex.create_view(&Default::default()),
        &mut f.scene,
        &f.assets,
        RenderFrame {
            viewport: [SIDE; 2],
            camera: Camera {
                yaw: 0.,
                pitch: 0.2,
                zoom: 2.5,
                ..Default::default()
            },
            ..Default::default()
        },
        dt,
    )?;
    Ok(test_support::read_texture_rgba(
        &f.renderer.context,
        tex,
        SIDE,
        SIDE,
    )?)
}

fn compare(label: &str, tick: usize, before: &[u8], after: &[u8]) -> Result<()> {
    let changed = before
        .chunks_exact(4)
        .zip(after.chunks_exact(4))
        .filter(|(a, b)| a[..3] != b[..3])
        .count();
    eprintln!("{label} frame {tick} RGB {changed}");
    ensure!(
        changed
            >= if label == "eid" || label == "retire" {
                1000
            } else {
                30
            }
    );
    if let Some(dir) = std::env::var_os("XIV_AVFX_CAPTURE") {
        let delta: Vec<u8> = before
            .iter()
            .zip(after)
            .enumerate()
            .map(|(i, (a, b))| {
                if i % 4 == 3 {
                    255
                } else {
                    a.abs_diff(*b).saturating_mul(8)
                }
            })
            .collect();
        for (side, img) in [("a", before), ("b", after), ("diff", &delta[..])] {
            image::save_buffer(
                Path::new(&dir).join(format!("{label}-{tick}-{side}.png")),
                img,
                SIDE,
                SIDE,
                image::ColorType::Rgba8,
            )?;
        }
    }
    Ok(())
}

fn fixture() -> Result<(Fixture, wgpu::Texture, SqPackResource, File)> {
    let dir = std::path::PathBuf::from(std::env::var("XIV_GAME_DIR")?);
    let mut game = SqPackResource::from_existing(&dir);
    let dat = File::open(dir.join("sqpack/ffxiv/080000.win32.dat0"))?;
    let (mut f, _) = scene_target()?;
    let tex = test_support::create_target_texture(
        &f.renderer.device,
        SIDE,
        SIDE,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    character(&mut game, &mut f, 1, 1)?;
    Ok((f, tex, game, dat))
}

#[test]
fn gpu_cn_pcb_and_moving_capsule_particle_contacts() -> Result<()> {
    let (mut f, tex, mut game, mut dat) = fixture()?;
    character(&mut game, &mut f, 1, 1)?;
    let id = f.owner();
    let other = f.scene.entities()[1].id;
    f.scene
        .set_transform(id, Mat4::from_translation(Vec3::new(-0.5, 0., 0.)))?;
    let mesh = load_collision(
        &mut game,
        &furniture_sgb_path(FurnitureModelKind::Indoor, 26),
        &mut vec![],
    )
    .context("missing furniture 26 PCB")?;
    let retire = read_entry(Platform::Win32, &mut dat, 862965376)?;
    ensure!(AvfxFile::parse(&retire)?.particles[1].collision_type == 0);
    let sphere = read_entry(Platform::Win32, &mut dat, 76016512)?;
    // No Coll=1 in this client. Only the sixth particle's Coll changes.
    let mut reflect = sphere.clone();
    let k = reflect
        .windows(4)
        .enumerate()
        .filter(|(_, w)| *w == b"lloC")
        .nth(5)
        .context("missing Coll")?
        .0;
    ensure!(AvfxFile::parse(&sphere)?.particles[5].collision_type == -1);
    reflect[k + 8..k + 12].copy_from_slice(&1i32.to_le_bytes());
    ensure!(AvfxFile::parse(&reflect)?.particles[5].collision_type == 1);
    for label in ["retire", "pcb", "capsule"] {
        let actor = label == "capsule";
        let original = label == "retire";
        let mut baseline = vec![];
        let mut path = vec![];
        for enabled in [false, true] {
            f.scene
                .set_actor_cloth(other, actor.then_some(Vec3::ZERO))?;
            let matrix = if original {
                Mat4::from_translation(Vec3::new(0.5, 1.27, 0.))
                    * Mat4::from_rotation_x(std::f32::consts::PI)
            } else {
                Mat4::from_translation(Vec3::new(0.5, 0.13, 0.244))
                    * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
            };
            let triangles = (!actor && (!original || enabled)).then(|| {
                crate::assets::furniture::collision::transform_faces(&mesh, matrix)
                    .collect::<Vec<_>>()
                    .into()
            });
            f.scene.set_collision(id, triangles)?;
            install(
                &mut game,
                &mut f,
                if original {
                    &retire
                } else if enabled {
                    &reflect
                } else {
                    &sphere
                },
                -1,
            )?;
            let end = if original { 7 } else { 20 };
            let before_hit = if original { 5 } else { 17 };
            let mut previous = None;
            let mut initial_leg = None;
            for tick in 0..=end {
                let offset = if original {
                    Vec3::new(0.095 + tick as f32 * 0.001, 0., 0.)
                } else {
                    Vec3::new(0.075 + tick as f32 * 0.001, 0., 0.255)
                };
                f.scene
                    .set_transform(other, Mat4::from_translation(offset))?;
                let image = draw(&mut f, &tex, if original { 1. / 60. } else { 1. / 30. })?;
                if actor {
                    let leg = f
                        .scene
                        .actor_capsules()
                        .find(|(actor_id, _)| *actor_id == other)
                        .unwrap()
                        .1;
                    let start = *initial_leg.get_or_insert(leg.start);
                    if tick == 18 {
                        ensure!((leg.start.x - start.x - 0.018).abs() < 1e-5);
                    }
                }
                let qs = f.scene.action(id).unwrap().sample().0;
                let position = qs
                    .iter()
                    .find(|q| q.particle_index == if original { 1 } else { 5 })
                    .map(|q| q.position);
                if !enabled {
                    baseline.push(image);
                    path.push(position);
                    continue;
                }
                if tick == before_hit {
                    ensure!(image == baseline[tick]);
                }
                if !original && tick == 18 {
                    let hit = f
                        .scene
                        .ground_hit(path[17].unwrap(), path[18].unwrap())
                        .context("missing swept contact")?;
                    eprintln!("{label} {hit:?}");
                    ensure!(hit.normal[2] < -0.95);
                    if actor {
                        ensure!(
                            f.scene
                                .actor_capsules()
                                .any(|(actor_id, c)| actor_id == other
                                    && c.clearance(hit.position.into()).abs() < 1e-5)
                        );
                    } else {
                        ensure!((hit.position[2] - 0.2184624).abs() < 1e-5);
                    }
                }
                if tick >= end - 1 {
                    eprintln!("{label} {tick} {:?} -> {position:?}", path[tick]);
                    if original {
                        ensure!(position.is_none() && path[tick].is_some());
                    } else {
                        ensure!(
                            position.unwrap()[2] < previous.unwrap()
                                && path[tick].unwrap()[2] > path[tick - 1].unwrap()[2]
                        );
                    }
                    compare(label, tick, &baseline[tick], &image)?;
                }
                previous = position.map(|p| p[2]);
            }
        }
    }
    Ok(())
}

#[test]
fn gpu_cn_eid_hand_binders_follow_affine_bones() -> Result<()> {
    let (mut f, tex, mut game, mut dat) = fixture()?;
    let bytes = read_entry(Platform::Win32, &mut dat, 862965376)?;
    let points = crate::scene::eid::points(
        &game.read("chara/human/c0101/skeleton/base/b0001/eid_c0101b0001.eid")?,
    )?;
    let id = f.owner();
    let world = Mat4::from_rotation_y(0.2) * Mat4::from_scale(Vec3::new(1.1, 0.9, 1.));
    f.scene.set_transform(id, world)?;
    let mut baseline = vec![];
    for point in [32, 33] {
        install(&mut game, &mut f, &bytes, point)?;
        for tick in 0..2 {
            let image = draw(&mut f, &tex, 1. / 60.)?;
            let entity = f.scene.entity(id).unwrap();
            let sk = f.assets.skeleton(entity.skeleton.unwrap())?;
            let bones = crate::assets::world_matrices(sk, entity.pose.as_ref().unwrap());
            let p = points.iter().find(|p| p.id == point as u32).unwrap();
            let bone = sk.bone_index(p.parent_bone.as_deref().unwrap()).unwrap();
            let [x, y, z] = p.rotate;
            let expected = world
                * Mat4::from_cols_array(&bones[bone])
                * Mat4::from_translation(p.translate.into())
                * Mat4::from_rotation_z(z)
                * Mat4::from_rotation_y(y)
                * Mat4::from_rotation_x(x);
            let target = entity
                .bind_elements(&f.assets)?
                .into_iter()
                .find(|t| t.id == p.id)
                .unwrap()
                .matrix;
            for (a, b) in
                target
                    .basis
                    .into_iter()
                    .zip([expected.x_axis, expected.y_axis, expected.z_axis])
            {
                ensure!(Vec3::from(a).distance(b.truncate()) < 1e-5);
            }
            let qs = f.scene.action(id).unwrap().sample().0;
            let origin = expected.w_axis.truncate();
            ensure!(Vec3::from(target.position).distance(origin) < 1e-5);
            if tick == 0 {
                eprintln!("eid {point} {origin:?} {:?}", qs[0].position);
                ensure!(Vec3::from(qs[0].position).distance(origin) < 1e-5);
            }
            if point == 32 {
                baseline.push(image);
            } else {
                compare("eid", tick, &baseline[tick], &image)?;
            }
        }
    }
    Ok(())
}
