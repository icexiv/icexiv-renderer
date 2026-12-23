//! Optional retail-SqPack & headless GPU regression tests for eye rendering (R1–R4).
//! Requires `XIV_GAME_DIR` pointing to the directory containing `sqpack` and a GPU adapter.

use anyhow::{Context, Result, ensure};
use icexiv_renderer::assets::ModelBounds;
use icexiv_renderer::assets::chara::assemble::CharacterCustomize;
use icexiv_renderer::assets::chara::make::appearance_colors_from_cmp;
use icexiv_renderer::assets::loaders::DressedCharacterLoadRequest;
use icexiv_renderer::assets::storage::resource::{Resource, SqPackResource};
use icexiv_renderer::prelude::{
    Assets, Camera, EntitySpec, ModelRenderOptions, RenderFrame, Renderer, Scene,
};
use icexiv_renderer::scene::actor::ActorAssets;
use std::path::{Path, PathBuf};

fn keep_face_meshes_only(actor: &mut ActorAssets) -> Result<[f32; 2]> {
    actor.skeleton.body_scaling = None;
    actor
        .model
        .meshes
        .retain(|mesh| mesh.path.contains("/obj/face/"));
    ensure!(
        !actor.model.meshes.is_empty(),
        "actor has no /obj/face/ meshes"
    );
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut iris_min = [f32::INFINITY; 3];
    let mut iris_max = [f32::NEG_INFINITY; 3];
    for mesh in &actor.model.meshes {
        let is_iris = actor
            .model
            .materials
            .get(mesh.material_slot)
            .and_then(|m| m.shader_package_name.as_deref())
            == Some("iris.shpk");
        for v in &mesh.vertices {
            for axis in 0..3 {
                min[axis] = min[axis].min(v.position[axis]);
                max[axis] = max[axis].max(v.position[axis]);
                if is_iris {
                    iris_min[axis] = iris_min[axis].min(v.position[axis]);
                    iris_max[axis] = iris_max[axis].max(v.position[axis]);
                }
            }
        }
    }
    ensure!(iris_min[0].is_finite(), "actor has no iris.shpk mesh");
    let center = [
        0.5 * (min[0] + max[0]),
        0.5 * (min[1] + max[1]),
        0.5 * (min[2] + max[2]),
    ];
    let radius = [max[0] - center[0], max[1] - center[1], max[2] - center[2]]
        .iter()
        .map(|v| v * v)
        .sum::<f32>()
        .sqrt()
        .max(0.1);
    let iris_center = [
        0.5 * (iris_min[0] + iris_max[0]),
        0.5 * (iris_min[1] + iris_max[1]),
    ];
    let pan = [
        (iris_center[0] - center[0]) / radius,
        (iris_center[1] - center[1]) / radius,
    ];
    actor.model.bounds = ModelBounds {
        min,
        max,
        center,
        radius,
    };
    Ok(pan)
}

fn save_rgba_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    Ok(())
}

struct HeadlessGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    renderer: Renderer,
    side: u32,
}

impl HeadlessGpu {
    fn new(side: u32) -> Result<Self> {
        let inst = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(inst.request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: Renderer::required_limits(adapter.limits()),
            ..Default::default()
        }))?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("eye-regression-target"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 1,
            },
            format,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let renderer = Renderer::new(device.clone(), queue.clone(), format, Default::default())?;
        Ok(Self {
            device,
            queue,
            target,
            view,
            renderer,
            side,
        })
    }

    fn render_face(&mut self, mut actor: ActorAssets) -> Result<Vec<u8>> {
        let pan = keep_face_meshes_only(&mut actor)?;
        let mut scene = Scene::new();
        let mut assets = Assets::new();
        scene.spawn(&mut assets, EntitySpec::default(), actor)?;
        let frame = RenderFrame {
            camera: Camera {
                yaw: 0.0,
                pitch: 0.0,
                zoom: 1.2,
                pan,
                ..Default::default()
            },
            viewport: [self.side, self.side],
            options: ModelRenderOptions::default(),
        };
        self.renderer
            .step_and_render(&self.view, &mut scene, &assets, frame, 0.0)?;
        let size = wgpu::Extent3d {
            width: self.side,
            height: self.side,
            depth_or_array_layers: 1,
        };
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(self.side * self.side * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            self.target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * self.side),
                    rows_per_image: Some(self.side),
                },
            },
            size,
        );
        let idx = self.queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buf.slice(..)
            .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
        self.device.poll(wgpu::PollType::Wait {
            submission_index: Some(idx),
            timeout: None,
        })?;
        rx.recv()??;
        Ok(buf.slice(..).get_mapped_range().to_vec())
    }
}

