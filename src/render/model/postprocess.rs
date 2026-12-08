use super::*;

// HDR intermediate format for the scene/bloom attachments. `Rgba16Float`
// is color-renderable, blendable, and filterable in core WebGPU, and keeps
// metal highlights and emissive values above 1.0 intact until tone mapping.
pub(crate) const POST_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Scene-linear bloom threshold: only HDR highlights (above display white)
/// contribute to the bright pass.
pub(crate) const BLOOM_THRESHOLD: f32 = 1.0;

pub(crate) struct PostProcessState {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scene_texture: wgpu::Texture,
    pub(crate) scene_view: wgpu::TextureView,
    pub(crate) screen_copy_texture: wgpu::Texture,
    pub(crate) screen_copy_view: wgpu::TextureView,
    pub(crate) previous_scene_texture: wgpu::Texture,
    pub(crate) previous_scene_view: wgpu::TextureView,
    /// Created on first soft draw; the scene depth is copied here before the
    /// soft pass attaches the original depth for testing and writes.
    pub(crate) soft_depth_view: Option<wgpu::TextureView>,
    /// MSAA > 1 时的多重采样场景目标：场景 pass 渲到它并 resolve 进
    /// `scene_view`（bloom/compose 仍读单采样 `scene_view`）。
    pub(crate) msaa_scene_view: Option<wgpu::TextureView>,
    parallel_mask_view: Option<wgpu::TextureView>,
    glare_delta: wgpu::TextureView,
    msaa_glare_delta: Option<wgpu::TextureView>,
    pub(crate) blur_a_view: wgpu::TextureView,
    pub(crate) blur_b_view: wgpu::TextureView,
    pub(crate) blur_scene_bind_group: wgpu::BindGroup,
    pub(crate) blur_a_bind_group: wgpu::BindGroup,
    pub(crate) compose_bind_group: wgpu::BindGroup,
    effect_passes: Vec<ScreenEffectPass>,
    active_effect_passes: usize,
}

#[derive(Clone, Copy, PartialEq)]
enum ScreenEffectStage {
    Single,
    BlurFirst,
    BlurSecond,
    BlurThird,
    DonutMerge,
    ParallelMerge,
}

struct ScreenEffectPass {
    stage: ScreenEffectStage,
    uniform: wgpu::Buffer,
    bindings: wgpu::BindGroup,
}

impl PostProcessState {
    pub(crate) fn new(
        device: &wgpu::Device,
        post_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        compose_uniform_buffer: &wgpu::Buffer,
        width: u32,
        height: u32,
        msaa_samples: u32,
    ) -> Self {
        let scene_texture = create_post_texture(
            device,
            "weapon scene texture",
            width,
            height,
            wgpu::TextureUsages::COPY_SRC,
        );
        let scene_view = scene_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let screen_copy_texture = create_post_texture(
            device,
            "weapon VFX screen-copy texture",
            width,
            height,
            wgpu::TextureUsages::COPY_DST,
        );
        let screen_copy_view =
            screen_copy_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let previous_scene_texture = create_post_texture(
            device,
            "weapon VFX previous-scene texture",
            width,
            height,
            wgpu::TextureUsages::COPY_DST,
        );
        let previous_scene_view =
            previous_scene_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let multisampled = |label| (msaa_samples > 1).then(|| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: msaa_samples,
                    dimension: wgpu::TextureDimension::D2,
                    format: POST_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        });
        let msaa_scene_view = multisampled("weapon msaa scene texture");
        let msaa_glare_delta = multisampled("multisampled material glare");
        let glare_delta = create_post_texture_view(device, "material glare", width, height);
        let blur_a_view = create_post_texture_view(device, "weapon-bloom-pass a", width, height);
        let blur_b_view = create_post_texture_view(device, "weapon-bloom-pass b", width, height);

