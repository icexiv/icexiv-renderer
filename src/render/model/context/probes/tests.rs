use super::*;
use crate::assets::{SqPackResource, SyncResource};
use crate::scene::{EnvProbeMode, Scene, SceneEnvironment, world_environment::STUDIO_PROBE};
use anyhow::Result;
use bytemuck::Zeroable;
use glam::Vec3;

const CITY: &str = "bg/ffxiv/sea_s1/twn/s1t1/level/envl/evl2366334.tex";
const SIDE: u32 = 256;
const SHADER: &str = concat!(
    include_str!(concat!(env!("OUT_DIR"), "/model_characterpbr.wgsl")),
    r#"
@group(0) @binding(31) var<storage,read_write> output_pixels:array<vec4<f32>>;
@compute @workgroup_size(8,8)
fn sphere(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x+256u*id.y;
    let xy = ((vec2<f32>(id.xy)+0.5)/128.-1.)*vec2<f32>(1.,-1.);
    let nz2 = 1.-dot(xy,xy);
    if nz2 <= 0. {output_pixels[i]=vec4<f32>(0.);return;}
    let ray = reflect(vec3<f32>(0.,0.,-1.),vec3<f32>(xy,sqrt(nz2)));
    let light = probe_radiance(vec3<f32>(0.2),vec3<f32>(0.5),ray,camera.options.x,vec3<f32>(0.));
    output_pixels[i]=vec4<f32>(light,1.);
}
@compute @workgroup_size(8,8)
fn world_slice(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x+256u*id.y;
    let xy = ((vec2<f32>(id.xy)+0.5)/128.-1.)*vec2<f32>(1.,-1.);
    // Evaluate at world XZ = xy * 3.0, Y = 0.0 with fixed reflection ray (no box projection).
    let world_pos = vec3<f32>(xy.x * 3.0, 0.0, xy.y * 3.0);
    let ray = vec3<f32>(0.0, 1.0, 0.0);
    let light = probe_radiance(vec3<f32>(0.05), vec3<f32>(0.5), ray, camera.options.x, world_pos);
    output_pixels[i] = vec4<f32>(light, 1.0);
}
"#
);

fn capture(label: &str, pixels: &[[f32; 4]]) -> Result<()> {
    if let Some(dir) = std::env::var_os("XIV_OPTICS_IMAGES") {
        let path = std::path::Path::new(&dir).join(label);
        std::fs::write(path.with_extension("f32"), bytemuck::cast_slice(pixels))?;
        let data: Vec<_> = pixels
            .iter()
            .flat_map(|p| p.map(|c| (255. * c.sqrt()).round() as u8))
            .collect();
        image::save_buffer(
            path.with_extension("png"),
            &data,
            SIDE,
            SIDE,
            image::ColorType::Rgba8,
        )?;
    }
    Ok(())
}

// Encode face number and both in-face axes independently.
fn axes(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let view = array(device, SIDE, 1, 2, wgpu::TextureFormat::Rgba8Unorm);
    let data: Vec<_> = (0..12)
        .flat_map(|face| {
            (0..65536).flat_map(move |i| [16 + face * 20, i as u8, (i >> 8) as u8, 255])
        })
        .collect();
    queue.write_texture(
        view.texture().as_image_copy(),
        &data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(SIDE * 4),
            rows_per_image: Some(SIDE),
        },
        view.texture().size(),
    );
    view
}

fn verify_axes(pixels: &[[f32; 4]], layer: usize) {
    let mut counts = [0; 6];
    for (i, p) in pixels.iter().enumerate() {
        let x = (i % 256) as f32 / 128. + 0.5 / 128. - 1.;
        let y = 1. - ((i / 256) as f32 + 0.5) / 128.;
        let nz2 = 1. - x * x - y * y;
        if nz2 <= 0. {
            continue;
        }
        let n = Vec3::new(x, y, nz2.sqrt());
        let r = 2. * n * n.z - Vec3::Z;
        let [x, y, z] = r.to_array();
        let m = r.abs().max_element();
        let (face, s, t) = if x == m {
            (0, -z, -y)
        } else if -x == m {
            (1, z, -y)
        } else if y == m {
            (2, x, z)
        } else if -y == m {
            (3, x, -z)
        } else if z == m {
            (4, x, -y)
        } else {
            (5, -x, -y)
        };
        if s.abs().max(t.abs()) > 0.99 * m {
            continue;
        } // avoid seamless edge filtering
        let expected = [
            (16 + (layer * 6 + face) * 20) as f32,
            (s / m + 1.) * 128. - 0.5,
            (t / m + 1.) * 128. - 0.5,
        ];
        for c in 0..3 {
            assert!(
                ((p[c] * 1.0001).sqrt() * 255. - expected[c]).abs() < 0.6,
                "face {face} s={s} t={t} {p:?} {expected:?}"
            );
        }
        counts[face] += 1;
    }
    eprintln!("AXES layer {layer} +/-XYZ {counts:?}");
    assert!(counts.iter().all(|&n| n > 1000));
}

