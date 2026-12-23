use super::instance_optics_tests::{delta, save};
use super::*;

pub(super) fn fur_actor() -> Result<crate::scene::actor::ActorAssets> {
    use crate::assets::{
        chara::assemble::CharacterCustomize,
        loaders::{DressedCharacterLoadRequest, DressedEquipmentPiece},
    };
    use crate::scene::actor::ActorAssets;
    let customize = CharacterCustomize {
        race: 1,
        gender: 1,
        tribe: 1,
        age: 1,
        head: 1,
        hair: 2,
        height: 50,
        ..Default::default()
    };
    let top = DressedEquipmentPiece {
        item_id: 0,
        item_name: "e0840".into(),
        model_main: 65536 + 840,
        model_sub: 0,
        equip_slot_category: 4,
        stain_ids: [0; 2],
    };
    let actor = ActorAssets::load(
        &mut game()?,
        &DressedCharacterLoadRequest::new(customize, "fur and skin").with_equipment(vec![top]),
    )?;
    Ok(actor)
}

#[test]
fn retail_scattering_masks_and_residency() -> Result<()> {
    let mut g = game()?;
    for samples in [1, 4] {
        let mut c = Capture::new(samples)?;
        for (name, path, variant) in [
            ("mixed", "chara/equipment/e0840/model/c0201e0840_top.mdl", 1),
            ("hat", "chara/equipment/e6197/model/c0101e6197_met.mdl", 1),
            (
                "seal",
                "chara/monster/m8462/obj/body/b0001/model/m8462b0001.mdl",
                1,
            ),
            (
                "bear",
                "chara/monster/m0176/obj/body/b0001/model/m0176b0001.mdl",
                2,
            ),
            ("dress", "chara/equipment/e6226/model/c0101e6226_top.mdl", 1),
            ("hood", "chara/equipment/e0919/model/c0101e0919_met.mdl", 1),
            ("legacy", "", 2),
        ] {
            let spec = if name == "legacy" {
                StandaloneSpec::Equipment {
                    model_main: "131744".into(),
                    model_sub: None,
                    equip_slot_category: 4,
                    race_id: 101,
                    stain_ids: [0; 2],
                    item_id: 30690,
                }
            } else {
                StandaloneSpec::Mesh {
                    model: path.into(),
                    materials: Default::default(),
                    variant,
                    sklb: None,
                }
            };
            let bundle = spec.load(&mut g, None)?;
            for m in &bundle.model.materials {
                eprintln!(
                    "MATERIAL {name} {:?} {:?} {:?} {:?} {:?}",
                    m.path,
                    m.shader_package_name,
                    m.alpha_mode,
                    m.index_texture,
                    m.active_color_table()
                        .map(|rows| rows.iter().map(|r| r.shader_index).collect::<Vec<_>>())
                );
            }
            let mut model = c.ctx.create_model(&bundle.model, bundle.options);
            let cam = if name == "legacy" {
                [0.35, 0.08, 1.95, 0.02]
            } else {
                [0.35, 0.12, 2.45, 0.]
            };
            ablation(&mut c, &mut model, cam, name, samples)?;
            if name == "mixed" && samples == 4 {
                ledger(&mut c, &model)?;
            }
        }
        let mut actor = fur_actor()?;
        for m in &actor.model.materials {
            eprintln!(
                "ACTOR {:?} {:?} {:?}",
                m.path, m.shader_package_name, m.alpha_mode
            );
        }
        let mut model = c.ctx.create_model(&actor.model, actor.options.clone());
        let cam = [0.32, 0.08, 3.05, 0.];
        ablation(&mut c, &mut model, cam, "actor", samples)?;
        // Hold the pose and framing fixed. Exclude only the blended hair draw
        // to measure occlusion over the skin and coat guides.
        let options = ModelRenderOptions {
            bloom: false,
            background_color: Some([0.; 4]),
            ..Default::default()
        };
        let dressed = c.draw(&model, cam, options)?;
        for mesh in &mut actor.model.meshes {
            if actor.model.materials[mesh.material_slot]
                .shader_package_name
                .as_deref()
                == Some("hair.shpk")
            {
                mesh.indices.clear();
            }
        }
        let bare = c.ctx.create_model(&actor.model, actor.options);
        let uncovered = c.draw(&bare, cam, options)?;
        save(&format!("actor-{samples}-no-hair"), &uncovered)?;
        assert!(delta("hair occlusion", &dressed, &uncovered) > 0);
    }
    Ok(())
}

