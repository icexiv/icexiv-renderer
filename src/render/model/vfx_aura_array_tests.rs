use super::*;
use crate::assets::{VfxAuraTextureArrayRgba, VfxTextureMipRgba, VfxTextureRgba};

fn texture(value: u8) -> VfxTextureRgba {
    VfxTextureRgba {
        width: 4,
        height: 2,
        rgba: vec![value; 32],
        mips: vec![
            VfxTextureMipRgba {
                width: 2,
                height: 1,
                rgba: vec![value + 1; 8],
            },
            VfxTextureMipRgba {
                width: 1,
                height: 1,
                rgba: vec![value + 2; 4],
            },
        ],
        source_mip_count: 3,
        ..Default::default()
    }
}

fn packed() -> VfxAuraTextureArrayRgba {
    let tc2 = texture(10);
    let td = texture(20);
    VfxAuraTextureArrayRgba::pack([Some(&tc2), None, Some(&td)]).unwrap()
}

#[test]
fn aura_upload_validates_slot_order_mips_and_device_limits() {
    let valid = packed();
    let limits = wgpu::Limits::downlevel_defaults();
    assert_eq!(validate_vfx_aura_texture_array(&valid, &limits), Ok(2));

    let mut invalid = valid.clone();
    invalid.slot_layers = [Some(1), None, Some(0)];
    assert_eq!(
        validate_vfx_aura_texture_array(&invalid, &limits),
        Err(VfxAuraTextureUploadError::InvalidLayout)
    );
    invalid = valid.clone();
    invalid.mips[1].rgba.pop();
    assert_eq!(
        validate_vfx_aura_texture_array(&invalid, &limits),
        Err(VfxAuraTextureUploadError::InvalidLayout)
    );
    let mut limited = limits;
    limited.max_texture_dimension_2d = 2;
    assert_eq!(
        validate_vfx_aura_texture_array(&valid, &limited),
        Err(VfxAuraTextureUploadError::DeviceLimitExceeded)
    );
}

#[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
#[test]
#[ignore = "requires a native GPU adapter"]
fn aura_upload_preserves_each_layer_and_authored_mip() {
    crate::render::test_support::require_gpu_test_opt_in().expect("explicit native GPU test opt-in");
    pollster::block_on(async {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions::default())
            .await
            .expect("native adapter");
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
                ..Default::default()
            })
            .await
            .expect("native device");
        let packed = packed();
        let uploaded = create_vfx_aura_texture_array(&device, &queue, &packed).unwrap();
        assert_eq!(uploaded.slot_layers, [Some(0), None, Some(2)]);
        for (mip, level) in packed.mips.iter().enumerate() {
            let layer_size = (level.width * level.height * 4) as usize;
            for layer in 0..3 {
                let readback = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Aura layer readback"),
                    size: 256 * level.height as u64,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                });
                let mut encoder =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("Aura layer readback encoder"),
                    });
                encoder.copy_texture_to_buffer(
                    wgpu::TexelCopyTextureInfo {
                        texture: &uploaded.texture,
                        mip_level: mip as u32,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyBufferInfo {
                        buffer: &readback,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(256),
                            rows_per_image: Some(level.height),
                        },
                    },
                    wgpu::Extent3d {
                        width: level.width,
                        height: level.height,
                        depth_or_array_layers: 1,
                    },
                );
                let submission = queue.submit(std::iter::once(encoder.finish()));
                let slice = readback.slice(..);
                let (sender, receiver) = std::sync::mpsc::channel();
                slice.map_async(wgpu::MapMode::Read, move |result| {
                    let _ = sender.send(result);
                });
                device
                    .poll(wgpu::PollType::Wait {
                        submission_index: Some(submission),
                        timeout: None,
                    })
                    .expect("readback poll");
                receiver
                    .recv()
                    .expect("readback callback")
                    .expect("map readback");
                let mapped = slice.get_mapped_range();
                for row in 0..level.height as usize {
                    let source_layer = match layer {
                        0 => Some(0),
                        1 => None,
                        _ => Some(1),
                    };
                    let source = source_layer.map(|source_layer| {
                        &level.rgba[source_layer * layer_size + row * level.width as usize * 4
                            ..source_layer * layer_size + (row + 1) * level.width as usize * 4]
                    });
                    let target = &mapped[row * 256..row * 256 + level.width as usize * 4];
                    if let Some(source) = source {
                        assert_eq!(target, source, "mip {mip}, layer {layer}, row {row}");
                    } else {
                        assert!(target.iter().all(|value| *value == 255));
                    }
                }
                drop(mapped);
                readback.unmap();
            }
        }

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Aura array sampling test"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var aura: texture_2d_array<f32>;
@group(0) @binding(1) var aura_sampler: sampler;
@group(0) @binding(2) var<storage, read_write> result: array<vec4<f32>, 9>;

@compute @workgroup_size(1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let layer = i32(id.x % 3u);
    let mip = f32(id.x / 3u);
    result[id.x] = textureSampleLevel(aura, aura_sampler, vec2<f32>(0.5, 0.5), layer, mip);
}
"#
                .into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("Aura array sampling test pipeline"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Aura array sampling output"),
            size: 9 * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Aura array sampling readback"),
            size: 9 * 16,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Aura array sampling test bind group"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&uploaded.view),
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
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Aura array sampling test encoder"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("Aura array sampling test pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(9, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, 9 * 16);
        let submission = queue.submit(std::iter::once(encoder.finish()));
        let slice = readback.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .expect("sample poll");
        receiver
            .recv()
            .expect("sample callback")
            .expect("map samples");
        let samples = slice.get_mapped_range();
        for mip in 0..3 {
            for layer in 0..3 {
                let offset = (mip * 3 + layer) * 16;
                let value = f32::from_le_bytes(samples[offset..offset + 4].try_into().unwrap());
                let expected = if layer == 1 {
                    1.0
                } else {
                    (if layer == 0 { 10 } else { 20 } + mip) as f32 / 255.0
                };
                assert!((value - expected).abs() < 1e-6, "mip {mip}, layer {layer}");
            }
        }
        drop(samples);
        readback.unmap();

        let face_texture = create_mipped_rgba_texture(
            &device,
            &queue,
            "face decal array-slot test",
            1,
            1,
            &[128, 64, 32, 255],
            RgbaMipSemantic::SrgbColor,
        );
        let face_view = face_texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let face_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("face decal array-slot test bind group"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&face_view),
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
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("face decal array-slot test encoder"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("face decal array-slot test pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &face_group, &[]);
            pass.dispatch_workgroups(1, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, 16);
        let submission = queue.submit(std::iter::once(encoder.finish()));
        let slice = readback.slice(..16);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: None,
            })
            .expect("face decal sample poll");
        receiver
            .recv()
            .expect("face decal sample callback")
            .expect("map face decal sample");
        let samples = slice.get_mapped_range();
        for (channel, srgb) in [128, 64, 32].into_iter().enumerate() {
            let value =
                f32::from_le_bytes(samples[channel * 4..channel * 4 + 4].try_into().unwrap());
            // Hardware sRGB decoders approximate the transfer function. The
            // decoded sample must round-trip to the exact authored UNORM8 code.
            assert_eq!(linear_to_srgb_byte(value), srgb, "face decal channel {channel}: sampled {value}");
        }
        drop(samples);
        readback.unmap();
    });
}
