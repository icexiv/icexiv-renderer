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
    let light = probe_radiance(vec3<f32>(0.2),vec3<f32>(0.5),ray,camera.options.x);
    output_pixels[i]=vec4<f32>(light,1.);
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
    let view = array(device, SIDE, 1, wgpu::TextureFormat::Rgba8Unorm);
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
            let edge = array(&device, 1, 1, wgpu::TextureFormat::Rgba8Unorm);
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
        let pair = ProbeArray::upload(&device, &queue, maps).unwrap();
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
