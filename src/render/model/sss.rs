//! A single depth-writing MRT shades all eligible rows. Its scene/glare outputs
//! are final for ordinary pixels. Fur and diffusion share the other two slots.
use super::*;

impl Scattering {
    pub(super) fn any(self) -> bool {
        self.fur || self.diffuse
    }
}

pub(super) fn active(batch: &DrawBatch, options: ModelRenderOptions) -> Scattering {
    if options.debug_mode != ModelDebugMode::Final
        || !batch.scattering.any()
        || !batch.draw_role.renders_in_main_pass()
        || batch.index_count == 0
        || batch.solid_pass().is_none()
    {
        return Scattering::default();
    }
    let enabled = if batch.prepared_material.shader_family == MaterialShaderFamily::Skin {
        options.skin_screen_diffusion && options.skin_diffusion_strength > 0.
    } else {
        options.material_diffusion
    };
    Scattering {
        diffuse: batch.scattering.diffuse && enabled,
        fur: batch.scattering.fur && options.fur_blur != FurBlurMode::Off,
    }
}

fn texture(
    device: &wgpu::Device,
    label: &str,
    [width, height]: [u32; 2],
    samples: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: POST_FORMAT,
            usage: usage
                | wgpu::TextureUsages::TEXTURE_BINDING
                | if cfg!(test) && samples == 1 {
                    wgpu::TextureUsages::COPY_SRC
                } else {
                    wgpu::TextureUsages::empty()
                },
            view_formats: &[],
        })
        .create_view(&Default::default())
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

struct Filters {
    scratch: wgpu::TextureView,
    pipelines: [wgpu::RenderPipeline; 2],
    layout: wgpu::BindGroupLayout,
}

pub(super) fn entries(fur: bool, samples: u32) -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut list: Vec<_> = (0..=5)
        .filter(|&binding| match binding {
            3 | 4 => samples == 4,
            5 => !fur,
            _ => true,
        })
        .map(|binding| {
            let multisampled = matches!(binding, 3 | 4);
            wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float {
                        filterable: !fur && !multisampled,
                    },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled,
                },
                count: None,
            }
        })
        .collect();
    if !fur {
        list.push(wgpu::BindGroupLayoutEntry {
            binding: 6,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        });
        list.push(wgpu::BindGroupLayoutEntry {
            binding: 7,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
    }
    list
}

impl Filters {
    fn new(ctx: &ModelRenderContext, size: [u32; 2], fur: bool) -> Self {
        let device = &ctx.gpu.device;
        let samples = ctx.gpu.msaa_samples;
        let code = match (fur, samples == 4) {
            (true, false) => include_str!(concat!(env!("OUT_DIR"), "/fur_1x.wgsl")),
            (true, true) => include_str!(concat!(env!("OUT_DIR"), "/fur_4x.wgsl")),
            (false, false) => include_str!(concat!(env!("OUT_DIR"), "/sss_1x.wgsl")),
            (false, true) => include_str!(concat!(env!("OUT_DIR"), "/sss_4x.wgsl")),
        };
        let label = if fur {
            "fur scene snapshot"
        } else {
            "horizontal diffusion"
        };
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let scratch = texture(
            device,
            label,
            size,
            1,
            if fur {
                wgpu::TextureUsages::COPY_DST
            } else {
                wgpu::TextureUsages::RENDER_ATTACHMENT
            },
        );
        let entries = if fur {
            ["fs_directional", "fs_finish"]
        } else {
            ["fs_x", "fs_y"]
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &self::entries(fur, samples),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            immediate_size: 0,
            bind_group_layouts: &[Some(&layout)],
        });
        let pipelines = entries.map(|entry| {
            let mut target: wgpu::ColorTargetState = POST_FORMAT.into();
            if entry == "fs_y" {
                target.blend = Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::One,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent::REPLACE,
                });
                target.write_mask = wgpu::ColorWrites::COLOR;
            }
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_filter"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    targets: &[Some(target)],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: if entry == "fs_x" { 1 } else { samples },
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        });
        Self {
            scratch,
            pipelines,
            layout,
        }
    }
}

