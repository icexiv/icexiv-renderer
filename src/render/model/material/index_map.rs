//! Binding 13 contains the L0 dimensions followed by two little-endian RG pairs per word.
use super::*;

const NEUTRAL: [u8; 12] = [1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0];

fn pack(texture: &ModelTexture, limit: u64) -> Result<Vec<u8>, &'static str> {
    let (width, height) = (u32::from(texture.width), u32::from(texture.height));
    let pixels = u64::from(width) * u64::from(height);
    // Binding offset is zero. Its entire size, including the odd tail, is word aligned.
    let bytes = 8 + pixels.div_ceil(2) * 4;
    if pixels == 0 || bytes > limit {
        return Err("invalid dimensions or storage binding too large");
    }
    let size = usize::try_from(bytes).map_err(|_| "index map size overflow")?;
    if texture
        .bc
        .as_ref()
        .and_then(|bc| bc.mips.first())
        .is_some_and(|base| (base.width, base.height) != (texture.width, texture.height))
    {
        return Err("BC base level dimensions mismatch");
    }
    let rgba = texture.decoded_rgba();
    if rgba.len() as u64 != pixels * 4 {
        return Err("invalid RGBA base level");
    }
    let mut data = Vec::new();
    data.try_reserve_exact(size)
        .map_err(|_| "index map allocation failed")?;
    data.extend(width.to_le_bytes());
    data.extend(height.to_le_bytes());
    for pixel in rgba.chunks_exact(4) {
        data.extend_from_slice(&pixel[..2]);
    }
    data.resize(size, 0);
    Ok(data)
}

pub(super) fn upload(device: &wgpu::Device, texture: Option<&ModelTexture>) -> wgpu::Buffer {
    let limits = device.limits();
    let limit = limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size);
    let data = texture.and_then(|t| match pack(t, limit) {
        Ok(bytes) => Some(bytes),
        Err(reason) => {
            let message = format!(
                "ColorTable index {} ({}x{}, limit {limit} bytes): {reason}, using neutral RG",
                t.path, t.width, t.height
            );
            #[cfg(not(target_arch = "wasm32"))]
            eprintln!("{message}");
            #[cfg(target_arch = "wasm32")]
            web_sys::console::warn_1(&message.into());
            None
        }
    });
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("ColorTable index RG"),
        contents: data.as_deref().unwrap_or(&NEUTRAL),
        usage: wgpu::BufferUsages::STORAGE,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(width: u16, height: u16) -> ModelTexture {
        ModelTexture {
            path: "test_id.tex".into(),
            kind: ModelTextureKind::Index,
            cube_mips: Vec::new(),
            texel_layout: Default::default(),
            width,
            height,
            array_size: 1,
            array_layer_height: height,
            rgba: (0..u32::from(width) * u32::from(height))
                .flat_map(|i| [i as u8, (i >> 8) as u8, 17, 255])
                .collect(),
            rgba_f32: None,
            bc: None,
        }
    }

    #[test]
    fn rg_words_are_tightly_packed_across_rows_and_zero_padded() {
        assert_eq!(pack(&map(1, 1), 12).unwrap(), NEUTRAL);
        for (w, h) in [(3, 3), (3, 2), (256, 256)] {
            let texture = map(w, h);
            let n = usize::from(w) * usize::from(h);
            let bytes = 8 + 4 * n.div_ceil(2);
            let data = pack(&texture, bytes as u64).unwrap();
            assert_eq!(data.len(), bytes);
            assert_eq!(data[..4], u32::from(w).to_le_bytes());
            assert_eq!(data[4..8], u32::from(h).to_le_bytes());
            for (i, pair) in data[8..8 + n * 2].chunks_exact(2).enumerate() {
                assert_eq!(pair, (i as u16).to_le_bytes());
            }
            assert!(data[8 + n * 2..].iter().all(|&b| b == 0));
            assert!(pack(&texture, bytes as u64 - 1).is_err());
        }
    }

    #[test]
    fn reject_empty_truncated_and_oversized_maps_before_upload() {
        let mut texture = map(0, 0);
        assert!(pack(&texture, 12).is_err());
        texture.width = 1;
        texture.height = 1;
        assert!(pack(&texture, 12).is_err());
        texture.width = u16::MAX;
        texture.height = u16::MAX;
        assert!(pack(&texture, u32::MAX.into()).is_err());
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    #[test]
    fn index_buffer_matches_rgba8_nearest_repeat_l0() -> anyhow::Result<()> {
        crate::render::test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
        let adapter =
            pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Index L0 reference"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl")),
                    r#"
