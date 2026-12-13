//! Depth-equal skin coverage followed by two separable HDR passes.
use super::*;

pub(super) fn skin(b: &DrawBatch) -> bool {
    b.prepared_material.shader_family == MaterialShaderFamily::Skin
        && b.draw_role.renders_in_main_pass()
        && b.index_count > 0
        && matches!(b.pass(), PreparedRenderPass::Opaque | PreparedRenderPass::Cutout)
}
struct Targets {
    scene: wgpu::TextureView,
    guide: wgpu::TextureView,
    msaa: Option<wgpu::TextureView>,
    intermediate: wgpu::TextureView,
    groups: [wgpu::BindGroup; 2],
}
impl Targets {
    fn new(
        ctx: &ModelRenderContext,
        viewport: [u32; 2],
        filters: &[wgpu::RenderPipeline; 2],
    ) -> Self {
        let [width, height] = viewport;
        let device = &ctx.device;
        let guide = create_post_texture_view(device, "skin coverage, projection and view depth", width, height);
        let intermediate = create_post_texture_view(device, "horizontal diffusion", width, height);
        let msaa = (ctx.msaa_samples > 1).then(|| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("skin coverage"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: ctx.msaa_samples,
                    dimension: wgpu::TextureDimension::D2,
                    format: POST_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let groups = std::array::from_fn(|i| {
            let source = if i == 0 {
                &ctx.post_process.as_ref().unwrap().scene_view
            } else {
                &intermediate
            };
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("diffusion inputs"),
                layout: &filters[i].get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&guide),
                    },
                ],
            })
        });
        Self {
            scene: ctx.post_process.as_ref().unwrap().scene_view.clone(),
            guide,
            msaa,
            intermediate,
            groups,
        }
    }
}
pub(super) struct Diffusion {
    targets: Targets,
    filters: [wgpu::RenderPipeline; 2],
    guides: [Option<SurfacePipeline>; 2],
}
impl Diffusion {
    pub(super) fn prepare(
        ctx: &ModelRenderContext,
        old: Option<Self>,
        viewport: [u32; 2],
        culls: [bool; 2],
    ) -> Self {
        let device = &ctx.device;
        let mut result = old.unwrap_or_else(|| {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("skin diffusion"),
                source: wgpu::ShaderSource::Wgsl(
                    include_str!(concat!(env!("OUT_DIR"), "/sss.wgsl")).into(),
                ),
            });
            let filters = std::array::from_fn(|i| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("skin diffusion"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_sss"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(["fs_x", "fs_y"][i]),
                        targets: &[Some(POST_FORMAT.into())],
                        compilation_options: Default::default(),
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState {
                        count: if i == 0 { 1 } else { ctx.msaa_samples },
                        ..Default::default()
                    },
                    multiview_mask: None,
                    cache: None,
                })
            });
            Self {
                targets: Targets::new(ctx, viewport, &filters),
                filters,
                guides: [None, None],
            }
        });
        if result.targets.scene != ctx.post_process.as_ref().unwrap().scene_view {
            result.targets = Targets::new(ctx, viewport, &result.filters);
        }
        for (i, needed) in culls.into_iter().enumerate() {
            if needed {
                result.guides[i].get_or_insert_with(|| {
                    create_model_pipeline_with_fragment_entry(
                        device,
                        ctx.model_shader.as_ref().unwrap(),
                        &ctx.model_pipeline_layout,
                        "skin coverage, projection and view depth",
                        ModelPipelineBlend::Opaque,
                        "fs_skin_guide",
                        i == 1,
                        ctx.msaa_samples,
                    )
                });
            }
        }
        result
    }
    pub(super) fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        ctx: &ModelRenderContext,
        depth: &wgpu::TextureView,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        auras: &[&WeaponVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) {
        let t = &self.targets;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("skin coverage"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: t.msaa.as_ref().unwrap_or(&t.guide),
                resolve_target: t.msaa.as_ref().map(|_| &t.guide),
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: None,
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &ctx.camera_bind_group, &[]);
        for (i, m) in instances
            .iter()
            .enumerate()
            .filter(|(_, m)| m.surfaces_visible)
        {
            for b in m.batches_for_lod(&lods[i]).filter(|b| skin(b)) {
                pass.set_vertex_buffer(0, m.asset.vertex_buffer.slice(..));
                pass.set_index_buffer(m.asset.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                self.guides[usize::from(!b.render_backfaces())]
                    .as_ref()
                    .unwrap()
                    .draw(&mut pass, (i, m), b, None, auras, dissolves, &mut None);
            }
        }
        drop(pass);
        let (scene, resolve) = ctx.post_process.as_ref().unwrap().scene_color_target();
        for (i, (view, resolve_target, load)) in [
            (
                &t.intermediate,
                None,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            ),
            (scene, resolve, wgpu::LoadOp::Load),
        ]
        .into_iter()
        .enumerate()
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("diffuse skin"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.filters[i]);
            pass.set_bind_group(0, &t.groups[i], &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
