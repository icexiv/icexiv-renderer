//! Four one-sided rays. Source downsampling reuses the full-size horizontal
//! bloom scratch after its last read, without aliasing any GPU allocations.
use super::*;

pub(super) fn size(viewport: [u32; 2]) -> [u32; 2] {
    viewport.map(|n| n.div_ceil(8))
}

#[derive(Clone)]
pub(super) struct Pipelines {
    source: wgpu::RenderPipeline,
    ray: wgpu::RenderPipeline,
}

impl Pipelines {
    fn new(gpu: &SharedGpu, shader: &wgpu::ShaderModule) -> Self {
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        Self {
            source: create_post_pipeline(
                &gpu.device,
                shader,
                &gpu.post_pipeline_layout,
                "star source",
                "star_source_fs",
                POST_FORMAT,
            )
            .gpu,
            ray: create_post_pipeline_with_color(
                &gpu.device,
                shader,
                &gpu.post_pipeline_layout,
                "star ray",
                "star_fs",
                wgpu::ColorTargetState {
                    format: POST_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: add,
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::COLOR,
                },
            )
            .gpu,
        }
    }
}

struct Step {
    bindings: wgpu::BindGroup,
    kernel: wgpu::Buffer,
}

pub(in crate::render::model) struct Targets {
    pipelines: Pipelines,
    source: wgpu::BindGroup,
    downsample: wgpu::Buffer,
    source_config: Option<(f32, bool)>,
    steps: Vec<Step>,
    ping: [wgpu::TextureView; 2],
    sum: wgpu::TextureView,
    configuration: (u8, f32),
    pub(super) compose: wgpu::BindGroup,
}

fn kernel([w, h]: [u32; 2], angle: f32, ray: u8, round: u8, rounds: u8) -> PostUniform {
    let theta = angle.to_radians() + f32::from(ray) * std::f32::consts::FRAC_PI_2;
    let (sin, cos) = theta.sin_cos();
    let stride = 8_f32.powi(i32::from(round));
    let decay = 0.95_f32.powf(stride * std::f32::consts::FRAC_PI_8.atan());
    let gain = 0.5 * f32::from(round + 1) / if round + 1 == rounds { 4. } else { 1. };
    // All rounds operate on the same logical extent. There is no padded
    // source border. Convert from reduced pixels to physical UV in the shader.
    PostUniform {
        params: [sin * stride, cos * stride, decay, gain],
        mask: [f32::from(round) / 6., w as f32, h as f32, 0.],
        filter: [0.; 4],
    }
}

