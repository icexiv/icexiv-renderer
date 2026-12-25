//! Weighted blended transparency. Ordered surfaces split accumulation runs,
//! preserving the global queue at each refraction or multiply draw.
use super::*;

pub(super) fn eligible(batch: &DrawBatch, options: ModelRenderOptions) -> bool {
    options.weighted_oit
        && options.debug_mode == ModelDebugMode::Final
        && batch.pass() == PreparedRenderPass::Transparent
        && !matches!(
            batch.prepared_material.shader_family,
            MaterialShaderFamily::CharacterOcclusion | MaterialShaderFamily::Water
        )
        && !refraction::uses_screen_refraction(batch, options)
        && !(options.dither_depth_prepass && batch.uses_dither_depth_prepass())
}

pub(super) struct Oit {
    pipeline: wgpu::RenderPipeline,
    viewport: [u32; 2],
    views: [wgpu::TextureView; 3],
    group: wgpu::BindGroup,
}

impl Oit {
    pub(super) fn prepare(
        slot: &mut Option<Self>,
        pipeline_cache: &mut Option<wgpu::RenderPipeline>,
        device: &wgpu::Device,
        viewport: [u32; 2],
        samples: u32,
    ) {
        if slot.as_ref().is_some_and(|old| old.viewport == viewport) {
            return;
        }
        let pipeline = pipeline_cache
            .get_or_insert_with(|| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("OIT composite"),
                    source: wgpu::ShaderSource::Wgsl(shaders::oit().into()),
                });
                let target = Some(wgpu::ColorTargetState {
                    format: POST_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                });
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("OIT composite"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some(if samples == 1 { "fs_main" } else { "fs_ms" }),
                        targets: &[target.clone(), target],
                        compilation_options: Default::default(),
                    }),
                    primitive: Default::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth24Plus,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::Always),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    multiview_mask: None,
                    cache: None,
                })
            })
            .clone();
        let views = [POST_FORMAT, wgpu::TextureFormat::R8Unorm, POST_FORMAT].map(|format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("OIT accumulation"),
                    size: wgpu::Extent3d {
                        width: viewport[0],
                        height: viewport[1],
                        depth_or_array_layers: 1,
                    },
                    format,
                    sample_count: samples,
                    mip_level_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let entries: [_; 3] = std::array::from_fn(|i| wgpu::BindGroupEntry {
            binding: i as u32 + if samples == 1 { 0 } else { 3 },
            resource: wgpu::BindingResource::TextureView(&views[i]),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("OIT inputs"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        *slot = Some(Self {
            pipeline,
            viewport,
            views,
            group,
        });
    }

    pub(super) fn begin<'a>(
        &self,
        encoder: &'a mut FrameEncoder,
        depth: &wgpu::TextureView,
    ) -> wgpu::RenderPass<'a> {
        let attachments = [0, 1, 2].map(|i| {
            Some(wgpu::RenderPassColorAttachment {
                view: &self.views[i],
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(if i == 1 {
                        wgpu::Color::WHITE
                    } else {
                        wgpu::Color::TRANSPARENT
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("OIT accumulation"),
            color_attachments: &attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            ..Default::default()
        })
    }

    pub(super) fn composite(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}