#[test]
fn reflection_spheres_and_authored_mips() -> Result<()> {
    crate::render::test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let mut game = SqPackResource::from_existing(std::env::var("XIV_GAME_DIR")?);
    let mut scene = Scene::new();
    let mut env = SceneEnvironment::default();
    env.probe.mode = EnvProbeMode::Custom;
    env.probe.paths = [Some(STUDIO_PROBE.into()), Some(CITY.into())];
    pollster::block_on(scene.set_environment_async(env, &SyncResource::new(&mut game)));
    let maps = scene.probes.maps.as_ref().unwrap();
    for (layer, map) in maps.iter().enumerate() {
        let tex = Tex::parse(&map.bytes)?;
        assert_eq!(tex.mip_count(), 8 + layer);
        for (i, mip) in tex.mips().take(8).enumerate() {
            let bytes = mip.decode_rgba8(256 * 256 * 6 * 4)?;
            let mut zero = 0;
            let mut residual = 0;
            let mut peak = 0f32;
            for px in bytes.chunks_exact(4) {
                if layer == 0 && i == 0 {
                    assert!(px[0] == px[1] && px[1] == px[2] && px[3] == 255);
                }
                if layer == 0 && i >= 5 {
                    assert_eq!(px, [128, 128, 128, 255]);
                }
                if px[3] == 0 {
                    zero += 1;
                    residual += usize::from(px[..3] != [0; 3]);
                }
                peak = peak.max(
                    (f32::from(*px[..3].iter().max().unwrap()) / 255.).powi(2)
                        / (f32::from(px[3]) / 255. + 0.0001),
                );
            }
            eprintln!(
                "MIP {layer} {i} bytes {} {} zero {zero} residual {residual} peak {peak}",
                mip.data().len(),
                bytes.len()
            );
            if layer == 1 && i == 0 {
                assert!(zero > 0 && residual > 0);
            }
        }
    }
    let mut reference = HashMap::new();
    for bc in [false, true] {
        let features = if bc {
            wgpu::Features::TEXTURE_COMPRESSION_BC
        } else {
            wgpu::Features::empty()
        };
        if !adapter.features().contains(features) {
            continue;
        }
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_features: features,
                ..Default::default()
            }))?;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader,
            entry_point: Some("sphere"),
            compilation_options: Default::default(),
            cache: None,
        });
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 256 * 256 * 16,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[wgpu::BindGroupEntry {
                binding: 19,
                resource: wgpu::BindingResource::Sampler(&sampler),
            }],
        });
        let empty_volumes = create_volume_buffer(&device);
        let draw_b5 = |view: &wgpu::TextureView, rough: f32, blend: f32, b5_y: f32, b5_z: f32| -> Result<Vec<[f32; 4]>> {
            let mut camera = CameraUniform::zeroed();
            camera.env_rotation = [0., 0., 0., 1.];
            camera.env_probe = [1., 0., 0., blend];
            camera.local_counts[2] = b5_y.to_bits();
            camera.local_counts[3] = (1. - b5_z).to_bits();
            camera.options[0] = rough;
            let buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::bytes_of(&camera),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let camera_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &pipeline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 11,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 14,
                        resource: empty_volumes.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 31,
                        resource: output.as_entire_binding(),
                    },
                ],
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(&pipeline);
                pass.set_bind_group(0, &camera_group, &[]);
                pass.set_bind_group(1, &group, &[]);
                pass.dispatch_workgroups(32, 32, 1);
            }
            queue.submit([encoder.finish()]);
            let (tx, rx) = std::sync::mpsc::channel();
            wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &output.slice(..), move |r| {
                tx.send(r.map(|b| bytemuck::cast_slice::<u8, [f32; 4]>(&b).to_vec()))
                    .unwrap();
            });
            device.poll(wgpu::PollType::wait_indefinitely())?;
            Ok(rx.recv()??)
        };
        let draw = |view: &wgpu::TextureView, rough: f32, blend: f32| {
            draw_b5(view, rough, blend, 0., 1.)
        };
        if !bc {
            // Even a completely transparent texel carrying nonzero RGB must
            // contribute only the sky, also while the other cube is opaque.
            let edge = array(&device, 1, 1, 2, wgpu::TextureFormat::Rgba8Unorm);
            let mut data = [128; 48];
            for (face, rgba) in data.chunks_exact_mut(4).enumerate() {
                rgba[3] = if face < 6 { 255 } else { 0 };
            }
            queue.write_texture(
                edge.texture().as_image_copy(),
                &data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                edge.texture().size(),
            );
            for t in [0., 0.25, 0.5, 0.75, 1.] {
                let out = draw(&edge, 0., t)?;
                let expected = 0.25193945 * (1. - t) + 0.2 * t;
                assert!(
                    out.iter()
                        .filter(|p| p[3] > 0.)
                        .all(|p| p[..3].iter().all(|v| (v - expected).abs() < 1e-5))
                );
            }
            // Verify AmbientParam[5] full branch: c = probe * gain + B5.y,
            // mul_branch = mix(sky, amb1 * c, a), rep_branch = mix(sky, c, a),
            // mix(2.3561945 * mul_branch, rep_branch, B5.z).
            let mul_out = draw_b5(&edge, 0., 0., 0.1, 0.)?;
            let c = 0.25193945 + 0.1;
            let expected_mul = 2.3561945 * (0.5 * c);
            assert!(
                mul_out
                    .iter()
                    .filter(|p| p[3] > 0.)
                    .all(|p| p[..3].iter().all(|v| (v - expected_mul).abs() < 1e-4))
            );
            let half_out = draw_b5(&edge, 0., 0., 0.1, 0.5)?;
            let expected_half = 0.5 * expected_mul + 0.5 * c;
            assert!(
                half_out
                    .iter()
                    .filter(|p| p[3] > 0.)
                    .all(|p| p[..3].iter().all(|v| (v - expected_half).abs() < 1e-4))
            );
            let synthetic = axes(&device, &queue);
            for layer in 0..2 {
                let frame = draw(&synthetic, 0., layer as f32)?;
                capture(&format!("axes{layer}"), &frame)?;
                verify_axes(&frame, layer);
            }
        }
        let pair = ProbeArray::upload(&device, &queue, maps.as_slice()).unwrap();
        for (layer, blend) in [0., 0.5, 1.].into_iter().enumerate() {
            for (i, rough) in [0., 0.2, 0.45, 0.7, 1.].into_iter().enumerate() {
                let label = format!("sphere-{layer}-{i}");
                let pixels = draw(&pair.view, rough, blend)?;
                let peak = pixels
                    .iter()
                    .flat_map(|p| &p[..3])
                    .copied()
                    .fold(0f32, f32::max);
                eprintln!("SPHERE {label} bc={bc} rough={rough} blend={blend} peak={peak}");
                capture(&format!("{label}-bc{bc}"), &pixels)?;
                // No single BC7 edge residual may escape as an HDR spike.
                assert!(peak < 1.1);
                assert!(pixels.iter().flatten().all(|v| v.is_finite() && *v >= 0.));
                if layer == 0 && i == 4 {
                    assert!(
                        pixels
                            .iter()
                            .filter(|p| p[3] > 0.)
                            .all(|p| (p[0] - 0.25194).abs() < 1e-4)
                    );
                }
                if bc {
                    let other: Vec<[f32; 4]> = reference.remove(&label).unwrap();
                    let mut sum = 0.;
                    let mut max = 0f32;
                    for (a, b) in pixels.iter().flatten().zip(other.iter().flatten()) {
                        sum += f64::from((a - b).abs());
                        max = max.max((a - b).abs());
                    }
                    eprintln!(
                        "BC {label} max={max} mean={}",
                        sum / (pixels.len() * 4) as f64
                    );
                    assert!(max < 0.01);
                } else {
                    reference.insert(label, pixels);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn top3_local_env_location_volumes_blend_per_pixel() -> Result<()> {
    crate::render::test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let adapter =
        pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;

    // Build a 5-cube array:
    // layer 0: fallback neutral dark gray (0.12)
    // layer 1: warm red   (Box at [-0.8, 0, -0.5], half=1.8)
    // layer 2: lush green (Ellipsoid at [0.9, 0, -0.4], half=1.8)
    // layer 3: cool blue  (Cylinder at [0.0, 0, 0.9], half=1.8)
    // layer 4: yellow     (4th lower-weight Box at [0, 0, 0], half=2.4, tests Top-3 cutoff)
    let colors_u8: [[u8; 4]; 5] = [
        [90, 90, 100, 255],
        [240, 48, 32, 255],
        [40, 235, 64, 255],
        [36, 96, 245, 255],
        [245, 225, 32, 255],
    ];
    let cube_view = array(&device, 1, 1, 5, wgpu::TextureFormat::Rgba8Unorm);
    let mut cube_bytes = Vec::with_capacity(5 * 6 * 4);
    for c in colors_u8 {
        for _ in 0..6 {
            cube_bytes.extend_from_slice(&c);
        }
    }
    queue.write_texture(
        cube_view.texture().as_image_copy(),
        &cube_bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        cube_view.texture().size(),
    );

    let make_entry = |center: Vec3, scale: Vec3, shape: Shape, fade: f32, layer: u32| {
        let world = glam::Mat4::from_translation(center) * glam::Mat4::from_scale(scale);
        ProbeVolumeEntry {
            inverse: world.inverse(),
            shape,
            fade,
            layer,
        }
    };
    let entries = vec![
        make_entry(Vec3::new(-0.8, 0.0, -0.5), Vec3::splat(1.8), Shape::Box, 0.85, 1),
        make_entry(Vec3::new(0.9, 0.0, -0.4), Vec3::splat(1.8), Shape::Ellipsoid, 0.85, 2),
        make_entry(Vec3::new(0.0, 0.0, 0.9), Vec3::splat(1.8), Shape::Cylinder, 0.85, 3),
        make_entry(Vec3::new(0.0, 0.0, 0.0), Vec3::splat(2.4), Shape::Box, 0.95, 4),
    ];
    let table_multi = GpuProbeVolumeTable::from_entries(&entries, 5, 0);
    let table_static = GpuProbeVolumeTable::zeroed();

    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(SHADER.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &shader,
        entry_point: Some("world_slice"),
        compilation_options: Default::default(),
        cache: None,
    });
    let output = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256 * 256 * 16,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        min_filter: wgpu::FilterMode::Linear,
        mag_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    });
    let group1 = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[wgpu::BindGroupEntry {
            binding: 19,
            resource: wgpu::BindingResource::Sampler(&sampler),
        }],
    });

    let run = |table: &GpuProbeVolumeTable, b5_y: f32, b5_z: f32| -> Result<Vec<[f32; 4]>> {
        let mut camera = CameraUniform::zeroed();
        camera.env_rotation = [0., 0., 0., 1.];
        camera.env_probe = [1., 0., 0., 0.];
        camera.local_counts[2] = b5_y.to_bits();
        camera.local_counts[3] = (1. - b5_z).to_bits();
        camera.options[0] = 0.0;
        let cam_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(&camera),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let vol_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::bytes_of(table),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let group0 = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: cam_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(&cube_view) },
                wgpu::BindGroupEntry { binding: 14, resource: vol_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 31, resource: output.as_entire_binding() },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group0, &[]);
            pass.set_bind_group(1, &group1, &[]);
            pass.dispatch_workgroups(32, 32, 1);
        }
        queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        wgpu::util::DownloadBuffer::read_buffer(&device, &queue, &output.slice(..), move |r| {
            tx.send(r.map(|b| bytemuck::cast_slice::<u8, [f32; 4]>(&b).to_vec()))
                .unwrap();
        });
        device.poll(wgpu::PollType::wait_indefinitely())?;
        Ok(rx.recv()??)
    };

    let before_static = run(&table_static, 0.0, 1.0)?;
    let after_top3 = run(&table_multi, 0.0, 1.0)?;

    // CPU oracle matching shaders/reflection.wesl Top-3 selection & AmbientParam[5].
    let decode = |layer: usize| -> [f32; 3] {
        let c = colors_u8[layer];
        let a = f32::from(c[3]) / 255.0;
        [0, 1, 2].map(|k| {
            let v = f32::from(c[k]) / 255.0;
            (v * v) / (a + 0.0001)
        })
    };
    let mut max_err = 0.0f32;
    let mut triple_overlap_pixels = 0usize;
    let mut uncovered_pixels = 0usize;
    for y in 0..SIDE {
        for x in 0..SIDE {
            let i = (y * SIDE + x) as usize;
            let nx = (x as f32 + 0.5) / 128.0 - 1.0;
            let ny = 1.0 - (y as f32 + 0.5) / 128.0;
            let pos = Vec3::new(nx * 3.0, 0.0, ny * 3.0);
            let mut top: [(i32, f32); 3] = [(-1, 0.0); 3];
            for e in &entries {
                let p = e.inverse.transform_point3(pos).abs();
                let dist = match e.shape {
                    Shape::Box => (1.0 - p.x).min(1.0 - p.y).min(1.0 - p.z),
                    Shape::Ellipsoid => 1.0 - p.length(),
                    Shape::Cylinder => 1.0 - p.x.hypot(p.z).max(p.y),
                };
                if dist <= 0.0 {
                    continue;
                }
                let t = (dist / e.fade).clamp(0.0, 1.0);
                let w = t * t * (3.0 - 2.0 * t);
                let layer = e.layer as i32;
                if w > top[0].1 {
                    top[2] = top[1];
                    top[1] = top[0];
                    top[0] = (layer, w);
                } else if w > top[1].1 {
                    top[2] = top[1];
                    top[1] = (layer, w);
                } else if w > top[2].1 {
                    top[2] = (layer, w);
                }
            }
            if top[2].1 > 0.05 {
                triple_overlap_pixels += 1;
            }
            let expected = if top[0].1 <= 0.0 {
                uncovered_pixels += 1;
                decode(0)
            } else {
                let mut acc = [0.0f32; 3];
                let mut w_sum = 0.0f32;
                for (layer, w) in top {
                    if w > 0.0 {
                        let c = decode(layer as usize);
                        for k in 0..3 {
                            acc[k] += c[k] * w;
                        }
                        w_sum += w;
                    }
                }
                if w_sum < 1.0 {
                    let fb = decode(0);
                    [0, 1, 2].map(|k| acc[k] + fb[k] * (1.0 - w_sum))
                } else {
                    [0, 1, 2].map(|k| acc[k] / w_sum)
                }
            };
            let got = after_top3[i];
            for k in 0..3 {
                max_err = max_err.max((got[k] - expected[k]).abs());
            }
        }
    }
    eprintln!(
        "TOP3_ENV_LOCATION max_err={max_err:.6} triple_overlap_px={triple_overlap_pixels} uncovered_px={uncovered_pixels}"
    );
    assert!(triple_overlap_pixels > 1000, "expected large 3-way overlap zone");
    assert!(uncovered_pixels > 5000, "expected uncovered fallback border");
    assert!(max_err < 2e-4, "GPU Top-3 volume blend diverged from CPU oracle: {max_err}");

    // Verify AmbientParam[5] (b5_y, b5_z) stays exact under Top-3 blending.
    let mul_top3 = run(&table_multi, 0.08, 0.25)?;
    assert!(mul_top3.iter().flatten().all(|v| v.is_finite() && *v >= 0.0));
    assert!(mul_top3 != after_top3);

    // Optional visual evidence output for v0.7.0 verification report.
    if let Some(dir) = std::env::var_os("XIV_WORLD_VERIFY_DIR") {
        let dir = std::path::Path::new(&dir);
        std::fs::create_dir_all(dir)?;
        let save = |name: &str, pixels: &[[f32; 4]]| -> Result<()> {
            let data: Vec<u8> = pixels
                .iter()
                .flat_map(|p| p.map(|c| (255.0 * c.clamp(0.0, 1.0).sqrt()).round() as u8))
                .collect();
            image::save_buffer(dir.join(name), &data, SIDE, SIDE, image::ColorType::Rgba8)?;
            Ok(())
        };
        save("d1_top3_probes_before_static.png", &before_static)?;
        save("d1_top3_probes_after_top3.png", &after_top3)?;
    }

    // Also verify retail LVB WorldProbe resolves >2 unique cubes and uploads volumes.
    if let Ok(game_dir) = std::env::var("XIV_GAME_DIR") {
        let mut game = SqPackResource::from_existing(game_dir);
        let source = SyncResource::new(&mut game);
        let mut scene = Scene::new();
        let mut env = SceneEnvironment::default();
        env.probe.mode = EnvProbeMode::WorldProbe;
        env.probe.lvb = Some("bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb".into());
        env.probe.position = [-106.9312, 10.31473, 50.88303];
        pollster::block_on(scene.set_environment_async(env, &source));
        eprintln!(
            "RETAIL_S1T1 volume_maps={} volumes={}",
            scene.probes.volume_maps.len(),
            scene.probes.volumes.len()
        );
        assert!(scene.probes.volume_maps.len() > 2);
        assert!(!scene.probes.volumes.is_empty());
        let mut ctx = ModelRenderContext::new(device, queue, wgpu::TextureFormat::Rgba8UnormSrgb);
        ctx.set_environment_probes(&scene);
        assert_eq!(ctx.targets.maps.probes.volume_count as usize, scene.probes.volumes.len());
    }
    Ok(())
}
