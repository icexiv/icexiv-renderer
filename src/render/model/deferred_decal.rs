//! Apricot main-view mask 4. Material values are projected before lighting.
use super::*;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(super) fn receives_material_decals(batch: &DrawBatch) -> bool {
    use MaterialShaderFamily as Family;
    matches!(
        batch.pass(),
        PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
    ) && matches!(
        batch.prepared_material.shader_family,
        Family::Character
            | Family::Skin
            | Family::Iris
            | Family::CharacterStockings
            | Family::Bg
            | Family::BgUvScroll
    ) && batch.draw_role.renders_in_main_pass()
        && batch.index_count > 0
}

fn target(
    blend: Option<wgpu::BlendState>,
    write_mask: wgpu::ColorWrites,
) -> Option<wgpu::ColorTargetState> {
    Some(wgpu::ColorTargetState {
        format: FORMAT,
        blend,
        write_mask,
    })
}

fn attachment(
    view: &wgpu::TextureView,
    load: wgpu::LoadOp<wgpu::Color>,
) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        resolve_target: None,
        depth_slice: None,
        ops: wgpu::Operations {
            load,
            store: wgpu::StoreOp::Store,
        },
    })
}

fn texture(
    device: &wgpu::Device,
    viewport: [u32; 2],
    samples: u32,
    layers: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
    label: &str,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: viewport[0],
            height: viewport[1],
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

pub(super) struct MaterialDecalPass {
    pub(super) viewport: [u32; 2],
    pub(super) depth: wgpu::TextureView,
    parameter: wgpu::TextureView,
    albedo: wgpu::TextureView,
    layers: Vec<wgpu::TextureView>,
    pub(super) camera_layout: wgpu::BindGroupLayout,
    read_view: wgpu::TextureView,
    seed: HashMap<MaterialLayoutKind, [SurfacePipeline; 2]>,
    pub(super) lighting: HashMap<(MaterialLayoutKind, bool), [SurfacePipeline; 2]>,
    pub(super) camera: wgpu::BindGroup,
    project: HashMap<VfxBlendMode, wgpu::RenderPipeline>,
    resolve: wgpu::RenderPipeline,
    resolve_group: wgpu::BindGroup,
}

pub(super) fn lighting_layout() -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = visibility::camera_layout();
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 1,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::ReadOnly,
            format: FORMAT,
            view_dimension: wgpu::TextureViewDimension::D2Array,
        },
        count: None,
    });
    entries
}

fn lighting_group(
    gpu: &SharedGpu,
    camera: &wgpu::Buffer,
    maps: &visibility::Maps,
    camera_layout: &wgpu::BindGroupLayout,
    read_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    let mut entries = maps.entries(camera, &gpu.bg_noise_table);
    entries.push(wgpu::BindGroupEntry {
        binding: 1,
        resource: wgpu::BindingResource::TextureView(read_view),
    });
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("decal material lighting camera"),
        layout: camera_layout,
        entries: &entries,
    })
}

impl MaterialDecalPass {
    pub(super) fn rebind(
        &mut self,
        gpu: &SharedGpu,
        camera: &wgpu::Buffer,
        maps: &visibility::Maps,
    ) {
        self.camera = lighting_group(gpu, camera, maps, &self.camera_layout, &self.read_view);
    }