fn count_diff_in_region(
    a: &[u8],
    b: &[u8],
    side: u32,
    x_range: std::ops::Range<u32>,
    y_range: std::ops::Range<u32>,
    threshold: u8,
) -> (usize, u64, u64, u64) {
    let mut count = 0usize;
    let (mut sum_r, mut sum_g, mut sum_b) = (0u64, 0u64, 0u64);
    for y in y_range {
        for x in x_range.clone() {
            let idx = ((y * side + x) * 4) as usize;
            let dr = a[idx].abs_diff(b[idx]);
            let dg = a[idx + 1].abs_diff(b[idx + 1]);
            let db = a[idx + 2].abs_diff(b[idx + 2]);
            if dr.max(dg).max(db) >= threshold {
                count += 1;
                sum_r += u64::from(b[idx]);
                sum_g += u64::from(b[idx + 1]);
                sum_b += u64::from(b[idx + 2]);
            }
        }
    }
    (count, sum_r, sum_g, sum_b)
}

#[test]
#[ignore = "needs XIV_GAME_DIR and a GPU adapter"]
fn retail_eye_rendering_graha_aura_and_material_overrides() -> Result<()> {
    std::thread::Builder::new()
        .stack_size(16 << 20)
        .spawn(run_eye_regression)?
        .join()
        .expect("eye regression thread panicked")
}

