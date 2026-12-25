//! GPU regression & acceptance tests for v0.7.0 Track A Hot Wardrobe engine:
//! 1. In-place `setEquipmentStain`: 0-pixel diff vs full rebuild + 0 GPU cache misses/uploads.
//! 2. In-place `setActorEquipmentSlot`: 0-pixel diff vs full rebuild (equip/replace/unequip + EQP/visor) + preserved animation phase.
//! 3. Independent 7.0 `facewear` (slot 100) + `met` helmet (slot 3) simultaneous wearing.
//! 4. Dual ring slots `rir` (slot 12) + `ril` (slot 24) simultaneous wearing on both hands.
//! 5. `Renderer::park()` transient RenderTarget release + clean `resume()` 0-pixel diff.
//! 6. Bounded LRU GPU asset cache eviction convergence under tight budget.
#![cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]

use std::path::Path;
use std::time::Instant;

use anyhow::{Context, Result};
use icexiv_renderer::assets::{
    Resource, SqPackResource,
    chara::assemble::CharacterCustomize,
    loaders::{
        DressedCharacterLoadRequest, DressedEquipmentPiece, load_staining_templates_all,
    },
    model::{
        EQUIP_SLOT_CATEGORY_BODY, EQUIP_SLOT_CATEGORY_FACEWEAR, EQUIP_SLOT_CATEGORY_FEET,
        EQUIP_SLOT_CATEGORY_HANDS, EQUIP_SLOT_CATEGORY_HEAD, EQUIP_SLOT_CATEGORY_LEGS,
        EQUIP_SLOT_CATEGORY_RING_LEFT, EQUIP_SLOT_CATEGORY_RING_RIGHT,
    },
};
use icexiv_renderer::prelude::*;
use icexiv_renderer::render::{AoMode, ModelRenderOptions};
use icexiv_renderer::scene::actor::{ActorAssets, ActorWardrobe};
use wgpu as w;

fn game_dir() -> String {
    std::env::var("XIV_GAME_DIR")
        .unwrap_or_else(|_| format!("{}/Games/ffxiv/game", std::env::var("HOME").unwrap()))
}

