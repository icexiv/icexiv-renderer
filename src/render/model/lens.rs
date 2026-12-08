use super::*;
use glam::{Mat4, Vec3};

fn halton(mut i: u32, base: u32) -> f32 {
    let mut result = 0.;
    let mut scale = 1.;
    while i != 0 {
        scale /= base as f32;
        result += (i % base) as f32 * scale;
        i /= base;
    }
    result
}

#[derive(Default)]
pub(super) struct TemporalSequence {
    last: Option<(Mat4, [u32; 2], Vec3, Vec3, f32)>,
    samples: u32,
}

impl TemporalSequence {
    pub(super) fn advance(
        &mut self,
        camera: &mut CameraUniform,
        enabled: bool,
        size: [u32; 2],
        distance: f32,
    ) -> Option<(Mat4, f32)> {
        if !enabled {
            *self = Self::default();
            return None;
        }
        let eye = Vec3::from_slice(&camera.camera_position);
        let dir = Vec3::from_slice(&camera.view_dir);
        let previous = self
            .last
            .filter(|(_, prev_size, last_eye, last_dir, last_distance)| {
                *prev_size == size
                    && dir.dot(*last_dir) > 0.9
                    && eye.distance(*last_eye) < 0.35 * distance
                    && (0.75..1.33).contains(&(distance / last_distance))
            });
        if previous.is_none() {
            self.samples = 0;
        }
        let i = self.samples % 16 + 1;
        let offset = Vec3::new(
            (halton(i, 2) - 0.5) * 2. / size[0].max(1) as f32,
            (halton(i, 3) - 0.5) * 2. / size[1].max(1) as f32,
            0.,
        );
        // History lives on the stable pixel grid. Only rasterization moves with
        // the jitter; a stationary scene accumulates distinct subpixel samples.
        let stable_vp = Mat4::from_cols_array_2d(&camera.view_proj);
        let vp = Mat4::from_translation(offset) * stable_vp;
        camera.view_proj = vp.to_cols_array_2d();
        camera.inverse_view_proj = vp.inverse().to_cols_array_2d();
        self.last = Some((stable_vp, size, eye, dir, distance));
        let weight = 1. - 1. / (1 + self.samples.min(9)) as f32;
        self.samples = self.samples.wrapping_add(1);
        previous.map(|(vp, ..)| (vp, weight))
    }
}

/// Both sides of the focus band are linear in reciprocal camera-axis depth.
/// Packing the slopes here avoids a division and branch per gather tap.
fn coc_coefficients(lens: DepthOfField, orbit_distance: f32) -> [f32; 4] {
    let focus = if lens.focus_distance == 0. {
        orbit_distance
    } else {
        lens.focus_distance
    };
    let near = (focus - lens.focus_range).max(0.);
    let far = focus + lens.focus_range;
    [
        lens.near_radius,
        -near * lens.near_radius,
        lens.far_radius,
        -far * lens.far_radius,
    ]
}

#[repr(C)]
#[derive(bytemuck::Pod, bytemuck::Zeroable, Copy, Clone)]
struct Uniform {
    inv_vp: [[f32; 4]; 4],
    previous_vp: [[f32; 4]; 4],
    focus: [f32; 4],
    weight: [f32; 4],
}

pub(super) struct LensPass {
    temporal: SurfacePipeline,
    dof: SurfacePipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    history: Option<(wgpu::Texture, wgpu::TextureView)>,
}