fn ledger(c: &mut Capture, m: &ModelInstance) -> Result<()> {
    let target = gpu::create_target_texture(c.ctx.device(), 1920, 1080, c.ctx.format())
        .create_view(&Default::default());
    for (tier, limit) in [
        (QualityTier::High, 1 << 30),
        (QualityTier::Auto, 256 << 20),
        (QualityTier::Low, 256 << 20),
    ] {
        let options = ModelRenderOptions {
            quality_tier: tier,
            offscreen_budget_bytes: limit,
            ..Default::default()
        };
        c.ctx.render_frame(
            &[m],
            &target,
            None,
            [1920, 1080],
            0.35,
            0.12,
            2.45,
            [0.; 2],
            options,
            &[],
            &[],
            &[],
        )?;
        let l = c.ctx.frame_ledger();
        let scatter_bytes: u64 = l
            .targets
            .iter()
            .filter(|t| {
                matches!(
                    t.name,
                    "scatter light and depth"
                        | "scatter guide"
                        | "fur scene snapshot"
                        | "horizontal diffusion"
                )
            })
            .map(|t| t.bytes)
            .sum();
        let bytes_per_pixel = match tier {
            QualityTier::High => 96,
            QualityTier::Auto => 32,
            _ => 0,
        };
        assert_eq!(scatter_bytes, bytes_per_pixel * 1920 * 1080);
        if let Some(dir) = std::env::var_os("XIV_OPTICS_IMAGES") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("ledger-{tier:?}.txt")),
                format!("{l:#?}\n{:#?}", c.ctx.frame_stats()),
            )?;
        }
        eprintln!(
            "LEDGER {tier:?} {} {} {:?}",
            l.effective_samples,
            l.peak_bytes,
            c.ctx.frame_stats()
        );
        assert!(l.passes.iter().all(|p| p.color_bytes_per_sample <= 32));
        assert!(l.peak_bytes <= limit);
        assert_eq!(
            l.effective_samples,
            if tier == QualityTier::High { 4 } else { 1 }
        );
        assert_eq!(
            c.ctx.scattering_attachments().len(),
            if tier == QualityTier::Low { 0 } else { 4 }
        );
    }
    Ok(())
}