@group(0) @binding(30) var reference_map: texture_2d<f32>;
@group(0) @binding(31) var point_repeat: sampler;
@group(0) @binding(32) var<storage, read_write> errors: array<atomic<u32>, 4>;

@compute @workgroup_size(8, 8)
fn compare_index(@builtin(global_invocation_id) id: vec3<u32>) {
    // All byte pairs at texel centers, exact edges and multiple repeat periods.
    let uv = (vec2<f32>(id.xy) + select(0.5, 0., id.z == 1u)) / 256.
        + array<vec2<f32>, 3>(vec2<f32>(0.), vec2<f32>(0., 1.), vec2<f32>(-3., 4.))[id.z];
    let old = textureSampleLevel(reference_map, point_repeat, uv, 0.).rg;
    let rg = index_rg(uv);
    if any(rg != vec2<u32>(round(old * 255.))) { atomicAdd(&errors[0], 1u); }
    if any(index_unorm(rg) != old) { atomicAdd(&errors[1], 1u); }
    let blend = decode_index(rg, 16.);
    let a = 2u * u32(floor((old.r * 255. + 8.) / 17.));
    if blend.a != a || blend.b != a + 1u || blend.weight != 1. - old.g {
        atomicAdd(&errors[2], 1u);
    }
    if decode_index(rg, 8.).a != 2u * u32(floor(old.r * 7. + 0.5)) {
        atomicAdd(&errors[3], 1u);
    }
}"#
                )
                .into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader,
            entry_point: Some("compare_index"),
            compilation_options: Default::default(),
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        let errors = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut cache = SharedTextureCache::default();
        let mut oversized = map(0, 0);
        oversized.width = u16::MAX;
        oversized.height = u16::MAX;
        let textures = [map(256, 256), map(17, 15), oversized];
        let neutral = map(1, 1);
        let mut local = MaterialTextureCache::new(&mut cache);
        for index in [Some(0), Some(1), Some(2), None] {
            let t = match index {
                Some(i @ 0..=1) => &textures[i],
                _ => &neutral,
            };
            let texture = create_unmipped_model_texture(
                &device,
                &queue,
                "reference index",
                t,
                wgpu::TextureFormat::Rgba8Unorm,
            );
            let buffer = local.index_buffer(&device, &textures, index);
            let view = texture.create_view(&Default::default());
            let reference = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 30,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 31,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 32,
                        resource: errors.as_entire_binding(),
                    },
                ],
            });
            let packed = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(1),
                entries: &[wgpu::BindGroupEntry {
                    binding: 13,
                    resource: buffer.as_entire_binding(),
                }],
            });
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &reference, &[]);
            pass.set_bind_group(1, &packed, &[]);
            pass.dispatch_workgroups(32, 32, 3);
        }
        let maps = local.finish();
        let bytes = 8 + 256 * 256 * 2 + 8 + (17u64 * 15).div_ceil(2) * 4 + 2 * 12;
        assert_eq!(cache.live_usage(), (4, bytes));
        let mut next = MaterialTextureCache::new(&mut cache);
        let _ = next.index_buffer(&device, &textures, Some(0));
        let fallback = next.index_buffer(&device, &textures, None);
        assert_eq!(fallback, next.index_buffer(&device, &textures, Some(99)));
        let reused = next.finish();
        assert_eq!(
            (cache.hits, cache.misses, cache.uploaded_bytes),
            (2, 4, bytes)
        );
        drop((maps, reused));
        assert_eq!(cache.live_usage(), (0, 0));
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &errors.slice(..), move |r| {
            tx.send(r.map(|b| b.to_vec())).unwrap();
        });
        device.poll(wgpu::PollType::wait_indefinitely())?;
        let bytes = rx.recv()??;
        let counts = bytemuck::cast_slice::<u8, u32>(&bytes);
        eprintln!("Index mismatches [bytes, unorm, 16 pairs, 8 pairs] {counts:?}");
        assert_eq!(counts, [0; 4]);
        Ok(())
    }
}
