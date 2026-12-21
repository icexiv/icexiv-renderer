//! Shade skin once against opaque depth, then diffuse its irradiance before transparency.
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
struct Layer {
    resolved: wgpu::TextureView,
    msaa: Option<wgpu::TextureView>,
}

impl Layer {
    fn attachment(&self) -> Option<wgpu::RenderPassColorAttachment<'_>> {
        Some(wgpu::RenderPassColorAttachment {
            view: self.msaa.as_ref().unwrap_or(&self.resolved),
            resolve_target: self.msaa.as_ref().map(|_| &self.resolved),
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })
    }
}
struct Targets {
    viewport: [u32; 2],
    residual: Layer,
    light: Layer,
    albedo: Layer,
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
        let samples = ctx.gpu.msaa_samples;
        let make = |label, sample_count| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count,
                    dimension: wgpu::TextureDimension::D2,
                    format: POST_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING
                        | if cfg!(test) && sample_count == 1 {
                            wgpu::TextureUsages::COPY_SRC
                        } else {
                            wgpu::TextureUsages::empty()
                        },
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let layer = |label| Layer {
            resolved: make(label, 1),
            msaa: (samples > 1).then(|| make(label, samples)),
        };
        let residual = layer("skin specular and emission");
        let light = layer("skin irradiance and projected depth");
        let albedo = layer("skin sqrt albedo and coverage");
        let intermediate = make("horizontal diffusion", 1);
        let groups = std::array::from_fn(|i| {
            let mut views = vec![
                if i == 0 {
                    &light.resolved
                } else {
                    &intermediate
                },
                &albedo.resolved,
            ];
            if i == 1 {
                views.push(&residual.resolved);
                views.extend(albedo.msaa.iter());
            }
            let entries = views
                .into_iter()
                .enumerate()
                .map(|(binding, v)| wgpu::BindGroupEntry {
                    binding: binding as u32,
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect::<Vec<_>>();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("diffusion inputs"),
                layout: &filters[i].get_bind_group_layout(0),
                entries: &entries,
            })
        });
        Self {
            viewport,
            residual,
            light,
            albedo,
            intermediate,
            groups,
        }
    }
}
pub(super) struct Diffusion {
    targets: Targets,
    filters: [wgpu::RenderPipeline; 2],
    skin_pipelines: HashMap<(MaterialLayoutKind, bool), SurfacePipeline>,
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
                        entry_point: Some(if i == 0 {
                            "fs_x"
                        } else if ctx.gpu.msaa_samples == 1 {
                            "fs_y"
                        } else {
                            "fs_y_msaa"
                        }),
                        targets: &[Some(POST_FORMAT.into()), Some(POST_FORMAT.into())][..i + 1],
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
                skin_pipelines: HashMap::new(),
            }
        });
        if result.targets.viewport != viewport {
            result.targets = Targets::new(ctx, viewport, &result.filters);
        }
        for (layout, cull) in culls {
            result
                .skin_pipelines
                .entry((layout, cull))
                .or_insert_with(|| {
                    create_model_pipeline_with_fragment_entry(
                        device,
                        ctx.model_shader(layout, false),
                        &ctx.gpu.model_pipeline_layout[&layout],
                        "skin MRT",
                        ModelPipelineBlend::Opaque,
                        "fs_skin",
                        cull,
                        ctx.gpu.msaa_samples,
                    )
                });
        }
        result
    }
    pub(super) fn draw_skin(
        &self,
        encoder: &mut FrameEncoder,
        ctx: &ModelRenderContext,
        depth: &wgpu::TextureView,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        auras: &[&ModelVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        let t = &self.targets;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("skin MRT"),
            color_attachments: &[
                t.residual.attachment(),
                t.light.attachment(),
                t.albedo.attachment(),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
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
                self.skin_pipelines[&(b.layout, !b.render_backfaces())].draw(
                    &mut pass,
                    (i, m),
                    b,
                    None,
                    auras,
                    dissolves,
                    capture,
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
    pub(crate) fn skin_attachments(&self) -> [(&'static str, &wgpu::Texture); 4] {
        let targets = &self.targets.diffusion.as_ref().unwrap().targets;
        [
            ("light", targets.light.resolved.texture()),
            ("albedo", targets.albedo.resolved.texture()),
            ("residual", targets.residual.resolved.texture()),
            ("horizontal", targets.intermediate.texture()),
        ]
    }
}
