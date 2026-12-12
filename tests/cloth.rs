#![cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
use anyhow::{Context, Result, ensure};
use glam::{Mat4, Vec3};
use icexiv_renderer::assets::chara::assemble::CharacterCustomize;
use icexiv_renderer::assets::formats::phyb::{Phyb, Shape};
use icexiv_renderer::assets::loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece};
use icexiv_renderer::assets::storage::resource::{Resource, SqPackResource};
use icexiv_renderer::prelude::{Assets, EntitySpec, Renderer, Scene};
use icexiv_renderer::scene::actor::ActorAssets;
#[path = "support/viewport.rs"]
mod viewport;
use viewport::Viewport;
#[test]
fn gpu_cn_long_hair_and_dress_turn() -> Result<()> {
    if std::env::var("XIV_ALLOW_GPU_TESTS").as_deref() != Ok("1") {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| turn("dress"))?
        .join()
        .unwrap()
}

#[test]
fn gpu_cn_cape_tail_and_dynamic_capsules() -> Result<()> {
    if std::env::var("XIV_ALLOW_GPU_TESTS").as_deref() != Ok("1") {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(|| {
            turn("cape")?;
            turn("tail")
        })?
        .join()
        .unwrap()
}

struct Capture(SqPackResource);
impl Resource for Capture {
    fn exists(&mut self, path: &str) -> bool {
        self.0.exists(path)
    }
    fn read(&mut self, path: &str) -> icexiv_renderer::assets::storage::resource::Result<Vec<u8>> {
        let b = self.0.read(path)?;
        if let Some(root) = std::env::var_os("CLOTH_WEB_INPUT") {
            let file = std::path::PathBuf::from(root).join(path);
            std::fs::create_dir_all(file.parent().unwrap())?;
            std::fs::write(file, &b)?;
        }
        Ok(b)
    }
}
fn turn(sample: &str) -> Result<()> {
    let tail = sample == "tail";
    let cape = sample == "cape";
    let race = if tail { "0801" } else { "0201" };
    let dir = std::env::var("XIV_GAME_DIR")?;
    let mut game = Capture(SqPackResource::from_existing(&dir));
    let customize = CharacterCustomize {
        race: if tail { 4 } else { 1 },
        gender: 1,
        age: 1,
        height: 50,
        tribe: if tail { 7 } else { 1 },
        head: 1,
        hair: if sample == "dress" { 212 } else { 1 },
        ear_muscle_tail_size: 50,
        ..Default::default()
    };
    let req = DressedCharacterLoadRequest::new(customize, "actor").with_equipment(if tail {
        vec![]
    } else {
        vec![DressedEquipmentPiece {
            item_id: if cape { 0 } else { 7540 },
            item_name: sample.into(),
            model_main: if cape { 65536 + 622 } else { 65677 },
            model_sub: 0,
            equip_slot_category: 4,
            stain_ids: [0; 2],
        }]
    });
    let actor = ActorAssets::load(&mut game, &req)?;
    ensure!(
        actor.model.meshes.iter().any(|m| m.path.contains(if tail {
            "t0001_til"
        } else if cape {
            "e0622"
        } else {
            "e0141"
        })),
        "equipment absent"
    );
    let pap = game.read("chara/human/c0201/animation/a0001/bt_common/resident/idle.pap")?;
    let set =
        icexiv_renderer::assets::formats::havok::animation::load_animation_set_from_pap_bytes(
            &pap,
            &actor.skeleton,
        )?;
    let index = set
        .animations
        .iter()
        .position(|a| a.name == "cbnm_id0")
        .context("idle not decoded")?;
    let inst = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(inst.request_adapter(&Default::default()))?;
    eprintln!("{:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: icexiv_renderer::render::Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;

    const SIDE: u32 = 512;
    let size = wgpu::Extent3d {
        width: SIDE,
        height: SIDE,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        format,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let pixels = || -> Result<Vec<u8>> {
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
        buf.slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        device.poll(wgpu::PollType::Wait {
            submission_index: Some(idx),
            timeout: None,
        })?;
        rx.recv()??;
        Ok(buf.slice(..).get_mapped_range().to_vec())
    };
    let mut player = Viewport {
        renderer: Renderer::new(device.clone(), queue.clone(), format, Default::default())?,
        scene: Scene::new(),
        assets: Assets::new(),
        target: &view,
        size: [SIDE; 2],
    };
    let base = actor.skeleton.clone();
    let actor = player
        .scene
        .spawn(&mut player.assets, EntitySpec::default(), actor)?;
    let mut sheet = image::RgbaImage::new(SIDE * 4, SIDE * 2);
    let body = Phyb::parse(&game.read(&format!(
        "chara/human/c{race}/skeleton/base/b0001/phy_c{race}b0001.phyb"
    ))?)?;
    let top = if cape {
        Some(Phyb::parse(&game.read(
            "chara/human/c0201/skeleton/top/t0622/phy_c0201t0622.phyb",
        )?)?)
    } else {
        None
    };
    let mut clearance = f32::INFINITY;
    let mut checked = 0;
    let mut contacts = 0;
    let mut previous = Vec::new();
    let mut peak_step = 0f32;
    for pass in 0..2 {
        if pass == 1 {
            player.scene.set_actor_cloth(actor, Some(Vec3::ZERO))?;
        }
        for tick in 0..=48 {
            let t = tick as f32 / 60.;
            let pose =
                icexiv_renderer::assets::sample_animation_pose(&set, index, t * 1000., &base);
            player
                .scene
                .apply_actor_pose(&player.assets, actor, &pose)?;
            player
                .scene
                .set_transform(actor, Mat4::from_rotation_y(0.85 * (t * 6.).sin()))?;
            player.scene.step_ticks(&player.assets, 1)?;
            let entity = player.scene.entity(actor).unwrap();
            contacts += entity.cloth_contacts();
            if pass == 1 {
                // Reconstruct leg capsules independently from the PAP pose and
                // measure the final skinned skirt joints against active masks.
                let matrices = icexiv_renderer::assets::world_matrices(&base, &pose);
                let joint =
                    |name: &str| Mat4::from_cols_array(&matrices[base.bone_index(name).unwrap()]);
                let world = entity.world_transform;
                let capsules: Vec<_> = player
                    .scene
                    .actor_capsules()
                    .filter(|(id, _)| *id == actor)
                    .map(|(_, c)| c)
                    .collect();
                ensure!(!capsules.is_empty());
                let mut gap = f32::INFINITY;
                if let Some(top) = &top {
                    let c = &top.colliders[0];
                    let Shape::Capsule {
                        end_bone,
                        end_offset,
                    } = &c.shape
                    else {
                        anyhow::bail!("cloak capsule")
                    };
                    let start = (world * joint(&c.bone)).transform_point3(c.offset);
                    let end = (world * joint(end_bone)).transform_point3(*end_offset);
                    let cap = capsules
                        .iter()
                        .find(|cap| {
                            cap.start.distance(start) < 1e-4
                                && cap.end.distance(end) < 1e-4
                                && (cap.radius - c.radius).abs() < 1e-5
                        })
                        .context("world cloak capsule")?;
                    let (path, part) = entity
                        .actor_partial_rigs()
                        .find(|(p, _)| p.contains("/top/"))
                        .context("cape")?;
                    let rest = |sk: &icexiv_renderer::assets::ModelSkeleton| {
                        icexiv_renderer::assets::world_matrices(
                            sk,
                            &icexiv_renderer::assets::SkeletonPose::rest_pose(sk),
                        )
                    };
                    let bind = rest(part);
                    let base_bind = rest(&base);
                    for chain in &top.simulators[0].chains {
                        let node = &chain.nodes[1];
                        ensure!(node.mask & 1 != 0);
                        let i = part.bone_index(&node.bone).context("cape node")?;
                        let mut parent = i;
                        while base.bone_index(&part.bone_names[parent]).is_none() {
                            parent = usize::try_from(part.parent_indices[parent])?;
                        }
                        let anchor = &part.bone_names[parent];
                        let skin = joint(anchor)
                            * Mat4::from_cols_array(&base_bind[base.bone_index(anchor).unwrap()])
                                .inverse();
                        let p = (world
                            * entity.cloth_correction(Some(path), i).unwrap()
                            * skin
                            * Mat4::from_cols_array(&bind[i]))
                        .w_axis
                        .truncate();
                        gap = gap.min(cap.clearance(p) - node.radius);
                    }
                    ensure!(gap >= -1e-4, "cape penetration {gap}");
                } else if tail {
                    for name in ["n_sippo_c", "n_sippo_d", "n_sippo_e"] {
                        let i = base.bone_index(name).context("tail node")?;
                        let p = (world * entity.cloth_correction(None, i).unwrap() * joint(name))
                            .w_axis
                            .truncate();
                        for cap in &capsules {
                            gap = gap.min(cap.clearance(p));
                        }
                    }
                }
                if tick % 12 == 0 {
                    eprintln!("{sample} tick {tick} gap {gap}");
                }
                for sim in body.simulators.iter().filter(|s| s.group == 2) {
                    for chain in &sim.chains {
                        for node in chain.nodes.iter().skip(1).filter(|p| !p.bone.is_empty()) {
                            let index = base.bone_index(&node.bone).context("skirt joint")?;
                            let p = entity
                                .cloth_correction(None, index)
                                .unwrap()
                                .transform_point3(joint(&node.bone).w_axis.truncate());
                            for (bit, filter) in sim.filters.iter().enumerate() {
                                if node.mask & (1 << bit) == 0 {
                                    continue;
                                }
                                let c = body
                                    .colliders
                                    .iter()
                                    .find(|c| c.name == filter.name)
                                    .context("leg collider")?;
                                let Shape::Capsule {
                                    end_bone,
                                    end_offset,
                                } = &c.shape
                                else {
                                    continue;
                                };
                                let start = joint(&c.bone).transform_point3(c.offset);
                                let axis = joint(end_bone).transform_point3(*end_offset) - start;
                                let nearest = start
                                    + axis
                                        * ((p - start).dot(axis) / axis.length_squared())
                                            .clamp(0., 1.);
                                clearance =
                                    clearance.min(p.distance(nearest) - node.radius - c.radius);
                                checked += 1;
                            }
                        }
                    }
                }
                let mut rotations = Vec::new();
                for (path, sk) in std::iter::once((None, &base))
                    .chain(entity.actor_partial_rigs().map(|(p, sk)| (Some(p), sk)))
                {
                    for i in 0..sk.bone_count() {
                        let m = entity
                            .cloth_correction(path, i)
                            .context("missing skin correction")?;
                        ensure!(m.is_finite());
                        rotations.push(m.to_scale_rotation_translation().1);
                    }
                }
                for (a, &b) in rotations.iter().zip(&previous) {
                    peak_step = peak_step.max(a.angle_between(b).to_degrees());
                }
                previous = rotations;
            }
            if tick == 0 || tick % 12 != 0 {
                continue;
            }
            if pass == 1 {
                let angle = |path, i| {
                    entity
                        .cloth_correction(path, i)
                        .unwrap()
                        .to_scale_rotation_translation()
                        .1
                        .angle_between(glam::Quat::IDENTITY)
                        .to_degrees()
                };
                let skirt = base
                    .bone_names
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| n.starts_with("j_sk_"))
                    .map(|(i, _)| angle(None, i))
                    .fold(0., f32::max);
                let swing = if tail {
                    base.bone_names
                        .iter()
                        .enumerate()
                        .filter(|(_, n)| n.starts_with("n_sippo"))
                        .map(|(i, _)| angle(None, i))
                        .fold(0., f32::max)
                } else {
                    let (path, part) = entity
                        .actor_partial_rigs()
                        .find(|(p, _)| p.contains(if cape { "/top/" } else { "/hair/" }))
                        .context("missing partial")?;
                    eprintln!("{path}");
                    (0..part.bone_count())
                        .map(|i| angle(Some(path), i))
                        .fold(0., f32::max)
                };
                eprintln!("{sample} tick {tick} skirt={skirt} swing={swing} contacts={contacts}");
                ensure!(skirt > 0.1 && swing > 0.1 && skirt < 100. && swing < 100.);
            }
            player.draw(2.8, 0., 3.2, 0., false)?;
            let frame = image::RgbaImage::from_raw(SIDE, SIDE, pixels()?).unwrap();
            let x = (tick / 12 - 1) * SIDE;
            if pass == 1 {
                let changed = frame
                    .enumerate_pixels()
                    .filter(|(i, j, p)| p.0[..3] != sheet.get_pixel(x + i, *j).0[..3])
                    .count();
                eprintln!("{sample} pixels {changed}");
                ensure!(changed > 200);
            }
            image::imageops::replace(&mut sheet, &frame, x.into(), (pass * SIDE).into());
        }
    }
    if sample != "dress" {
        if let Ok(dir) = std::env::var("CLOTH_DIR") {
            sheet.save(format!("{dir}/{sample}.png"))?;
        }
    } else if let Ok(out) = std::env::var("CLOTH_OUT") {
        sheet.save(out)?;
    }
    eprintln!("leg checks {checked} clearance {clearance}");
    ensure!(checked > 100 && clearance >= -1e-4);
    eprintln!("max step {peak_step} degrees");
    ensure!(contacts > 0 && peak_step < 30.);
    player.scene.set_actor_cloth(actor, None)?;
    ensure!(player.scene.actor_capsules().next().is_none());
    player.draw(2.8, 0., 3.2, 0., false)?;
    let restored = image::RgbaImage::from_raw(SIDE, SIDE, pixels()?).unwrap();
    ensure!(restored == image::imageops::crop_imm(&sheet, SIDE * 3, 0, SIDE, SIDE).to_image());
    player.scene.set_actor_cloth(actor, Some(Vec3::ZERO))?;
    // Exercise the face uniform and default screen diffusion with live cloth.
    player
        .scene
        .set_actor_wrinkle_weights(actor, Some([[0.8, 0.2]; 6]))?;
    player.scene.step_ticks(&player.assets, 1)?;
    player.draw(0., 0., 2., 0., false)?;
    player.scene.set_actor_wrinkle_weights(actor, None)?;
    player.scene.advance(&player.assets, 1e9)?;
    ensure!(
        player
            .scene
            .entity(actor)
            .unwrap()
            .cloth_correction(None, 0)
            .unwrap()
            .is_finite()
    );
    Ok(())
}
