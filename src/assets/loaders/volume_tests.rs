
use super::*;
use crate::assets::{Resource, SqPackResource};

#[test]
fn retail_volume_all_texels_and_mips_sample_exactly() -> anyhow::Result<()> {
    crate::render::test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    for (path, mips, depth) in [
        ("bgcommon/nature/sky/texture/sky_387.tex", 6, 2),
        ("common/graphics/texture/-caustics.tex", 1, 32),
    ] {
        let bytes = game.read(path)?;
        let view = pollster::block_on(load_volume_texture(
            &SyncResource::new(&mut game),
            path,
            &device,
            &queue,
        ))?;
        let actual = sample_mips(&device, &queue, view, mips, depth)?;
        let expected: Vec<u8> = if depth == 2 {
            assert_eq!(bytes.len(), 2476);
            bytes[80..]
                .chunks_exact(4)
                .flat_map(|p| [p[2], p[1], p[0], p[3]])
                .collect()
        } else {
            assert_eq!(bytes.len(), 80 + 256 * 256 * 32);
            assert_eq!(
                bytes[80..]
                    .chunks_exact(256 * 256)
                    .collect::<std::collections::HashSet<_>>()
                    .len(),
                32
            );
            bytes[80..].iter().flat_map(|&l| [l, l, l, 255]).collect()
        };
        assert!(actual == expected, "GPU RGBA mismatch for {path}");
        if let Some(dir) = std::env::var_os("XIV_PIPELINE_IMAGES") {
            let path = std::path::Path::new(&dir);
            if depth == 2 {
                image::save_buffer(
                    path.join("volume-slices.png"),
                    &actual[..2048],
                    8,
                    64,
                    image::ColorType::Rgba8,
                )?;
            } else {
                let mut strip = Vec::new();
                for z in [0, 15, 31] {
                    strip.extend_from_slice(&actual[z * 262144..(z + 1) * 262144]);
                }
                image::save_buffer(
                    path.join("caustics-slices.png"),
                    &strip,
                    256,
                    768,
                    image::ColorType::Rgba8,
                )?;
            }
        }
    }
    Ok(())
}

fn sample_mips(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    view: wgpu::TextureView,
    mips: u32,
    depth: u32,
) -> anyhow::Result<Vec<u8>> {
    let texture = view.texture();
    let output_bytes = (0..mips)
        .map(|level| {
            let extent = texture
                .size()
                .mip_level_size(level, wgpu::TextureDimension::D3);
            4 * u64::from(extent.width)
                * u64::from(extent.height)
                * u64::from(extent.depth_or_array_layers)
        })
        .sum();
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("volume sample probe"),
            source: wgpu::ShaderSource::Wgsl(r#"
                @group(0) @binding(0) var volume: texture_3d<f32>;
                @group(0) @binding(1) var s: sampler;
                @group(0) @binding(2) var<storage, read_write> pixels: array<u32>;
                @compute @workgroup_size(1)
                fn probe(@builtin(global_invocation_id) id: vec3<u32>) {
                    let level = id.x;
                    var base = 0u;
                    for (var i = 0u; i < level; i++) {
                        let dims = textureDimensions(volume, i);
                        base += dims.x * dims.y * dims.z;
                    }
                    let size = textureDimensions(volume, level);
                    let z = id.z; let y = id.y;
                    if z < size.z && y < size.y {
                        base += size.x * (size.y * z + y);
                        for (var x = 0u; x < size.x; x++) {
                            let uvw = (vec3<f32>(vec3(x,y,z)) + 0.5) / vec3<f32>(size);
                            pixels[base] = pack4x8unorm(textureSampleLevel(volume, s, uvw, f32(level)));
                            base++;
                        }
                    }
                }
            "#.into()),
        });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("probe"),
        compilation_options: Default::default(),
        cache: None,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: output_bytes,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let sampler = device.create_sampler(&Default::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: output.as_entire_binding(),
            },
        ],
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(mips, texture.height(), depth);
    }
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    wgpu::util::DownloadBuffer::read_buffer(device, queue, &output.slice(..), move |r| {
        tx.send(r.map(|buf| buf.to_vec())).unwrap();
    });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    Ok(rx.recv()??)
}