        let blur_horizontal_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("weapon-bloom-pass horizontal uniform"),
            contents: bytemuck::bytes_of(&PostUniform {
                params: [1.0 / width as f32, 0.0, BLOOM_THRESHOLD, 1.0],
                mask: [0.; 4],
                filter: [0.; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let blur_vertical_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("weapon-bloom-pass vertical uniform"),
            contents: bytemuck::bytes_of(&PostUniform {
                params: [0.0, 1.0 / height as f32, 0.0, 0.0],
                mask: [0.; 4],
                filter: [0.; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let blur_scene_bind_group = create_post_bind_group(
            device,
            post_layout,
            &scene_view,
            sampler,
            &blur_horizontal_buffer,
            &glare_delta,
            &scene_view,
            "weapon-bloom-pass scene bind group",
        );
        let blur_a_bind_group = create_post_bind_group(
            device,
            post_layout,
            &blur_a_view,
            sampler,
            &blur_vertical_buffer,
            &blur_a_view,
            &blur_a_view,
            "weapon-bloom-pass a bind group",
        );
        let compose_bind_group = create_post_bind_group(
            device,
            post_layout,
            &scene_view,
            sampler,
            compose_uniform_buffer,
            &blur_b_view,
            &scene_view,
            "weapon compose bind group",
        );

        Self {
            width,
            height,
            scene_texture,
            scene_view,
            screen_copy_texture,
            screen_copy_view,
            previous_scene_texture,
            previous_scene_view,
            soft_depth_view: None,
            msaa_scene_view,
            glare_delta,
            msaa_glare_delta,
            parallel_mask_view: None,
            blur_a_view,
            blur_b_view,
            blur_scene_bind_group,
            blur_a_bind_group,
            compose_bind_group,
            effect_passes: Vec::new(),
            active_effect_passes: 0,
        }
    }

    pub(crate) fn parallel_mask(&mut self, device: &wgpu::Device) -> &wgpu::TextureView {
        self.parallel_mask_view.get_or_insert_with(|| {
            create_post_texture_view(
                device,
                "AVFX parallel blur mask",
                (self.width / 2).max(1),
                (self.height / 2).max(1),
            )
        })
    }

    pub(crate) fn prepare_effects(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        filters: &[PostUniform],
    ) {
        use ScreenEffectStage::*;
        self.active_effect_passes = 0;
        for filter in filters {
            let stages: &[ScreenEffectStage] = match filter.params[0] {
                1. | 2. => &[BlurFirst, BlurSecond, BlurThird, DonutMerge],
                3. => {
                    self.parallel_mask(device);
                    &[BlurFirst, BlurSecond, BlurThird, ParallelMerge]
                }
                _ => &[Single],
            };
            for &stage in stages {
                let mut uniform = *filter;
                match stage {
                    BlurFirst => uniform.filter[0] *= 0.25,
                    BlurSecond => uniform.filter[0] *= 0.5,
                    DonutMerge => uniform.params[0] = 5.,
                    ParallelMerge => uniform.params[0] = 6.,
                    BlurThird | Single => {}
                }
                let i = self.active_effect_passes;
                if let Some(pass) = self.effect_passes.get(i).filter(|p| p.stage == stage) {
                    queue.write_buffer(&pass.uniform, 0, bytemuck::bytes_of(&uniform));
                } else {
                    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("AVFX screen effect uniform"),
                        contents: bytemuck::bytes_of(&uniform),
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    });
                    let source = match stage {
                        BlurSecond => &self.blur_a_view,
                        BlurThird => &self.blur_b_view,
                        _ => &self.screen_copy_view,
                    };
                    let overlay = if matches!(stage, DonutMerge | ParallelMerge) {
                        &self.blur_a_view
                    } else {
                        source
                    };
                    let bindings = create_post_bind_group(
                        device,
                        layout,
                        source,
                        sampler,
                        &buffer,
                        overlay,
                        if stage == ParallelMerge {
                            self.parallel_mask_view.as_ref().unwrap()
                        } else {
                            source
                        },
                        "AVFX screen effect source",
                    );
                    let pass = ScreenEffectPass {
                        stage,
                        uniform: buffer,
                        bindings,
                    };
                    if i == self.effect_passes.len() {
                        self.effect_passes.push(pass);
                    } else {
                        self.effect_passes[i] = pass;
                    }
                }
                self.active_effect_passes += 1;
            }
        }
    }

    pub(crate) fn draw_effects(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
    ) {
        use ScreenEffectStage::*;
        for effect in &self.effect_passes[..self.active_effect_passes] {
            if matches!(effect.stage, Single | BlurFirst) {
                encoder.copy_texture_to_texture(
                    self.scene_texture.as_image_copy(),
                    self.screen_copy_texture.as_image_copy(),
                    self.scene_texture.size(),
                );
            }
            let target = match effect.stage {
                BlurFirst | BlurThird => &self.blur_a_view,
                BlurSecond => &self.blur_b_view,
                Single | DonutMerge | ParallelMerge => &self.scene_view,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("AVFX screen effect"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &effect.bindings, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    pub(crate) fn glare_attachment(
        &self,
        load: wgpu::LoadOp<wgpu::Color>,
    ) -> wgpu::RenderPassColorAttachment<'_> {
        wgpu::RenderPassColorAttachment {
            view: self.msaa_glare_delta.as_ref().unwrap_or(&self.glare_delta),
            resolve_target: self.msaa_glare_delta.as_ref().map(|_| &self.glare_delta),
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        }
    }

    /// 场景 pass 的颜色附件：(渲染目标, resolve 目标)。MSAA 关闭时直接渲进
    /// 单采样 `scene_view`。
    pub(crate) fn scene_color_target(&self) -> (&wgpu::TextureView, Option<&wgpu::TextureView>) {
        match &self.msaa_scene_view {
            Some(msaa_view) => (msaa_view, Some(&self.scene_view)),
            None => (&self.scene_view, None),
        }
    }

    pub(crate) fn ensure_soft_depth_target(&mut self, device: &wgpu::Device, samples: u32) {
        if self.soft_depth_view.is_some() {
            return;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("weapon VFX soft-particle depth snapshot"),
            size: wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24Plus,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        self.soft_depth_view = Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
    }
}

pub(crate) fn create_post_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    fragment_entry: &str,
    format: wgpu::TextureFormat,
) -> SurfacePipeline {
    let descriptor = wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::REPLACE),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: None,
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    };
    SurfacePipeline::new(device, &descriptor)
}

pub(crate) fn create_post_texture_view(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    create_post_texture(device, label, width, height, wgpu::TextureUsages::empty())
        .create_view(&wgpu::TextureViewDescriptor::default())
}

pub(crate) fn create_post_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    extra_usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: POST_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | extra_usage,
        view_formats: &[],
    })
}

pub(crate) fn create_post_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
    uniform_buffer: &wgpu::Buffer,
    bloom_view: &wgpu::TextureView,
    mask_view: &wgpu::TextureView,
    label: &str,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(source_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(bloom_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(mask_view),
            },
        ],
    })
}

pub(super) fn load_scene_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    resolve: Option<&wgpu::TextureView>,
    depth: &wgpu::TextureView,
    read_only: bool,
    glare: Option<wgpu::RenderPassColorAttachment<'_>>,
) -> wgpu::RenderPass<'a> {
    let has_glare = glare.is_some();
    let attachments = [
        Some(wgpu::RenderPassColorAttachment {
            view: color,
            resolve_target: resolve,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        }),
        glare,
    ];
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(if read_only {
            "vertical fog"
        } else {
            "translucent scene"
        }),
        color_attachments: &attachments[..if has_glare { 2 } else { 1 }],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: (!read_only).then_some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    })
}