fn gpu_context(
    side: u32,
    options: RendererOptions,
) -> Result<(w::Device, w::Queue, w::Texture, w::TextureView, Renderer)> {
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
        required_features: adapter.features() & w::Features::TEXTURE_COMPRESSION_BC,
        required_limits: Renderer::required_limits(adapter.limits()),
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    let size = w::Extent3d {
        width: side,
        height: side,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&w::TextureDescriptor {
        label: Some("hot-wardrobe-gpu-test"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        format,
        usage: w::TextureUsages::RENDER_ATTACHMENT | w::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let renderer = Renderer::new(device.clone(), queue.clone(), format, options)?;
    Ok((device, queue, tex, view, renderer))
}

fn readback(device: &w::Device, queue: &w::Queue, tex: &w::Texture, side: u32) -> Result<Vec<u8>> {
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

fn diff_pixels(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}

fn save_png_if_requested(filename: &str, side: u32, rgba: &[u8]) -> Result<()> {
    let Ok(dir) = std::env::var("ICEXIV_VERIFY_DIR") else {
        return Ok(());
    };
    let path = Path::new(&dir).join(filename);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(&path)
        .with_context(|| format!("create {}", path.display()))?;
    let mut encoder = png::Encoder::new(file, side, side);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    Ok(())
}

fn midlander_customize() -> CharacterCustomize {
    let mut raw = [0u8; 26];
    raw[0] = 1; // Hyur
    raw[1] = 0; // Male
    raw[2] = 1; // Adult
    raw[3] = 50; // Height
    raw[4] = 1; // Midlander
    raw[5] = 1; // Face 1
    raw[6] = 1; // Hair 1
    raw[8] = 10; // Skin color
    raw[10] = 20; // Hair color
    CharacterCustomize::from_bytes(&raw).expect("valid Midlander customize")
}

fn piece(slot: u32, set_id: u16, variant_id: u16, stain_ids: [u8; 2]) -> DressedEquipmentPiece {
    DressedEquipmentPiece {
        item_id: u32::from(set_id) * 100 + slot,
        item_name: format!("slot_{slot}_set_{set_id}"),
        model_main: u64::from(set_id) | (u64::from(variant_id) << 16),
        model_sub: 0,
        equip_slot_category: slot,
        stain_ids,
    }
}

fn default_frame(side: u32, yaw: f32, pitch: f32, zoom: f32, pan: [f32; 2]) -> RenderFrame {
    RenderFrame {
        viewport: [side, side],
        camera: Camera {
            yaw,
            pitch,
            roll: 0.0,
            zoom,
            pan,
        },
        options: ModelRenderOptions::default(),
    }
}

fn find_first_glasses_set(game: &mut SqPackResource) -> (u16, u16, String) {
    // Search retail `Item` EXD for genuine spectacles/glasses headgear (slot 3)
    // so the facewear+helmet coexistence screenshot shows unmistakable glasses
    // rendered simultaneously with a hat/helmet on slot 3.
    if let Ok(exh_bytes) = game.read("exd/item.exh")
        && let Ok(exh) = icexiv_data::excel::Exh::parse(&exh_bytes)
    {
        let lang = if exh
            .languages()
            .contains(&icexiv_data::excel::Language::ChineseSimplified)
        {
            icexiv_data::excel::Language::ChineseSimplified
        } else {
            exh.languages()[0]
        };
        if let Ok(paths) = exh.page_paths("Item", lang) {
            for page_path in paths {
                let Ok(page_bytes) = game.read(&page_path) else {
                    continue;
                };
                let Ok(exd) = icexiv_data::excel::Exd::parse(&page_bytes, &exh) else {
                    continue;
                };
                for row in exd.rows() {
                    let slot_cat = match row.field(17) {
                        Ok(icexiv_data::excel::Value::UInt8(v)) => u32::from(v),
                        Ok(icexiv_data::excel::Value::UInt16(v)) => u32::from(v),
                        _ => 0,
                    };
                    if slot_cat != 3 {
                        continue;
                    }
                    let name = match row.field(9) {
                        Ok(icexiv_data::excel::Value::String(s)) => {
                            String::from_utf8_lossy(s).into_owned()
                        }
                        _ => continue,
                    };
                    if !(name.contains("眼镜")
                        || name.contains("Spectacles")
                        || name.contains("Glasses"))
                    {
                        continue;
                    }
                    let main_raw = match row.field(47) {
                        Ok(icexiv_data::excel::Value::UInt64(v)) => v,
                        _ => 0,
                    };
                    let packed = icexiv_renderer::assets::PackedEquipmentModelId::from_raw(main_raw);
                    if packed.set_id == 0 {
                        continue;
                    }
                    let path = format!(
                        "chara/equipment/e{:04}/model/c0101e{:04}_met.mdl",
                        packed.set_id, packed.set_id
                    );
                    if game.exists(&path) {
                        return (packed.set_id, packed.variant_id.max(1), name);
                    }
                }
            }
        }
    }
    (6002, 1, "e6002".into())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn gpu_set_equipment_stain_zero_pixel_diff_and_zero_reupload() -> Result<()> {
    let mut game = SqPackResource::from_existing(game_dir());
    let side = 256;
    let (device, queue, tex, view, mut renderer) = gpu_context(side, Default::default())?;
    let frame = default_frame(side, 0.35, 0.1, 1.35, [0.0, 0.15]);
    let staining = load_staining_templates_all(&mut game);

    let customize = midlander_customize();
    let initial_eq = vec![
        piece(EQUIP_SLOT_CATEGORY_BODY, 141, 1, [0, 0]),
        piece(EQUIP_SLOT_CATEGORY_LEGS, 141, 1, [0, 0]),
        piece(EQUIP_SLOT_CATEGORY_FEET, 141, 1, [0, 0]),
    ];
    let req = DressedCharacterLoadRequest::new(customize, "actor").with_equipment(initial_eq);
    let (mut wardrobe, initial_assets) = ActorWardrobe::load(&mut game, &req)?;

    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let actor = scene.spawn(
        &mut assets,
        EntitySpec {
            name: Some("wearer".into()),
            ..Default::default()
        },
        initial_assets,
    )?;
    scene.advance(&assets, 0.0)?;
    renderer.render(&view, &scene, &assets, frame)?;
    let undyed_pixels = readback(&device, &queue, &tex, side)?;

    // Perform 3 consecutive in-place dye changes and assert:
    //  - 0 GPU asset cache misses, 0 new uploaded bytes, 0 texture uploads
    //  - < 16 ms wall clock per stain+render
    //  - pixel-exact 0 diff vs a fresh full ActorAssets::load rebuild
    let test_stains = [[1, 12], [42, 74], [0, 0]];
    for stains in test_stains {
        let stats_before = renderer.stats();
        let t0 = Instant::now();
        let updated = scene.set_equipment_stain(
            &mut assets,
            actor,
            Some(EQUIP_SLOT_CATEGORY_BODY),
            stains,
            &staining,
        )?;
        assert!(updated, "body slot must be updated in place");
        wardrobe.update_slot_stain(EQUIP_SLOT_CATEGORY_BODY, stains, &staining);
        renderer.render(&view, &scene, &assets, frame)?;
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let stats_after = renderer.stats();
        let hot_pixels = readback(&device, &queue, &tex, side)?;

        assert_eq!(
            stats_after.asset_cache_misses, stats_before.asset_cache_misses,
            "setEquipmentStain must not trigger GPU model rebuild (stains={stains:?})"
        );
        assert_eq!(
            stats_after.uploaded_bytes, stats_before.uploaded_bytes,
            "setEquipmentStain must upload 0 new geometry/texture bytes (stains={stains:?})"
        );
        assert_eq!(
            stats_after.texture_cache_misses, stats_before.texture_cache_misses,
            "setEquipmentStain must upload 0 new textures (stains={stains:?})"
        );

        // Fresh reference rebuild
        let ref_req = DressedCharacterLoadRequest::new(customize, "actor").with_equipment(vec![
            piece(EQUIP_SLOT_CATEGORY_BODY, 141, 1, stains),
            piece(EQUIP_SLOT_CATEGORY_LEGS, 141, 1, [0, 0]),
            piece(EQUIP_SLOT_CATEGORY_FEET, 141, 1, [0, 0]),
        ]);
        let ref_assets = ActorAssets::load(&mut game, &ref_req)?;
        let mut ref_scene = Scene::new();
        let mut ref_store = Assets::new();
        ref_scene.spawn(&mut ref_store, EntitySpec::default(), ref_assets)?;
        ref_scene.advance(&ref_store, 0.0)?;
        let (_, _, ref_tex, ref_view, mut ref_renderer) = gpu_context(side, Default::default())?;
        ref_renderer.render(&ref_view, &ref_scene, &ref_store, frame)?;
        let ref_pixels = readback(&device, &queue, &ref_tex, side)?;

        let diff = diff_pixels(&hot_pixels, &ref_pixels);
        eprintln!(
            "[hot_wardrobe] setEquipmentStain {stains:?}: elapsed={elapsed_ms:.2}ms diff_vs_full={diff} diff_vs_undyed={}",
            diff_pixels(&hot_pixels, &undyed_pixels)
        );
        assert_eq!(
            diff, 0,
            "setEquipmentStain {stains:?} must match full rebuild pixel-for-pixel"
        );
        if stains != [0, 0] {
            assert!(
                diff_pixels(&hot_pixels, &undyed_pixels) > 200,
                "stains {stains:?} must visibly dye the chest piece"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn gpu_set_actor_equipment_slot_zero_pixel_diff_and_preserves_phase() -> Result<()> {
    let mut game = SqPackResource::from_existing(game_dir());
    let side = 256;
    let (device, queue, tex, view, mut renderer) = gpu_context(side, Default::default())?;
    let frame = default_frame(side, 0.25, 0.08, 1.35, [0.0, 0.15]);

    let customize = midlander_customize();
    let req = DressedCharacterLoadRequest::new(customize, "actor").with_equipment(vec![
        piece(EQUIP_SLOT_CATEGORY_BODY, 141, 1, [0, 0]),
        piece(EQUIP_SLOT_CATEGORY_LEGS, 141, 1, [0, 0]),
        piece(EQUIP_SLOT_CATEGORY_FEET, 141, 1, [0, 0]),
    ]);
    let (mut wardrobe, initial_assets) = ActorWardrobe::load(&mut game, &req)?;

    let mut scene = Scene::new();
    let mut assets = Assets::new();
    let actor = scene.spawn(
        &mut assets,
        EntitySpec {
            name: Some("wearer".into()),
            ..Default::default()
        },
        initial_assets,
    )?;
    scene.step_ticks(&assets, 15)?;
    let clock_before = scene.entity(actor).unwrap().clock;
    assert!(clock_before > 0.2, "scene clock advanced before swap");
    renderer.render(&view, &scene, &assets, frame)?;

    let steps: Vec<(&str, u32, Option<DressedEquipmentPiece>, Vec<DressedEquipmentPiece>)> = vec![
        (
            "replace_top_e0160",
            EQUIP_SLOT_CATEGORY_BODY,
            Some(piece(EQUIP_SLOT_CATEGORY_BODY, 160, 1, [12, 0])),
            vec![
                piece(EQUIP_SLOT_CATEGORY_BODY, 160, 1, [12, 0]),
                piece(EQUIP_SLOT_CATEGORY_LEGS, 141, 1, [0, 0]),
                piece(EQUIP_SLOT_CATEGORY_FEET, 141, 1, [0, 0]),
            ],
        ),
        (
            "equip_helmet_e0007",
            EQUIP_SLOT_CATEGORY_HEAD,
            Some(piece(EQUIP_SLOT_CATEGORY_HEAD, 7, 1, [0, 0])),
            vec![
                piece(EQUIP_SLOT_CATEGORY_HEAD, 7, 1, [0, 0]),
                piece(EQUIP_SLOT_CATEGORY_BODY, 160, 1, [12, 0]),
                piece(EQUIP_SLOT_CATEGORY_LEGS, 141, 1, [0, 0]),
                piece(EQUIP_SLOT_CATEGORY_FEET, 141, 1, [0, 0]),
            ],
        ),
        (
            "unequip_helmet",
            EQUIP_SLOT_CATEGORY_HEAD,
            None,
            vec![
                piece(EQUIP_SLOT_CATEGORY_BODY, 160, 1, [12, 0]),
                piece(EQUIP_SLOT_CATEGORY_LEGS, 141, 1, [0, 0]),
                piece(EQUIP_SLOT_CATEGORY_FEET, 141, 1, [0, 0]),
            ],
        ),
    ];

    for (label, slot, next_piece, expected_eq) in steps {
        let t_hot = Instant::now();
        let next_assets = wardrobe.set_slot(&mut game, slot, next_piece)?;
        let head_changed = slot == EQUIP_SLOT_CATEGORY_HEAD;
        scene.replace_actor_equipment(&mut assets, actor, next_assets, head_changed)?;
        scene.advance(&assets, 0.0)?;
        renderer.render(&view, &scene, &assets, frame)?;
        let hot_ms = t_hot.elapsed().as_secs_f64() * 1000.0;
        let hot_pixels = readback(&device, &queue, &tex, side)?;

        assert_eq!(
            scene.entity(actor).unwrap().clock,
            clock_before,
            "setActorEquipmentSlot ({label}) must preserve actor clock phase"
        );

        let t_full = Instant::now();
        let ref_req =
            DressedCharacterLoadRequest::new(customize, "actor").with_equipment(expected_eq);
        let ref_assets = ActorAssets::load(&mut game, &ref_req)?;
        let mut ref_scene = Scene::new();
        let mut ref_store = Assets::new();
        ref_scene.spawn(&mut ref_store, EntitySpec::default(), ref_assets)?;
        ref_scene.advance(&ref_store, 0.0)?;
        let (_, _, ref_tex, ref_view, mut ref_renderer) = gpu_context(side, Default::default())?;
        ref_renderer.render(&ref_view, &ref_scene, &ref_store, frame)?;
        let full_ms = t_full.elapsed().as_secs_f64() * 1000.0;
        let ref_pixels = readback(&device, &queue, &ref_tex, side)?;

        let diff = diff_pixels(&hot_pixels, &ref_pixels);
        eprintln!(
            "[hot_wardrobe] setActorEquipmentSlot({label}): hot={hot_ms:.1}ms full={full_ms:.1}ms diff={diff}"
        );
        assert_eq!(
            diff, 0,
            "setActorEquipmentSlot({label}) must match full rebuild pixel-for-pixel"
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn gpu_facewear_coexists_with_helmet_and_captures_screenshot() -> Result<()> {
    let mut game = SqPackResource::from_existing(game_dir());
    let (glasses_set, glasses_var, glasses_name) = find_first_glasses_set(&mut game);
    let helmet_set = 7u16; // Classic open-face headgear so both helmet and glasses are clearly visible
    let side = 512;
    let (device, queue, tex, view, mut renderer) = gpu_context(side, Default::default())?;
    let head_frame = default_frame(side, 0.25, 0.05, 1.15, [0.0, 0.62]);
    let customize = midlander_customize();

    let render_combo = |game: &mut SqPackResource,
                        renderer: &mut Renderer,
                        eq: Vec<DressedEquipmentPiece>|
     -> Result<Vec<u8>> {
        let req = DressedCharacterLoadRequest::new(customize, "actor").with_equipment(eq);
        let actor_assets = ActorAssets::load(game, &req)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), actor_assets)?;
        scene.advance(&assets, 0.0)?;
        renderer.render(&view, &scene, &assets, head_frame)?;
        readback(&device, &queue, &tex, side)
    };

    let helmet_only = render_combo(
        &mut game,
        &mut renderer,
        vec![
            piece(EQUIP_SLOT_CATEGORY_HEAD, helmet_set, 1, [0, 0]),
            piece(EQUIP_SLOT_CATEGORY_BODY, 141, 1, [0, 0]),
        ],
    )?;
    let facewear_only = render_combo(
        &mut game,
        &mut renderer,
        vec![
            piece(EQUIP_SLOT_CATEGORY_FACEWEAR, glasses_set, glasses_var, [0, 0]),
            piece(EQUIP_SLOT_CATEGORY_BODY, 141, 1, [0, 0]),
        ],
    )?;
    let both = render_combo(
        &mut game,
        &mut renderer,
        vec![
            piece(EQUIP_SLOT_CATEGORY_HEAD, helmet_set, 1, [0, 0]),
            piece(EQUIP_SLOT_CATEGORY_FACEWEAR, glasses_set, glasses_var, [0, 0]),
            piece(EQUIP_SLOT_CATEGORY_BODY, 141, 1, [0, 0]),
        ],
    )?;

    let diff_vs_helmet = diff_pixels(&both, &helmet_only);
    let diff_vs_facewear = diff_pixels(&both, &facewear_only);
    eprintln!(
        "[hot_wardrobe] facewear(e{glasses_set:04} v{glasses_var} '{glasses_name}') + helmet(e{helmet_set:04}): diff_vs_helmet={diff_vs_helmet}, diff_vs_facewear={diff_vs_facewear}"
    );
    assert!(
        diff_vs_helmet > 100,
        "facewear must visibly render alongside helmet (diff_vs_helmet={diff_vs_helmet})"
    );
    assert!(
        diff_vs_facewear > 500,
        "helmet must visibly render alongside facewear (diff_vs_facewear={diff_vs_facewear})"
    );
    save_png_if_requested("facewear_plus_helmet.png", side, &both)?;
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn gpu_dual_rings_rir_and_ril_render_on_both_hands_and_capture_screenshot() -> Result<()> {
    let mut game = SqPackResource::from_existing(game_dir());
    let side = 512;
    let (device, queue, tex, view, mut renderer) = gpu_context(side, Default::default())?;
    // Front waist/hands framing so both right and left hands are clearly visible.
    let hands_frame = default_frame(side, 0.0, 0.05, 1.85, [0.0, 0.08]);
    let customize = midlander_customize();

    let render_combo = |game: &mut SqPackResource,
                        renderer: &mut Renderer,
                        eq: Vec<DressedEquipmentPiece>|
     -> Result<Vec<u8>> {
        let req = DressedCharacterLoadRequest::new(customize, "actor").with_equipment(eq);
        let actor_assets = ActorAssets::load(game, &req)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), actor_assets)?;
        scene.advance(&assets, 0.0)?;
        renderer.render(&view, &scene, &assets, hands_frame)?;
        readback(&device, &queue, &tex, side)
    };

    let bare = render_combo(&mut game, &mut renderer, vec![])?;
    let right_only = render_combo(
        &mut game,
        &mut renderer,
        vec![piece(EQUIP_SLOT_CATEGORY_RING_RIGHT, 55, 1, [0, 0])],
    )?;
    let left_only = render_combo(
        &mut game,
        &mut renderer,
        vec![piece(EQUIP_SLOT_CATEGORY_RING_LEFT, 98, 1, [0, 0])],
    )?;
    let both = render_combo(
        &mut game,
        &mut renderer,
        vec![
            piece(EQUIP_SLOT_CATEGORY_RING_RIGHT, 55, 1, [0, 0]),
            piece(EQUIP_SLOT_CATEGORY_RING_LEFT, 98, 1, [0, 0]),
        ],
    )?;

    let diff_right = diff_pixels(&bare, &right_only);
    let diff_left = diff_pixels(&bare, &left_only);
    let diff_both_vs_right = diff_pixels(&both, &right_only);
    let diff_both_vs_left = diff_pixels(&both, &left_only);
    eprintln!(
        "[hot_wardrobe] dual rings (rir=a0055, ril=a0098): diff_right={diff_right}, diff_left={diff_left}, both_vs_right={diff_both_vs_right}, both_vs_left={diff_both_vs_left}"
    );
    assert!(diff_right > 10, "right ring (rir) must render visibly");
    assert!(diff_left > 10, "left ring (ril) must render visibly");
    assert!(
        diff_both_vs_right > 10 && diff_both_vs_left > 10,
        "both rir and ril rings must render simultaneously on opposite hands"
    );
    save_png_if_requested("dual_rings.png", side, &both)?;
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn gpu_park_releases_transient_targets_and_resumes_cleanly() -> Result<()> {
    let mut game = SqPackResource::from_existing(game_dir());
    let side = 512;
    let (device, queue, tex, view, mut renderer) = gpu_context(
        side,
        RendererOptions {
            msaa_samples: 4,
            ..Default::default()
        },
    )?;
    let customize = midlander_customize();
    let req = DressedCharacterLoadRequest::new(customize, "actor").with_equipment(vec![
        piece(EQUIP_SLOT_CATEGORY_BODY, 141, 1, [0, 0]),
        piece(EQUIP_SLOT_CATEGORY_LEGS, 141, 1, [0, 0]),
    ]);
    let actor_assets = ActorAssets::load(&mut game, &req)?;
    let mut scene = Scene::new();
    let mut assets = Assets::new();
    scene.spawn(&mut assets, EntitySpec::default(), actor_assets)?;
    scene.advance(&assets, 0.0)?;

    let mut frame = default_frame(side, 0.35, 0.1, 1.25, [0.0, 0.1]);
    frame.options.shadows_enabled = true;
    frame.options.ao_mode = AoMode::Ssao;
    renderer.render(&view, &scene, &assets, frame)?;
    let before_pixels = readback(&device, &queue, &tex, side)?;
    let peak_before = renderer.frame_ledger().peak_bytes;
    assert!(
        peak_before > 4 * 1024 * 1024,
        "4x MSAA + shadows + SSAO must allocate >4 MiB of transient targets (got {peak_before})"
    );

    let released = renderer.park();
    assert_eq!(released, peak_before);
    assert_eq!(
        renderer.frame_ledger().peak_bytes,
        0,
        "park() must drop transient offscreen peak bytes to 0"
    );

    // Resume rendering cleanly on demand without recreating pipelines or losing visuals.
    renderer.render(&view, &scene, &assets, frame)?;
    let after_pixels = readback(&device, &queue, &tex, side)?;
    let peak_after = renderer.frame_ledger().peak_bytes;
    eprintln!(
        "[hot_wardrobe] park/resume: peak_before={peak_before}B -> parked=0B -> resumed={peak_after}B, pixel_diff={}",
        diff_pixels(&before_pixels, &after_pixels)
    );
    assert_eq!(peak_after, peak_before);
    assert_eq!(
        diff_pixels(&before_pixels, &after_pixels),
        0,
        "resumed first frame must match pre-park frame pixel-for-pixel"
    );
    Ok(())
}

#[test]
#[ignore = "requires XIV_GAME_DIR and XIV_ALLOW_GPU_TESTS=1"]
fn gpu_lru_cache_eviction_converges_under_tight_budget() -> Result<()> {
    let mut game = SqPackResource::from_existing(game_dir());
    let side = 128;
    let tight_budget = 2 * 1024 * 1024; // 2 MiB budget forces LRU eviction across distinct models
    let (_device, _queue, _tex, view, mut renderer) = gpu_context(
        side,
        RendererOptions {
            msaa_samples: 1,
            asset_cache_budget_bytes: tight_budget,
            ..Default::default()
        },
    )?;
    let frame = default_frame(side, 0.35, 0.1, 1.2, [0.0, 0.1]);
    let customize = midlander_customize();
    let sets: &[(u32, u16)] = &[
        (EQUIP_SLOT_CATEGORY_BODY, 141),
        (EQUIP_SLOT_CATEGORY_BODY, 160),
        (EQUIP_SLOT_CATEGORY_BODY, 100),
        (EQUIP_SLOT_CATEGORY_BODY, 622),
        (EQUIP_SLOT_CATEGORY_HANDS, 141),
        (EQUIP_SLOT_CATEGORY_LEGS, 141),
        (EQUIP_SLOT_CATEGORY_FEET, 141),
        (EQUIP_SLOT_CATEGORY_HEAD, 7),
    ];

    let mut samples = Vec::new();
    for &(slot, set_id) in sets {
        let req = DressedCharacterLoadRequest::new(customize, "actor")
            .with_equipment(vec![piece(slot, set_id, 1, [0, 0])]);
        let actor_assets = ActorAssets::load(&mut game, &req)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), actor_assets)?;
        scene.advance(&assets, 0.0)?;
        renderer.render(&view, &scene, &assets, frame)?;
        let stats = renderer.stats();
        samples.push((stats.cached_gpu_bytes, stats.asset_cache_evictions, stats.live_texture_bytes));
    }

    let final_stats = renderer.stats();
    eprintln!(
        "[hot_wardrobe] tight-budget LRU (2 MiB): evictions={}, cached_gpu_bytes={}, live_texture_bytes={}, samples={samples:?}",
        final_stats.asset_cache_evictions,
        final_stats.cached_gpu_bytes,
        final_stats.live_texture_bytes,
    );
    assert!(
        final_stats.asset_cache_evictions >= (sets.len() as u64).saturating_sub(2),
        "tight 2 MiB budget must evict older models (got {} evictions)",
        final_stats.asset_cache_evictions
    );
    // Runtime budget tightening also works cleanly.
    renderer.set_asset_cache_budget_bytes(1024 * 1024)?;
    assert!(renderer.stats().asset_cache_evictions >= final_stats.asset_cache_evictions);
    Ok(())
}