pub(super) struct ScatterPass {
    viewport: [u32; 2],
    guide: Layer,
    light: Layer,
    fur: Option<Filters>,
    diffusion: Option<Filters>,
    surfaces: HashMap<(MaterialLayoutKind, bool, bool), SurfacePipeline>,
}

impl ScatterPass {
    pub(super) fn release_inactive(&mut self, plan: &FramePlan) {
        if !plan.active(Phase::Diffusion) {
            self.diffusion = None;
        }
        if !plan.active(Phase::FurSnapshot) {
            self.fur = None;
        }
    }

    pub(super) fn prepare(
        ctx: &ModelRenderContext,
        old: Option<Self>,
        viewport: [u32; 2],
        plan: &FramePlan,
        keys: Vec<(MaterialLayoutKind, bool, bool)>,
    ) -> Self {
        let device = &ctx.gpu.device;
        let samples = ctx.gpu.msaa_samples;
        let layer = |name| {
            let make = |n| {
                texture(
                    device,
                    name,
                    viewport,
                    n,
                    wgpu::TextureUsages::RENDER_ATTACHMENT,
                )
            };
            Layer {
                resolved: make(1),
                msaa: (samples > 1).then(|| make(samples)),
            }
        };
        let mut result = old
            .filter(|p| p.viewport == viewport)
            .unwrap_or_else(|| Self {
                viewport,
                guide: layer("scatter guide"),
                light: layer("scatter light and depth"),
                fur: None,
                diffusion: None,
                surfaces: HashMap::new(),
            });
        if plan.active(Phase::FurSnapshot) {
            result
                .fur
                .get_or_insert_with(|| Filters::new(ctx, viewport, true));
        }
        if plan.active(Phase::Diffusion) {
            result
                .diffusion
                .get_or_insert_with(|| Filters::new(ctx, viewport, false));
        }
        for (layout, cull, receiver) in keys {
            let decal = receiver && plan.active(Phase::DecalSeed);
            result
                .surfaces
                .entry((layout, cull, decal))
                .or_insert_with(|| {
                    let projected;
                    let pipeline_layout = if decal {
                        projected =
                            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                                label: Some("projected scattering surface"),
                                immediate_size: 0,
                                bind_group_layouts: &[
                                    Some(
                                        &ctx.targets
                                            .material_decals
                                            .as_ref()
                                            .unwrap()
                                            .camera_layout,
                                    ),
                                    Some(&ctx.gpu.material_bind_group_layout[&layout]),
                                    Some(&ctx.gpu.joint_bind_group_layout),
                                    Some(&ctx.gpu.surface_overlay_bind_group_layout),
                                ],
                            });
                        &projected
                    } else {
                        &ctx.gpu.model_pipeline_layout[&layout]
                    };
                    create_model_pipeline_with_fragment_entry(
                        device,
                        ctx.model_shader(layout, false),
                        pipeline_layout,
                        "scattering MRT",
                        ModelPipelineBlend::Opaque,
                        if decal {
                            "fs_scatter_decal"
                        } else {
                            "fs_scatter"
                        },
                        cull,
                        samples,
                    )
                });
        }
        result
    }

    pub(super) fn draw(
        &self,
        encoder: &mut FrameEncoder,
        ctx: &ModelRenderContext,
        target: &FrameTarget,
        view: &SceneView,
        resolve: bool,
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        let (color, resolved) = target.post.scene_color_target();
        let resolve_target = resolved.filter(|_| resolve);
        encoder.stats.scene_resolves += usize::from(resolve_target.is_some());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("scattering MRT"),
            color_attachments: &[
                Some(wgpu::RenderPassColorAttachment {
                    view: color,
                    resolve_target,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(target.post.glare_attachment(wgpu::LoadOp::Load)),
                self.light.attachment(),
                self.guide.attachment(),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: target.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let mut state = PassStateCache::default();
        for (i, &m) in view
            .instances
            .iter()
            .enumerate()
            .filter(|(_, m)| m.surfaces_visible)
        {
            for b in super::view::solid_batches(m, &view.lods[i])
                .filter(|b| active(b, view.options).any())
            {
                let decal = ctx
                    .targets
                    .material_decals
                    .as_ref()
                    .filter(|_| receives_material_decals(b));
                state.set_bind_group0(
                    &mut pass,
                    decal.map_or(&ctx.frame.camera_bind_group, |p| &p.camera),
                );
                state.set_vertex_buffer(&mut pass, &m.asset.vertex_buffer);
                state.set_index_buffer(&mut pass, &m.asset.index_buffer);
                self.surfaces[&(b.layout, !b.render_backfaces(), decal.is_some())].draw_cached(
                    &mut pass,
                    &mut state,
                    (i, m),
                    b,
                    None,
                    view.auras,
                    view.dissolves,
                    capture,
                );
            }
        }
    }

    pub(super) fn filter(
        &self,
        encoder: &mut FrameEncoder,
        ctx: &ModelRenderContext,
        target: &FrameTarget,
        phase: Phase,
        resolve: bool,
    ) {
        if phase == Phase::FurSnapshot {
            target.snapshot_scene(encoder, self.fur.as_ref().unwrap().scratch.texture());
            encoder.stats.fur_copy_bytes +=
                u64::from(self.viewport[0]) * u64::from(self.viewport[1]) * 8;
            return;
        }
        let diffuse = phase == Phase::Diffusion;
        let filters = if diffuse {
            self.diffusion.as_ref()
        } else {
            self.fur.as_ref()
        }
        .unwrap();
        for (i, pipeline) in filters.pipelines.iter().enumerate() {
            if !diffuse && (i == 1) != (phase == Phase::FurFinish) {
                continue;
            }
            let horizontal = diffuse && i == 0;
            let source = if horizontal {
                &self.light.resolved
            } else {
                &filters.scratch
            };
            let mut views = vec![&self.guide.resolved, &self.light.resolved, source];
            views.extend(self.guide.msaa.iter());
            views.extend(self.light.msaa.iter());
            let mut entries: Vec<_> = views
                .iter()
                .enumerate()
                .map(|(i, v)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: wgpu::BindingResource::TextureView(v),
                })
                .collect();
            if diffuse {
                entries.push(wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&target.post.glare_delta),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&ctx.gpu.post_sampler),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 7,
                    resource: ctx.frame.camera_buffer.as_entire_binding(),
                });
            }
            let group = encoder.cache.bind(
                &ctx.gpu.device,
                &wgpu::BindGroupDescriptor {
                    label: Some("scatter filter inputs"),
                    layout: &filters.layout,
                    entries: &entries,
                },
            );
            let mut pass = if horizontal {
                target.post_process_write(
                    encoder,
                    "horizontal diffusion",
                    &filters.scratch,
                    wgpu::Color::TRANSPARENT,
                )
            } else {
                let (view, resolved) = target.post.scene_color_target();
                let resolve_target = resolved.filter(|_| resolve);
                encoder.stats.scene_resolves += usize::from(resolve_target.is_some());
                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some(phase.label()),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        resolve_target,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
            };
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
impl ModelRenderContext {
    pub(crate) fn scattering_attachments(&self) -> Vec<(&'static str, &wgpu::Texture)> {
        let Some(p) = &self.targets.scattering else {
            return vec![];
        };
        let mut out = vec![
            ("light", p.light.resolved.texture()),
            ("guide", p.guide.resolved.texture()),
        ];
        if let Some(d) = &p.diffusion {
            out.push(("horizontal", d.scratch.texture()));
        }
        if let Some(f) = &p.fur {
            out.push(("fur", f.scratch.texture()));
        }
        out
    }
}
