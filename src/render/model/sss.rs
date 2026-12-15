//! Depth-equal skin coverage followed by two separable HDR passes.
use super::*;

pub(super) fn skin(b: &DrawBatch) -> bool {
    b.prepared_material.shader_family == MaterialShaderFamily::Skin
        && b.draw_role.renders_in_main_pass()
        && b.index_count > 0
        && matches!(
            b.pass(),
            PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
        )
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
        let device = &ctx.gpu.device;
        let guide = create_post_texture(
            device,
            "skin coverage, projection and view depth",
            width,
            height,
            if cfg!(test) {
                wgpu::TextureUsages::COPY_SRC
            } else {
                wgpu::TextureUsages::empty()
            },
        )
        .create_view(&Default::default());
        let intermediate = create_post_texture(
            device,
            "horizontal diffusion",
            width,
            height,
            if cfg!(test) {
                wgpu::TextureUsages::COPY_SRC
            } else {
                wgpu::TextureUsages::empty()
            },
        )
        .create_view(&Default::default());
        let msaa = (ctx.gpu.msaa_samples > 1).then(|| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("skin coverage"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: ctx.gpu.msaa_samples,
                    dimension: wgpu::TextureDimension::D2,
                    format: POST_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let groups = std::array::from_fn(|i| {
            let source = if i == 0 {
                &ctx.targets.post_process.as_ref().unwrap().scene_view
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
            scene: ctx
                .targets
                .post_process
                .as_ref()
                .unwrap()
                .scene_view
                .clone(),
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
    guides: HashMap<(MaterialLayoutKind, bool), SurfacePipeline>,
}
impl Diffusion {
    pub(super) fn prepare(
        ctx: &ModelRenderContext,
        old: Option<Self>,
        viewport: [u32; 2],
        culls: Vec<(MaterialLayoutKind, bool)>,
    ) -> Self {
        let device = &ctx.gpu.device;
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
                        count: if i == 0 { 1 } else { ctx.gpu.msaa_samples },
                        ..Default::default()
                    },
                    multiview_mask: None,
                    cache: None,
                })
            });
            Self {
                targets: Targets::new(ctx, viewport, &filters),
                filters,
                guides: HashMap::new(),
            }
        });
        if result.targets.scene != ctx.targets.post_process.as_ref().unwrap().scene_view {
            result.targets = Targets::new(ctx, viewport, &result.filters);
        }
        for (layout, cull) in culls {
            result.guides.entry((layout, cull)).or_insert_with(|| {
                create_model_pipeline_with_fragment_entry(
                    device,
                    ctx.model_shader(layout, false),
                    &ctx.gpu.model_pipeline_layout[&layout],
                    "skin coverage, projection and view depth",
                    ModelPipelineBlend::Opaque,
                    "fs_skin_guide",
                    cull,
                    ctx.gpu.msaa_samples,
                )
            });
        }
        result
    }
    pub(super) fn draw_guide(
        &self,
        encoder: &mut FrameEncoder,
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
        pass.set_bind_group(0, &ctx.frame.camera_bind_group, &[]);
        for (i, m) in instances
            .iter()
            .enumerate()
            .filter(|(_, m)| m.surfaces_visible)
        {
            for b in m.batches_for_lod(&lods[i]).filter(|b| skin(b)) {
                pass.set_vertex_buffer(0, m.asset.vertex_buffer.slice(..));
                pass.set_index_buffer(m.asset.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                self.guides[&(b.layout, !b.render_backfaces())].draw(
                    &mut pass,
                    (i, m),
                    b,
                    None,
                    auras,
                    dissolves,
                    &mut None,
                );
            }
        }
    }

    pub(super) fn diffuse(&self, encoder: &mut FrameEncoder, target: &FrameTarget, resolve: bool) {
        for i in 0..2 {
            let mut pass = if i == 0 {
                target.post_process_write(
                    encoder,
                    "horizontal skin diffusion",
                    &self.targets.intermediate,
                    wgpu::Color::TRANSPARENT,
                )
            } else {
                target.begin_scene_pass(encoder, Phase::Diffusion, resolve)
            };
            pass.set_pipeline(&self.filters[i]);
            pass.set_bind_group(0, &self.targets.groups[i], &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
impl ModelRenderContext {
    pub(crate) fn skin_attachments(&self) -> [(&'static str, &wgpu::Texture); 2] {
        let targets = &self.targets.diffusion.as_ref().unwrap().targets;
        [
            ("guide", targets.guide.texture()),
            ("horizontal", targets.intermediate.texture()),
        ]
    }
}