fn ablation(
    c: &mut Capture,
    m: &mut ModelInstance,
    cam: [f32; 4],
    name: &str,
    samples: u32,
) -> Result<()> {
    use FurBlurMode::*;
    let mut images: Vec<Vec<u8>> = Vec::new();
    for (mode, fur_blur, material_diffusion) in [
        ("off", Off, false),
        ("directional", Directional, false),
        ("fur", TwoPass, false),
        ("sss", Off, true),
        ("both", TwoPass, true),
    ] {
        let options = ModelRenderOptions {
            bloom: false,
            background_color: Some([0.; 4]),
            fur_blur,
            material_diffusion,
            ..Default::default()
        };
        let rgba = c.draw(m, cam, options)?;
        let stem = format!("{name}-{samples}-{mode}");
        if matches!(mode, "off" | "both")
            && let Some(dir) = std::env::var_os("XIV_OPTICS_IMAGES")
        {
            let hdr =
                gpu::read_texture_rgba16f(&c.ctx, c.ctx.hdr_scene_texture().unwrap(), SIDE, SIDE)
                    .map_err(anyhow::Error::msg)?;
            assert!(hdr.iter().flatten().all(|v| v.is_finite()));
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{stem}-hdr.f32")),
                bytemuck::cast_slice(&hdr),
            )?;
        }
        save(&stem, &rgba)?;
        let copies = match fur_blur {
            Off => 0,
            Directional => 1,
            TwoPass => 2,
        };
        let has_fur = matches!(name, "mixed" | "hat" | "bear" | "seal" | "actor");
        eprintln!("FRAME {stem} {:?}", c.ctx.frame_stats());
        assert_eq!(
            c.ctx.frame_stats().fur_copy_bytes,
            if has_fur {
                copies * 8 * u64::from(SIDE).pow(2)
            } else {
                0
            }
        );
        if name == "legacy" {
            assert!(c.ctx.scattering_attachments().is_empty());
        }
        if let Some(off) = images.first() {
            delta(&stem, off, &rgba);
        }
        images.push(rgba);
    }
    let [off, directional, fur, sss, both] = images.as_slice() else {
        unreachable!()
    };
    if matches!(name, "mixed" | "bear" | "hat" | "seal") {
        // Opaque actors write G2.a = modulation.a = 1.0, so furblur.1 discards
        // (matching retail character.1:237 + furblur.1:14-21).
        assert!(off != directional && directional == fur);
    }
    if matches!(name, "mixed" | "hood" | "actor") {
        assert!(off != sss);
    }
    if name == "mixed" {
        assert_eq!(
            c.ctx.frame_stats().passes,
            [
                "Opaque",
                "ScatterMrt",
                "FurSnapshot",
                "FurDirectional",
                "FurSnapshot",
                "FurFinish",
                "Diffusion",
                "Compose"
            ]
        );
    }
    if name == "legacy" {
        assert!(off == both);
        assert_eq!(c.ctx.frame_stats().passes, ["Opaque", "Compose"]);
    }
    for (layer, t) in c.ctx.scattering_attachments() {
        let values =
            gpu::read_texture_rgba16f(&c.ctx, t, SIDE, SIDE).map_err(anyhow::Error::msg)?;
        assert!(values.iter().flatten().all(|v| v.is_finite()));
        if name == "mixed" && layer == "guide" {
            // One material contains ID 37 (local 5), ID 33 (local 1) and ordinary rows.
            // Mixed MSAA samples must retain the original scene, including alpha.
            for (i, guide) in values.iter().enumerate() {
                let p = i * 4..i * 4 + 4;
                let expected = match guide[3] {
                    -6. => fur,
                    tag if tag == 1. + 1. / 1024. => sss,
                    _ => off,
                };
                assert_eq!(
                    both[p.clone()],
                    expected[p.clone()],
                    "pixel {i} guide {guide:?}"
                );
                if guide[3] != -6. {
                    assert_eq!(off[p.clone()], fur[p.clone()]);
                }
                if guide[3] != 1. + 1. / 1024. {
                    assert_eq!(off[p.clone()], sss[p]);
                }
            }
        }
        if let Some(dir) = std::env::var_os("XIV_OPTICS_IMAGES") {
            std::fs::write(
                std::path::Path::new(&dir).join(format!("{name}-{samples}-{layer}.f32")),
                bytemuck::cast_slice(&values),
            )?;
        }
    }
    if name == "mixed" {
        // Fading actors (m_MulColor.w / fur_composite_alpha < 1.0) must still
        // engage furblur.1 2x2 de-dither smoothing.
        m.optics.fur_composite_alpha = 0.5;
        let faded = c.draw(
            m,
            cam,
            ModelRenderOptions {
                bloom: false,
                background_color: Some([0.; 4]),
                material_diffusion: false,
                ..Default::default()
            },
        )?;
        assert!(faded != *directional);
        m.optics.fur_composite_alpha = 1.;
    }
    Ok(())
}