    pub(super) fn prepare_layout(
        &mut self,
        context: &ModelRenderContext,
        kind: MaterialLayoutKind,
        debug: bool,
    ) {
        if self.lighting.contains_key(&(kind, debug)) {
            return;
        }
        let device = &context.gpu.device;
        let samples = context.gpu.msaa_samples;
        let surface = |camera, entry, debug| {
            let model = context.model_shader(kind, debug);
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(entry),
                immediate_size: 0,
                bind_group_layouts: &[
                    Some(camera),
                    Some(&context.gpu.material_bind_group_layout[&kind]),
                    Some(&context.gpu.joint_bind_group_layout),
                    Some(&context.gpu.surface_overlay_bind_group_layout),
                ],
            });
            [false, true].map(|cull| {
                create_model_pipeline_with_fragment_entry(
                    device,
                    model,
                    &layout,
                    entry,
                    ModelPipelineBlend::Opaque,
                    entry,
                    cull,
                    samples,
                )
            })
        };
        // The seed always stores encoded albedo. Only the lighting pass
        // selects the same debug permutation as ordinary opaque surfaces.
        self.seed.entry(kind).or_insert_with(|| {
            surface(&context.gpu.camera_layout, "fs_decal_material_seed", false)
        });
        let lighting = surface(&self.camera_layout, "fs_decal_material_lighting", debug);
        self.lighting.insert((kind, debug), lighting);
    }
    pub(super) fn new(context: &mut ModelRenderContext, viewport: [u32; 2]) -> Self {
        use wgpu::TextureUsages as Use;
        let device = &context.gpu.device;
        let samples = context.gpu.msaa_samples;
        let uses = Use::RENDER_ATTACHMENT | Use::TEXTURE_BINDING;
        let make_view = |format, label| {
            texture(device, viewport, samples, 1, format, uses, label)
                .create_view(&Default::default())
        };
        let parameter = make_view(FORMAT, "decal material coefficient and coverage");
        let albedo = make_view(FORMAT, "decal encoded material albedo");
        let depth = make_view(wgpu::TextureFormat::Depth24Plus, "decal material depth");
        let resolved = texture(
            device,
            viewport,
            1,
            samples,
            FORMAT,
            Use::RENDER_ATTACHMENT | Use::STORAGE_BINDING,
            "decal material sample layers",
        );
        let read_view = resolved.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layers = (0..samples)
            .map(|base_array_layer| {
                resolved.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("decal material lighting camera"),
            entries: &lighting_layout(),
        });
        let camera = lighting_group(
            &context.gpu,
            &context.frame.camera_buffer,
            &context.targets.maps,
            &camera_layout,
            &read_view,
        );
        let resolver = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("decal material sample resolve"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!(concat!(env!("OUT_DIR"), "/decal_material_resolve.wgsl")).into(),
            ),
        });
        let resolve = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("decal material sample resolve"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &resolver,
                entry_point: Some("vs_resolve"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &resolver,
                entry_point: Some(if samples == 4 {
                    "fs_resolve_4x"
                } else {
                    "fs_resolve_1x"
                }),
                compilation_options: Default::default(),
                targets: &vec![target(None, wgpu::ColorWrites::ALL); samples as usize],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let binding = if samples == 4 { 2 } else { 0 };
        let resolve_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("decal material resolve sources"),
            layout: &resolve.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding,
                    resource: wgpu::BindingResource::TextureView(&parameter),
                },
                wgpu::BindGroupEntry {
                    binding: binding + 1,
                    resource: wgpu::BindingResource::TextureView(&albedo),
                },
            ],
        });
        Self {
            viewport,
            depth,
            albedo,
            parameter,
            layers,
            read_view,
            camera_layout,
            seed: HashMap::new(),
            lighting: HashMap::new(),
            camera,
            project: HashMap::new(),
            resolve,
            resolve_group,
        }
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        mode: VfxBlendMode,
        samples: u32,
    ) {
        self.project.entry(mode).or_insert_with(|| {
            let parameter_blend = wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::Src,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent::REPLACE,
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("deferred material decal"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_decal"),
                    compilation_options: Default::default(),
                    buffers: &[GpuVfxDecalVertex::LAYOUT],
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs_material_decal"),
                    compilation_options: Default::default(),
                    targets: &[
                        target(
                            Some(parameter_blend),
                            wgpu::ColorWrites::BLUE | wgpu::ColorWrites::ALPHA,
                        ),
                        target(mode.blend_state(), wgpu::ColorWrites::COLOR),
                    ],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: Some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        });
    }

    pub(super) fn draw(
        &self,
        encoder: &mut FrameEncoder,
        ctx: &ModelRenderContext,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        auras: &[&ModelVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
        batches: &[&VfxParticles],
        draws: &[(usize, VfxDrawItem)],
        groups: &[Option<wgpu::BindGroup>],
    ) {
        let mut seed = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("decal material seed"),
            color_attachments: &[attachment(
                &self.albedo,
                wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            )],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let mut state = PassStateCache::default();
        state.set_bind_group0(&mut seed, &ctx.frame.camera_bind_group);
        for (i, &model) in instances.iter().enumerate().filter(|(_, m)| {
            m.surfaces_visible
                && m.asset.vertex_buffer.size() > 0
                && m.asset.index_buffer.size() > 0
        }) {
            state.set_vertex_buffer(&mut seed, &model.asset.vertex_buffer);
            state.set_index_buffer(&mut seed, &model.asset.index_buffer);
            for phase in [PreparedRenderPass::Opaque, PreparedRenderPass::Cutout] {
                for batch in model
                    .batches_for_lod(&lods[i])
                    .filter(|b| b.pass() == phase && receives_material_decals(b))
                {
                    self.seed[&batch.layout][usize::from(!batch.render_backfaces())].draw_cached(
                        &mut seed,
                        &mut state,
                        (i, model),
                        batch,
                        None,
                        auras,
                        dissolves,
                        &mut None,
                    );
                }
            }
        }
        drop(seed);
        let mut project = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main-view GBuffer decals"),
            color_attachments: &[
                attachment(
                    &self.parameter,
                    wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.,
                        g: 0.,
                        b: 1.,
                        a: 0.,
                    }),
                ),
                attachment(&self.albedo, wgpu::LoadOp::Load),
            ],
            ..Default::default()
        });
        project.set_bind_group(0, &ctx.frame.vfx_camera, &[]);
        project.set_vertex_buffer(0, ctx.gpu.vfx_decal_vertex_buffer.slice(..));
        project.set_index_buffer(
            ctx.gpu.vfx_decal_index_buffer.slice(..),
            wgpu::IndexFormat::Uint16,
        );
        for &(batch, item) in draws {
            let VfxDrawItem::Decal(range, _) = item else {
                continue;
            };
            project.set_pipeline(&self.project[&range.blend_mode]);
            project.set_bind_group(1, &batches[batch].bind_groups[range.group], &[]);
            project.set_bind_group(2, groups[batch].as_ref().unwrap(), &[]);
            project.draw_indexed(
                0..VFX_DECAL_CUBE_INDICES.len() as u32,
                0,
                range.start..range.start + range.count,
            );
        }
        drop(project);
        let views: Vec<_> = self
            .layers
            .iter()
            .map(|v| attachment(v, wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)))
            .collect();
        let mut resolve = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("decal material sample resolve"),
            color_attachments: &views,
            ..Default::default()
        });
        resolve.set_pipeline(&self.resolve);
        resolve.set_bind_group(0, &self.resolve_group, &[]);
        resolve.draw(0..3, 0..1);
    }
}