impl Targets {
    fn new(
        gpu: &SharedGpu,
        pipelines: &Pipelines,
        post: &PostProcessState,
        compose: &wgpu::Buffer,
    ) -> Self {
        let [w, h] = size([post.width, post.height]);
        let target = |label| create_post_texture_view(&gpu.device, label, w, h);
        let ping = [target("star ping"), target("star pong")];
        let sum = create_post_texture(
            &gpu.device,
            "star accumulation",
            w,
            h,
            if cfg!(test) {
                wgpu::TextureUsages::COPY_SRC
            } else {
                wgpu::TextureUsages::empty()
            },
        )
        .create_view(&Default::default());
        let bind = |view: &wgpu::TextureView, uniform: &wgpu::Buffer| {
            create_post_bind_group(
                &gpu.device,
                &gpu.post_bind_group_layout,
                view,
                &gpu.post_sampler,
                uniform,
                view,
                view,
                "star inputs",
            )
        };
        let downsample = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("star source dimensions"),
                contents: bytemuck::bytes_of(&PostUniform {
                    params: [w as f32, h as f32, BLOOM_THRESHOLD, 2.],
                    mask: [1., 0., 0., 0.],
                    filter: [0.; 4],
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        // Direct BrightPass extraction + 8x8 downsample from scene + glare_delta
        // without passing through Gaussian blur_b first.
        let source = create_post_bind_group(
            &gpu.device,
            &gpu.post_bind_group_layout,
            &post.scene_view,
            &gpu.post_sampler,
            &downsample,
            &post.glare_delta,
            &post.scene_view,
            "star source inputs",
        );
        let steps = (0..12)
            .map(|i| {
                let kernel = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("star kernel"),
                    size: std::mem::size_of::<PostUniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let input = match i % 3 {
                    0 => &post.blur_a_view,
                    1 => &ping[0],
                    _ => &ping[1],
                };
                Step {
                    bindings: bind(input, &kernel),
                    kernel,
                }
            })
            .collect();
        let compose = create_post_bind_group(
            &gpu.device,
            &gpu.post_bind_group_layout,
            &post.scene_view,
            &gpu.post_sampler,
            compose,
            &post.blur_b_view,
            &sum,
            "compose with stars",
        );
        Self {
            source,
            downsample,
            source_config: Some((1., false)),
            steps,
            ping,
            sum,
            compose,
            pipelines: pipelines.clone(),
            configuration: (0, 0.),
        }
    }

    fn update(
        &mut self,
        queue: &wgpu::Queue,
        rounds: u8,
        angle: f32,
        bright_pass_weight: f32,
        game_sqrt: bool,
    ) {
        let dims = [self.sum.texture().width(), self.sum.texture().height()];
        let source_cfg = Some((bright_pass_weight, game_sqrt));
        if self.source_config != source_cfg {
            let params = PostUniform {
                params: [dims[0] as f32, dims[1] as f32, BLOOM_THRESHOLD, 2.],
                mask: [bright_pass_weight, if game_sqrt { 1. } else { 0. }, 0., 0.],
                filter: [0.; 4],
            };
            queue.write_buffer(&self.downsample, 0, bytemuck::bytes_of(&params));
            self.source_config = source_cfg;
        }
        if self.configuration == (rounds, angle) {
            return;
        }
        for ray in 0..4 {
            for round in 0..rounds {
                let params = kernel(dims, angle, ray, round, rounds);
                queue.write_buffer(
                    &self.steps[usize::from(3 * ray + round)].kernel,
                    0,
                    bytemuck::bytes_of(&params),
                );
            }
        }
        self.configuration = (rounds, angle);
    }

    pub(super) fn draw(&self, target: &FrameTarget<'_>, encoder: &mut FrameEncoder) {
        {
            let mut pass = target.post_process_write(
                encoder,
                "star source",
                &target.post.blur_a_view,
                wgpu::Color::TRANSPARENT,
            );
            let tex = self.sum.texture();
            pass.set_viewport(0., 0., tex.width() as f32, tex.height() as f32, 0., 1.);
            pass.set_pipeline(&self.pipelines.source);
            pass.set_bind_group(0, &self.source, &[]);
            pass.draw(0..3, 0..1);
        }
        let rounds = usize::from(self.configuration.0);
        for (ray, steps) in self.steps.chunks_exact(3).enumerate() {
            for (p, step) in steps[..rounds].iter().enumerate() {
                let last = p + 1 == rounds;
                let output = if last { &self.sum } else { &self.ping[p] };
                // Only the final round accumulates across rays. All other
                // writes use the same additive pipeline over a cleared target.
                let load = if last && ray > 0 {
                    wgpu::LoadOp::Load
                } else {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("star ray"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: output,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                pass.set_pipeline(&self.pipelines.ray);
                pass.set_bind_group(0, &step.bindings, &[]);
                pass.draw(0..3, 0..1);
            }
        }
    }
}

impl ModelRenderContext {
    pub(super) fn prepare_glare(&mut self, options: ModelRenderOptions) {
        let enabled = options.chromatic_stars();
        if enabled && self.pipelines.stars.is_none() {
            self.ensure_post_shader();
            self.pipelines.stars = Some(Pipelines::new(
                &self.gpu,
                self.pipelines.post_shader.as_ref().unwrap(),
            ));
        }
        let post = self.targets.post_process.as_mut().unwrap();
        let game_sqrt = options.output_color_mode == OutputColorMode::GameSqrtUnorm;
        if let Some((buffer, last)) = &mut post.extraction {
            let preview = options.star_mode() == StarBlurMode::Preview;
            let current = (preview, options.bright_pass_weight(), game_sqrt);
            if current != *last {
                let params = PostUniform {
                    params: [
                        1. / post.width as f32,
                        0.,
                        BLOOM_THRESHOLD,
                        if preview { 1. } else { 2. },
                    ],
                    mask: [current.1, if game_sqrt { 1. } else { 0. }, 0., 0.],
                    filter: [0.; 4],
                };
                self.gpu
                    .queue
                    .write_buffer(buffer, 0, bytemuck::bytes_of(&params));
                *last = current;
            }
        }
        if !enabled {
            post.stars = None;
            return;
        }
        if post.stars.is_none() {
            post.stars = Some(Targets::new(
                &self.gpu,
                self.pipelines.stars.as_ref().unwrap(),
                post,
                &self.frame.compose_uniform_buffer,
            ));
        }
        post.stars.as_mut().unwrap().update(
            &self.gpu.queue,
            options.star_blur_rounds,
            options.star_angle_degrees,
            options.bright_pass_weight(),
            game_sqrt,
        );
    }
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
mod tests;

#[cfg(test)]
#[test]
fn star_kernel_steps_and_glare_limits() {
    let o = ModelRenderOptions::default();
    assert!((o.star_angle_degrees - 25.).abs() < 0.0001);
    for ray in 0..4 {
        let angle = (25. + 90. * f32::from(ray)).to_radians();
        for round in 0..3 {
            let u = kernel([240, 135], o.star_angle_degrees, ray, round, 3);
            let step = [1., 8., 64.][round as usize];
            assert!((u.params[0] - angle.sin() * step).abs() < 0.0001);
            assert!((u.params[1] - angle.cos() * step).abs() < 0.0001);
            assert_eq!(u.params[3], [0.5, 1., 0.375][round as usize]);
        }
    }
    for (depth, a, expected) in [
        (None, 0., 1.),
        (Some(0.), 0., 0.5),
        (Some(2.), 0.5, 0.5625),
        (Some(2.), 1., 0.),
    ] {
        let opts = ModelRenderOptions {
            glare_depth: depth,
            glare_occlusion: a,
            ..o
        };
        assert_eq!(opts.bright_pass_weight(), expected);
    }
}