impl LensPass {
    pub(super) fn new(device: &wgpu::Device, samples: u32) -> Self {
        use wgpu::{BindingType as B, TextureSampleType as T};
        let multi = samples > 1;
        let texture = |sample_type, multisampled| B::Texture {
            sample_type,
            multisampled,
            view_dimension: wgpu::TextureViewDimension::D2,
        };
        let types = [
            texture(T::Float { filterable: true }, false),
            texture(T::Depth, multi),
            texture(T::Float { filterable: true }, false),
            B::Sampler(wgpu::SamplerBindingType::Filtering),
            B::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ];
        let entries: Vec<_> = types
            .into_iter()
            .enumerate()
            .map(|(i, ty)| wgpu::BindGroupLayoutEntry {
                binding: i as u32,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty,
                count: None,
            })
            .collect();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("HDR lens"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("HDR lens"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let code = if multi {
            include_str!(concat!(env!("OUT_DIR"), "/lens_4x.wgsl"))
        } else {
            include_str!(concat!(env!("OUT_DIR"), "/lens_1x.wgsl"))
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("HDR lens"),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let pipeline = |entry| {
            create_post_pipeline(device, &shader, &pipeline_layout, entry, entry, POST_FORMAT)
        };
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("HDR lens parameters"),
            size: std::mem::size_of::<Uniform>() as _,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            temporal: pipeline("temporal_fs"),
            dof: pipeline("dof_fs"),
            layout,
            uniform,
            history: None,
        }
    }
    pub(super) fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        post: &PostProcessState,
        depth: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        stable_inverse_vp: [[f32; 4]; 4],
        previous: Option<(Mat4, f32)>,
        options: ModelRenderOptions,
        orbit_distance: f32,
    ) {
        let lens = options.depth_of_field.unwrap_or_default();

        let (prev, weight) = previous.unwrap_or((Mat4::IDENTITY, 0.));
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&Uniform {
                inv_vp: stable_inverse_vp,
                previous_vp: prev.to_cols_array_2d(),
                focus: coc_coefficients(lens, orbit_distance),
                weight: [weight, 0., 0., 0.],
            }),
        );
        if options.taa_enabled
            && self
                .history
                .as_ref()
                .is_none_or(|(t, _)| t.size() != post.scene_texture.size())
        {
            let t = create_post_texture(
                device,
                "temporal history",
                post.width,
                post.height,
                wgpu::TextureUsages::COPY_DST,
            );
            let view = t.create_view(&Default::default());
            self.history = Some((t, view));
        }
        use wgpu::BindingResource as R;
        let resources = [
            R::TextureView(&post.screen_copy_view),
            R::TextureView(depth),
            R::TextureView(
                self.history
                    .as_ref()
                    .map_or(&post.screen_copy_view, |(_, v)| v),
            ),
            R::Sampler(sampler),
            self.uniform.as_entire_binding(),
        ];
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("HDR lens"),
            layout: &self.layout,
            entries: &resources
                .into_iter()
                .enumerate()
                .map(|(i, resource)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource,
                })
                .collect::<Vec<_>>(),
        });
        for (enabled, pipeline, temporal) in [
            (options.taa_enabled, &self.temporal, true),
            (options.depth_of_field.is_some(), &self.dof, false),
        ] {
            if !enabled {
                continue;
            }
            encoder.copy_texture_to_texture(
                post.scene_texture.as_image_copy(),
                post.screen_copy_texture.as_image_copy(),
                post.scene_texture.size(),
            );
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(if temporal {
                    "temporal resolve"
                } else {
                    "depth of field"
                }),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &post.scene_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline.gpu);
            pass.set_bind_group(0, &bindings, &[]);
            pass.draw(0..3, 0..1);
            drop(pass);
            if temporal {
                encoder.copy_texture_to_texture(
                    post.scene_texture.as_image_copy(),
                    self.history.as_ref().unwrap().0.as_image_copy(),
                    post.scene_texture.size(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_coc_preserves_the_focus_band_and_separates_near_far() {
        let lens = DepthOfField {
            focus_distance: 0.,
            focus_range: 1.,
            near_radius: 8.,
            far_radius: 16.,
        };
        let [n, ns, f, fs] = coc_coefficients(lens, 5.);
        let radius = |z: f32| (n + ns / z).min(0.) + (f + fs / z).max(0.);
        assert_eq!(radius(2.), -8.);
        for z in [4., 5., 6.] {
            assert_eq!(radius(z), 0.);
        }
        assert_eq!(radius(12.), 8.);
    }

    #[test]
    fn jitter_history_and_cuts() {
        let mut state = TemporalSequence::default();
        let camera =
            |size, yaw| camera_uniform([0.; 3], 1., size, yaw, 0., 2., [0.; 2], Default::default());
        let mut frame = |size, yaw, on| {
            let mut c = camera(size, yaw);
            let history = state.advance(&mut c, on, size, 2.);
            (history, c.view_proj)
        };
        let (first, vp) = frame([100, 100], 0., true);
        assert!(first.is_none());
        assert_eq!(halton(1, 2), 0.5);
        assert_eq!(halton(2, 2), 0.25);
        assert!((halton(2, 3) - 2. / 3.).abs() < 1e-6);
        let (next, next_vp) = frame([100, 100], 0.01, true);
        assert_eq!(
            next,
            Some((
                Mat4::from_cols_array_2d(&camera([100, 100], 0.).view_proj),
                0.5
            ))
        );
        assert_ne!(next_vp, vp);
        assert!(frame([100, 80], 0., true).0.is_none());
        assert!(frame([100, 80], 2., true).0.is_none());
        let (_, disabled_vp) = frame([100, 100], 0., false);
        assert_eq!(disabled_vp, camera([100, 100], 0.).view_proj);
        assert_eq!(frame([100, 100], 0., true), (None, vp));
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    #[test]
    #[ignore = "requires native GPU and XIV_ALLOW_GPU_TESTS=1"]
    fn lens_switches_resize_and_lut_at_webgpu_limits() -> anyhow::Result<()> {
        use crate::render::test_support as gpu;
        gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
        let adapter =
            pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
        let mut limits = ModelRenderContext::required_limits(adapter.limits());
        limits.max_sampled_textures_per_shader_stage = 16;
        limits.max_samplers_per_shader_stage = 16;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            }))?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        for samples in [1, 4] {
            let mut ctx =
                ModelRenderContext::new_with_msaa(device.clone(), queue.clone(), format, samples);
            for size in [[67, 51], [1, 1], [99, 76]] {
                let [w, h] = size;
                let target = gpu::create_target_texture(&device, w, h, format);
                let view = target.create_view(&Default::default());
                let depth = gpu::create_depth_texture(&device, w, h, samples)
                    .create_view(&Default::default());
                // A 2³ identity cube must interpolate the actual studio clear
                // color, including the half-texel offsets on all three axes.
                let identity = (0u8..8)
                    .map(|i| [i & 1, (i >> 1) & 1, (i >> 2) & 1].map(|bit| 255 * bit))
                    .collect();
                ctx.set_color_lut(Some(Arc::new(ColorLut::new(2, identity)?)));
                let mut original: Option<Vec<u8>> = None;
                for strength in [0., 1.] {
                    ctx.render_scene(
                        &[],
                        &view,
                        &depth,
                        size,
                        0.,
                        0.,
                        2.,
                        [0.; 2],
                        ModelRenderOptions {
                            color_grade_strength: strength,
                            ..Default::default()
                        },
                        None,
                        &[],
                        &[],
                    );
                    let rgba = gpu::read_texture_rgba(&ctx, &target, w, h)?;
                    if let Some(ref previous) = original {
                        // The hardware filters an RGB8 lattice in linear space.
                        // At studio-clear luminance a single linear code value
                        // can span several sRGB output codes.
                        let linear = crate::color::srgb_to_linear;
                        assert!(
                            rgba.chunks_exact(4)
                                .zip(previous.chunks_exact(4))
                                .all(|(a, b)| {
                                    a[3] == b[3]
                                        && (0..3).all(|c| {
                                            (linear(a[c]) - linear(b[c])).abs() <= 1. / 255.
                                        })
                                }),
                            "identity cube at {size:?}, {samples}x MSAA"
                        );
                    }
                    original = Some(rgba);
                }
                ctx.set_color_lut(Some(Arc::new(ColorLut::new(2, vec![[0, 255, 0]; 8])?)));
                for mask in 0..8 {
                    let options = ModelRenderOptions {
                        color_grade_strength: if mask & 1 == 1 { 1. } else { 0. },
                        depth_of_field: (mask & 2 != 0).then(DepthOfField::default),
                        taa_enabled: mask & 4 != 0,
                        ..Default::default()
                    };
                    ctx.render_scene(
                        &[],
                        &view,
                        &depth,
                        size,
                        0.,
                        0.,
                        2.,
                        [0.; 2],
                        options,
                        None,
                        &[],
                        &[],
                    );
                    let rgba = gpu::read_texture_rgba(&ctx, &target, w, h)?;
                    assert_eq!(rgba[..4] == [0, 255, 0, 255], mask & 1 != 0);
                }
            }
        }
        Ok(())
    }
}