fn run_eye_regression() -> Result<()> {
    let dir = std::env::var("XIV_GAME_DIR").context("XIV_GAME_DIR required")?;
    let shots_dir = std::env::var_os("EYE_RENDER_SHOTS_DIR").map(PathBuf::from);
    let mut game = SqPackResource::from_existing(&dir);

    // 1. Verify retail human.cmp 256-entry lookup & Palette 3 feature color.
    let cmp_bytes = game.read("chara/xls/charamake/human.cmp")?;
    let cmp = icexiv_data::cmp::Cmp::parse(&cmp_bytes)
        .map_err(|e| anyhow::anyhow!("parse human.cmp: {e:?}"))?;
    assert_eq!(cmp.palette_color(0, 240).unwrap(), [255, 255, 255, 255]);
    assert_eq!(cmp.palette_color(0, 241).unwrap(), [209, 0, 31, 255]);
    assert_eq!(cmp.palette_color(0, 242).unwrap(), [27, 176, 217, 255]);
    assert_eq!(cmp.palette_color(0, 243).unwrap(), [74, 208, 245, 255]);

    // G'raha Tia #1044299 (double Allagan red eyes, c0701f0205, non-Au Ra).
    let mut graha_1044299 = CharacterCustomize::from_bytes(&[
        4, 0, 1, 0, 7, 204, 202, 1, 88, 241, 92, 0, 1, 0, 0, 241, 0, 0, 0, 0, 40, 100, 3, 0, 0, 0,
    ])
    .map_err(anyhow::Error::msg)?;
    graha_1044299.height = 50;
    let graha_colors = appearance_colors_from_cmp(&graha_1044299, &cmp);
    assert_eq!(
        graha_colors.left_iris,
        [209.0 / 255.0, 0.0, 31.0 / 255.0, 0.0]
    );
    assert_eq!(
        graha_colors.right_iris,
        [209.0 / 255.0, 0.0, 31.0 / 255.0, 0.0]
    );

    // G'raha Tia #1005517 (2.x heterochromia: left 156 teal, right 241 Allagan red, c0701f0201).
    let graha_1005517 = CharacterCustomize {
        head: 200,
        l_eye_color: 156,
        r_eye_color: 241,
        ..graha_1044299
    };

    const SIDE: u32 = 512;
    let mut gpu = HeadlessGpu::new(SIDE)?;

    // Render G'raha Tia #1044299.
    let graha_actor = ActorAssets::load(
        &mut game,
        &DressedCharacterLoadRequest::new(graha_1044299, "graha-1044299"),
    )?;
    let graha_iris_mat = graha_actor
        .model
        .materials
        .iter()
        .find(|m| m.shader_package_name.as_deref() == Some("iris.shpk"))
        .context("G'raha #1044299 missing iris.shpk material")?;
    assert_eq!(graha_iris_mat.iris_ring_color, [0.0; 4]);
    let graha_cc = graha_iris_mat
        .character_colors
        .as_ref()
        .context("G'raha iris material missing character_colors")?;
    assert_eq!(graha_cc.colors.left_iris[3], 0.0);
    assert_eq!(graha_cc.colors.right_iris[3], 0.0);
    let graha_px = gpu.render_face(graha_actor)?;
    if let Some(dir) = &shots_dir {
        save_rgba_png(&dir.join("graha_1044299.png"), SIDE, SIDE, &graha_px)?;
    }

    // Verify vivid red pixels in both left and right eye regions (centered around y=256)
    // and absence of pure-white ring halo.
    let mut red_left = 0usize;
    let mut red_right = 0usize;
    let mut pure_white_eye_band = 0usize;
    for y in 180..330 {
        for x in 100..412 {
            let idx = ((y * SIDE + x) * 4) as usize;
            let (r, g, b) = (graha_px[idx], graha_px[idx + 1], graha_px[idx + 2]);
            if r >= 90 && u16::from(r) > u16::from(g) * 2 && u16::from(r) > u16::from(b) * 2 {
                if x < SIDE / 2 {
                    red_left += 1;
                } else {
                    red_right += 1;
                }
            }
            if r >= 245 && g >= 245 && b >= 245 {
                pure_white_eye_band += 1;
            }
        }
    }
    ensure!(
        red_left > 20 && red_right > 20,
        "G'raha #1044299 must show vivid red irises on both eyes (left={red_left}, right={red_right})"
    );
    ensure!(
        pure_white_eye_band < 30,
        "G'raha #1044299 must not show a bright white limbal ring halo (white_px={pure_white_eye_band})"
    );

    // Render G'raha Tia #1005517 (heterochromia: viewer-left = anatomical right = red 241, viewer-right = anatomical left = teal 156).
    let graha_het_actor = ActorAssets::load(
        &mut game,
        &DressedCharacterLoadRequest::new(graha_1005517, "graha-1005517"),
    )?;
    let graha_het_px = gpu.render_face(graha_het_actor)?;
    if let Some(dir) = &shots_dir {
        save_rgba_png(&dir.join("graha_1005517.png"), SIDE, SIDE, &graha_het_px)?;
    }
    let mut het_red_viewer_left = 0usize;
    let mut het_red_viewer_right = 0usize;
    for y in 180..330 {
        for x in 100..412 {
            let idx = ((y * SIDE + x) * 4) as usize;
            let (r, g, b) = (
                graha_het_px[idx],
                graha_het_px[idx + 1],
                graha_het_px[idx + 2],
            );
            if r >= 90 && u16::from(r) > u16::from(g) * 2 && u16::from(r) > u16::from(b) * 2 {
                if x < SIDE / 2 {
                    het_red_viewer_left += 1;
                } else {
                    het_red_viewer_right += 1;
                }
            }
        }
    }
    ensure!(
        het_red_viewer_left > 20 && het_red_viewer_right == 0,
        "G'raha #1005517 heterochromia must be red only on anatomical right (viewer-left={het_red_viewer_left}, viewer-right={het_red_viewer_right})"
    );

    // 2. Au Ra four-state limbal control group (c1301f0001, Palette 3 option color 114 purple-red).
    let aura_base = CharacterCustomize {
        race: 6,
        gender: 0,
        age: 1,
        height: 50,
        tribe: 11,
        head: 0,
        hair: 1,
        skintone: 20,
        r_eye_color: 150,
        l_eye_color: 150,
        facial_features: 0x00,
        facial_feature_color: 114,
        ..Default::default()
    };
    let mut render_aura = |flags: u8, name: &str| -> Result<Vec<u8>> {
        let mut c = aura_base;
        c.facial_features = flags;
        let actor = ActorAssets::load(&mut game, &DressedCharacterLoadRequest::new(c, name))?;
        let px = gpu.render_face(actor)?;
        if let Some(dir) = &shots_dir {
            save_rgba_png(&dir.join(format!("{name}.png")), SIDE, SIDE, &px)?;
        }
        Ok(px)
    };
    let aura_off = render_aura(0x00, "aura_0x00")?;
    let aura_left = render_aura(0x40, "aura_0x40")?;
    let aura_right = render_aura(0x20, "aura_0x20")?;
    let aura_both = render_aura(0x60, "aura_0x60")?;

    // Anatomical left eye (X > 0) projects to viewer-right (x >= SIDE/2).
    // Anatomical right eye (X < 0) projects to viewer-left (x < SIDE/2).
    let (l_on_vl, _, _, _) = count_diff_in_region(&aura_off, &aura_left, SIDE, 0..SIDE / 2, 0..SIDE, 8);
    let (l_on_vr, _, _, _) = count_diff_in_region(&aura_off, &aura_left, SIDE, SIDE / 2..SIDE, 0..SIDE, 8);
    ensure!(
        l_on_vr > 30 && l_on_vl == 0,
        "Au Ra 0x40 must enable limbal ONLY on anatomical left eye (viewer-left={l_on_vl}, viewer-right={l_on_vr})"
    );

    let (r_on_vl, _, _, _) = count_diff_in_region(&aura_off, &aura_right, SIDE, 0..SIDE / 2, 0..SIDE, 8);
    let (r_on_vr, _, _, _) = count_diff_in_region(&aura_off, &aura_right, SIDE, SIDE / 2..SIDE, 0..SIDE, 8);
    ensure!(
        r_on_vl > 30 && r_on_vr == 0,
        "Au Ra 0x20 must enable limbal ONLY on anatomical right eye (viewer-left={r_on_vl}, viewer-right={r_on_vr})"
    );

    let (b_on_vl, sum_r, sum_g, sum_b) =
        count_diff_in_region(&aura_off, &aura_both, SIDE, 0..SIDE / 2, 0..SIDE, 8);
    let (b_on_vr, _, _, _) = count_diff_in_region(&aura_off, &aura_both, SIDE, SIDE / 2..SIDE, 0..SIDE, 8);
    ensure!(
        b_on_vl > 30 && b_on_vr > 30,
        "Au Ra 0x60 must enable limbal on BOTH eyes (viewer-left={b_on_vl}, viewer-right={b_on_vr})"
    );
    // Palette 3 index 114 is vivid magenta/purple-red (R, B >> G), definitely not neutral white.
    // With iris.3:505-554 1x..10x ambient ring emission boost + HDR bloom/tonemap, the glowing
    // ring stays strongly magenta (avg R, B > 1.3x G) rather than clipping to white.
    ensure!(
        sum_r > sum_g * 4 / 3 && sum_b > sum_g * 5 / 4,
        "Au Ra 0x60 ring must carry Palette 3 OptionColor hue, not white (avg R={}, G={}, B={})",
        sum_r / b_on_vl as u64,
        sum_g / b_on_vl as u64,
        sum_b / b_on_vl as u64
    );

    // 3. Yugiri c1401f0201 (material override 0x58DE06E2 golden ring with ff=0x00).
    let yugiri = CharacterCustomize {
        race: 6,
        gender: 1,
        age: 1,
        height: 50,
        tribe: 11,
        head: 200,
        hair: 1,
        skintone: 20,
        r_eye_color: 150,
        l_eye_color: 150,
        facial_features: 0x00,
        ..Default::default()
    };
    let yugiri_actor = ActorAssets::load(
        &mut game,
        &DressedCharacterLoadRequest::new(yugiri, "yugiri-c1401f0201"),
    )?;
    let yugiri_iris = yugiri_actor
        .model
        .materials
        .iter()
        .find(|m| m.shader_package_name.as_deref() == Some("iris.shpk"))
        .context("Yugiri missing iris.shpk material")?;
    ensure!(
        (yugiri_iris.iris_ring_color[0] - 0.45).abs() < 0.02
            && (yugiri_iris.iris_ring_color[1] - 0.3046).abs() < 0.02
            && (yugiri_iris.iris_ring_color[2] - 0.18).abs() < 0.02,
        "Yugiri c1401f0201 must load 0x58DE06E2 override color, got {:?}",
        yugiri_iris.iris_ring_color
    );
    ensure!(
        (yugiri_iris.iris_ring_emissive_intensity - 0.25).abs() < 0.02,
        "Yugiri emissive intensity expected ~0.25, got {}",
        yugiri_iris.iris_ring_emissive_intensity
    );
    let yugiri_px = gpu.render_face(yugiri_actor)?;
    if let Some(dir) = &shots_dir {
        save_rgba_png(&dir.join("yugiri_c1401f0201.png"), SIDE, SIDE, &yugiri_px)?;
    }

    // 4. Highlander male c0301f0101 (material override 0x58DE06E2 dark border with emissive=0.0).
    let highlander = CharacterCustomize {
        race: 1,
        gender: 0,
        age: 1,
        height: 50,
        tribe: 2,
        head: 100,
        hair: 1,
        skintone: 20,
        r_eye_color: 100,
        l_eye_color: 100,
        ..Default::default()
    };
    let highlander_actor = ActorAssets::load(
        &mut game,
        &DressedCharacterLoadRequest::new(highlander, "highlander-c0301f0101"),
    )?;
    let hl_iris = highlander_actor
        .model
        .materials
        .iter()
        .find(|m| m.shader_package_name.as_deref() == Some("iris.shpk"))
        .context("Highlander missing iris.shpk material")?;
    ensure!(
        (hl_iris.iris_ring_color[0] + hl_iris.iris_ring_color[1] + hl_iris.iris_ring_color[2]) > 0.0,
        "Highlander c0301f0101 must load non-zero 0x58DE06E2 dark border color"
    );
    ensure!(
        hl_iris.iris_ring_emissive_intensity == 0.0,
        "Highlander c0301f0101 must have emissive=0.0, got {}",
        hl_iris.iris_ring_emissive_intensity
    );
    let hl_px = gpu.render_face(highlander_actor)?;
    if let Some(dir) = &shots_dir {
        save_rgba_png(&dir.join("highlander_c0301f0101.png"), SIDE, SIDE, &hl_px)?;
    }

    // 5. Dark-skin sclera modulation (iris.1:101-109): Hyur Midlander c0101f0001
    // authors 0x1A60F60E = [0.3, 0.0], modulating white-eye brightness downward on dark skin.
    let midlander_light = CharacterCustomize {
        race: 1,
        gender: 0,
        age: 1,
        height: 50,
        tribe: 1,
        head: 0,
        hair: 1,
        skintone: 20,
        r_eye_color: 100,
        l_eye_color: 100,
        ..Default::default()
    };
    let light_actor = ActorAssets::load(
        &mut game,
        &DressedCharacterLoadRequest::new(midlander_light, "midlander-light-skin"),
    )?;
    let mid_iris = light_actor
        .model
        .materials
        .iter()
        .find(|m| m.shader_package_name.as_deref() == Some("iris.shpk"))
        .context("Midlander missing iris.shpk material")?;
    ensure!(
        (mid_iris.iris_white_eye_skin_mod[0] - 0.3).abs() < 0.02,
        "Midlander c0101f0001 must load 0x1A60F60E ~= [0.3, 0.0], got {:?}",
        mid_iris.iris_white_eye_skin_mod
    );
    let light_px = gpu.render_face(light_actor)?;
    let dark_actor = ActorAssets::load(
        &mut game,
        &DressedCharacterLoadRequest::new(
            CharacterCustomize {
                skintone: 184,
                ..midlander_light
            },
            "midlander-dark-skin",
        ),
    )?;
    let dark_px = gpu.render_face(dark_actor)?;
    if let Some(dir) = &shots_dir {
        save_rgba_png(&dir.join("midlander_light_skin.png"), SIDE, SIDE, &light_px)?;
        save_rgba_png(&dir.join("midlander_dark_skin.png"), SIDE, SIDE, &dark_px)?;
    }
    let (sclera_diff, _, _, _) =
        count_diff_in_region(&light_px, &dark_px, SIDE, 160..352, 200..300, 12);
    ensure!(
        sclera_diff > 200,
        "Dark-skin iris sclera/face comparison expected clear difference, got {sclera_diff}"
    );

    Ok(())
}
