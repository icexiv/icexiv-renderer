//! Controlled C012s on Stone's real shared hand effect, through the compositor.
use anyhow::{Result, ensure};
use icexiv_renderer::assets::{Resource, SqPackResource};
use icexiv_renderer::prelude::{Assets, EntitySpec, Renderer, Scene};
use icexiv_renderer::scene::{prop::PropAssets, timeline::ActionPlayer};
#[path = "support/viewport.rs"]
mod viewport;
use serde_json::json;
use viewport::Viewport;
use wgpu as w;

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn c012_shared_asset_pixels() -> Result<()> {
    with_compositor(TextureBudget::Adapter, check_action_pixels)
}

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn dissolve_at_webgpu_texture_limits() -> Result<()> {
    with_compositor(TextureBudget::Minimum, |game, player, pixels| {
        action_dissolve::check(game, player, pixels)
    })
}

#[test]
#[ignore = "requires XIV_GAME_DIR and native wgpu"]
fn simultaneous_aura_and_dissolve_at_both_budgets() -> Result<()> {
    let limited = with_compositor(TextureBudget::Minimum, action_dissolve::combined)?;
    let reference = with_compositor(
        TextureBudget::IndependentDissolve,
        action_dissolve::combined,
    )?;
    ensure!(
        limited.len() == reference.len(),
        "both binding budgets must render every frame"
    );
    for (index, (actual, expected)) in limited.iter().zip(reference).enumerate() {
        let different = actual
            .chunks_exact(4)
            .zip(expected.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        ensure!(
            different == 0,
            "Aura/Dissolve overlap changed {different} pixels with the binding budget at sample {index}"
        );
    }
    Ok(())
}

enum TextureBudget {
    Adapter,
    Minimum,
    IndependentDissolve,
}

fn with_compositor<T>(
    budget: TextureBudget,
    check: impl FnOnce(&mut SqPackResource, &mut Viewport, &dyn Fn() -> Result<Vec<u8>>) -> Result<T>,
) -> Result<T> {
    let mut game = SqPackResource::from_existing(&std::env::var("XIV_GAME_DIR")?);
    let instance = w::Instance::new(w::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let mut limits = icexiv_renderer::render::Renderer::required_limits(adapter.limits());
    match budget {
        TextureBudget::Adapter => (),
        TextureBudget::Minimum => {
            limits.max_sampled_textures_per_shader_stage = 16;
            limits.max_samplers_per_shader_stage = 16;
        }
        TextureBudget::IndependentDissolve => {
            // This native-only reference opts into the independent texture bindings.
            ensure!(adapter.limits().max_sampled_textures_per_shader_stage >= 18
                && adapter.limits().max_samplers_per_shader_stage >= 17,
                "the reference requires a GPU with at least 18 sampled textures and 17 samplers");
            limits.max_sampled_textures_per_shader_stage = 18;
            limits.max_samplers_per_shader_stage = 17;
        }
    }
    let (dev, queue) = pollster::block_on(adapter.request_device(&w::DeviceDescriptor {
        required_limits: limits,
        ..Default::default()
    }))?;
    let format = w::TextureFormat::Rgba8UnormSrgb;
    let size = w::Extent3d {
        width: 128,
        height: 128,
        depth_or_array_layers: 1,
    };
    let target = dev.create_texture(&w::TextureDescriptor {
        label: None,
        size,
        format,
        mip_level_count: 1,
        sample_count: 1,
        dimension: w::TextureDimension::D2,
        view_formats: &[],
        usage: w::TextureUsages::COPY_SRC | w::TextureUsages::RENDER_ATTACHMENT,
    });
    let view = target.create_view(&Default::default());
    let mut player = Viewport {
        scene: Scene::new(),
        assets: Assets::new(),
        renderer: Renderer::new(dev.clone(), queue.clone(), format, Default::default())?,
        target: &view,
        size: [128; 2],
    };
    let read_pixels = || -> Result<Vec<u8>> {
        let buffer = dev.create_buffer(&w::BufferDescriptor {
            label: None,
            size: 128 * 128 * 4,
            usage: w::BufferUsages::COPY_DST | w::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut cmd = dev.create_command_encoder(&Default::default());
        cmd.copy_texture_to_buffer(
            target.as_image_copy(),
            w::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: w::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(512),
                    rows_per_image: Some(128),
                },
            },
            size,
        );
        let index = queue.submit([cmd.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(w::MapMode::Read, move |v| tx.send(v).unwrap());
        dev.poll(w::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })?;
        rx.recv()??;
        Ok(buffer.slice(..).get_mapped_range().to_vec())
    };
    check(&mut game, &mut player, &read_pixels)
}

fn check_action_pixels(
    game: &mut SqPackResource,
    player: &mut Viewport,
    read_pixels: &dyn Fn() -> Result<Vec<u8>>,
) -> Result<()> {
    let owner = PropAssets::load(game, 17180398476, false)?;
    let owner = player
        .scene
        .spawn(&mut player.assets, EntitySpec::default(), owner)?;
    player.scene.set_resident_enabled(owner, false)?;
    let mut render = |colors: [[f32; 4]; 2],
                      revised: [f32; 3],
                      clip_near: bool|
     -> Result<Vec<u8>> {
        player.scene.reset();
        let events = colors.iter().enumerate().map(|(i, color)| json!({
            "avfx":"vfx/common/eff/cmcn_shoot1c.avfx", "chain":[{"tmb":"test","actor":0,"track":0,"command":1,
            "actor_start":0,"track_start":0,"start":0,"duration":60,"ability_delay":0}],
            "targets":[{"origin":1,"kind":i+1,"id":-1},{"origin":2,"kind":0,"id":-1}],
            "color":color,"visibility":0,"scale":[1,1,1],"rotation_radians":[0,0,0],"position":[0,0,0]
        })).collect::<Vec<_>>();
        let mut reads = 0;
        let (action, draw) = ActionPlayer::load(
            serde_json::from_value(json!(events))?,
            serde_json::from_str(include_str!("../examples/stone-preview.json"))?,
            |path| {
                let mut bytes = game.read(path)?;
                if path.ends_with(".avfx") {
                    reads += 1;
                    // Adjust the root settings on the copy used for this draw.
                    let mut pos = 8;
                    let mut found = 0;
                    while pos + 8 <= bytes.len() {
                        let len = u32::from_le_bytes(bytes[pos + 4..pos + 8].try_into()?) as usize;
                        if clip_near && &bytes[pos..pos + 4] == b"tSOb" {
                            bytes[pos + 8] = 1;
                        }
                        for (axis, key) in [b"RvR\0", b"GvR\0", b"BvR\0"].iter().enumerate() {
                            if &bytes[pos..pos + 4] == *key {
                                ensure!(len == 4);
                                bytes[pos + 8..pos + 12]
                                    .copy_from_slice(&revised[axis].to_le_bytes());
                                found += 1;
                            }
                        }
                        pos += 8 + len.next_multiple_of(4);
                    }
                    ensure!(found == 3);
                    if clip_near {
                        for (tag, distance) in [(b"BCN\0", 1000.0f32), (b"ECN\0", 1100.0)] {
                            bytes.extend_from_slice(tag);
                            bytes.extend_from_slice(&4u32.to_le_bytes());
                            bytes.extend_from_slice(&distance.to_le_bytes());
                        }
                        let len = u32::try_from(bytes.len() - 8)?;
                        bytes[4..8].copy_from_slice(&len.to_le_bytes());
                    }
                }
                Ok(bytes)
            },
        )?;
        assert_eq!(reads, 1);
        player.scene.play_action(owner, action, draw)?;
        for tick in 0..=24 {
            player.draw(0.65, 0.35, 3.2, if tick == 0 { 0. } else { 1. / 60. }, true)?;
        }
        assert_eq!(
            player
                .scene
                .action_mut(owner)
                .unwrap()
                .active_occurrences()
                .count(),
            2
        );
        read_pixels()
    };
    let white = [1.; 4];
    let clear = [1., 1., 1., 0.];
    let tint = [2., 0.25, 0., 1.];
    let unit = [1.; 3];
    let blank = render([clear; 2], unit, false)?;
    let both = render([white; 2], unit, false)?;
    let left = render([white, clear], unit, false)?;
    let right = render([clear, white], unit, false)?;
    let different = |a: &[u8], b: &[u8]| {
        a.chunks_exact(4)
            .zip(b.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count()
    };
    for (a, b) in [
        (&blank, &left),
        (&blank, &right),
        (&both, &left),
        (&both, &right),
        (&left, &right),
    ] {
        assert!(different(a, b) > 16);
    }
    assert_eq!(
        render([white; 2], unit, true)?,
        blank,
        "near-clipped action"
    );
    let tinted = render([tint; 2], unit, false)?;
    assert!(different(&both, &tinted) > 16);
    assert_eq!(
        different(&tinted, &render([white; 2], [2., 0.25, 0.], false)?),
        0
    );
    assert_eq!(
        different(
            &render([[0., 0., 0., 1.]; 2], unit, false)?,
            &render([white; 2], [0.; 3], false)?
        ),
        0
    );
    let half = render([[1., 1., 1., 0.5]; 2], unit, false)?;
    assert!(different(&both, &half) > 16 && different(&blank, &half) > 16);
    action_aura::check(game, player, owner, read_pixels)?;
    player.scene.remove_entity(owner)?;
    action_dissolve::check(game, player, read_pixels)?;
    Ok(())
}

#[path = "support/action_aura.rs"]
mod action_aura;

#[path = "support/action_dissolve.rs"]
mod action_dissolve;
