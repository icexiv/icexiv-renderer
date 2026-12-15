use super::*;

/// The same descriptor used to create the GPU pipeline, retained for frame inspection.
pub struct PipelineInspection {
    pub label: String,
    pub vertex: String,
    pub fragment: String,
    pub primitive: wgpu::PrimitiveState,
    pub depth: Option<wgpu::DepthStencilState>,
    pub target: wgpu::ColorTargetState,
    pub samples: u32,
    pub vertex_stride: u64,
    pub attributes: Vec<wgpu::VertexAttribute>,
}

pub(crate) struct SurfacePipeline {
    pub(crate) gpu: wgpu::RenderPipeline,
    pub(crate) state: std::sync::Arc<PipelineInspection>,
}

impl SurfacePipeline {
    pub(crate) fn new(device: &wgpu::Device, desc: &wgpu::RenderPipelineDescriptor<'_>) -> Self {
        // Inspection exposes the scene-color target and the model vertex layout.
        let fragment = desc.fragment.as_ref().expect("surface fragment stage");
        let buffer = desc.vertex.buffers.first();
        Self {
            gpu: device.create_render_pipeline(desc),
            state: std::sync::Arc::new(PipelineInspection {
                label: desc.label.unwrap_or_default().into(),
                vertex: desc.vertex.entry_point.unwrap_or_default().into(),
                fragment: fragment.entry_point.unwrap_or_default().into(),
                primitive: desc.primitive,
                depth: desc.depth_stencil.clone(),
                target: fragment.targets[0].clone().expect("surface color target"),
                samples: desc.multisample.count,
                vertex_stride: buffer.map_or(0, |b| b.array_stride),
                attributes: buffer.map_or_else(Vec::new, |b| b.attributes.to_vec()),
            }),
        }
    }
}

pub(crate) fn create_sky_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    camera_layout: &wgpu::BindGroupLayout,
    layers: Option<&wgpu::BindGroupLayout>,
    msaa_samples: u32,
) -> wgpu::RenderPipeline {
    let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("world sky"),
        bind_group_layouts: &[Some(camera_layout), layers][..1 + usize::from(layers.is_some())],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("world sky"),
        layout: Some(&sky_layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_weather_sky"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if layers.is_some() { "fs_retail_sky" } else { "fs_weather_sky" }),
            targets: &[
                Some(POST_FORMAT.into()),
                Some(wgpu::ColorTargetState {
                    write_mask: wgpu::ColorWrites::empty(),
                    ..POST_FORMAT.into()
                }),
            ],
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
            count: msaa_samples,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    })
}

pub(crate) fn create_model_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    blend_mode: ModelPipelineBlend,
    cull_backfaces: bool,
    sample_count: u32,
) -> SurfacePipeline {
    create_model_pipeline_with_fragment_entry(
        device,
        shader,
        layout,
        label,
        blend_mode,
        blend_mode.fragment_entry(),
        cull_backfaces,
        sample_count,
    )
}

pub(crate) fn create_model_pipeline_with_fragment_entry(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    blend_mode: ModelPipelineBlend,
    fragment_entry: &str,
    cull_backfaces: bool,
    sample_count: u32,
) -> SurfacePipeline {
    let blend = blend_mode.blend_state();
    let target = Some(wgpu::ColorTargetState {
        format: POST_FORMAT,
        blend,
        write_mask: blend_mode.color_write_mask(),
    });
    let model_targets = [target.clone(), target];
    let oit_targets;
    let targets = match fragment_entry {
        "fs_skin_guide" | "fs_mirror" | "fs_mirror_alpha" | "fs_decal_material_seed" => &model_targets[..1],
        "fs_oit" => {
            let reveal = wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::Zero,
                dst_factor: wgpu::BlendFactor::OneMinusSrc,
                operation: wgpu::BlendOperation::Add,
            };
            oit_targets = [model_targets[0].clone(), Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::R8Unorm,
                blend: Some(wgpu::BlendState { color: reveal, alpha: reveal }),
                write_mask: wgpu::ColorWrites::RED,
            }), model_targets[1].clone()];
            &oit_targets[..]
        },
        _ => &model_targets[..],
    };
    let descriptor = wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_main"),
            buffers: &[GpuVertex::layout()],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            targets,
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: if fragment_entry.starts_with("fs_mirror") {
                wgpu::FrontFace::Cw
            } else {
                wgpu::FrontFace::Ccw
            },
            cull_mode: cull_backfaces.then_some(wgpu::Face::Back),
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(
                fragment_entry != "fs_skin_guide" && blend_mode.writes_depth(),
            ),
            depth_compare: Some(if fragment_entry == "fs_skin_guide" {
                wgpu::CompareFunction::Equal
            } else {
                blend_mode.depth_compare()
            }),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    };
    SurfacePipeline::new(device, &descriptor)
}

pub(crate) fn create_outline_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    label: &str,
    sample_count: u32,
) -> SurfacePipeline {
    let descriptor = wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_outline"),
            buffers: &[GpuVertex::layout()],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_outline"),
            targets: &[Some(POST_FORMAT.into()), Some(POST_FORMAT.into())],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Front),
            polygon_mode: wgpu::PolygonMode::Fill,
            unclipped_depth: false,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 1.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState {
            count: sample_count,
            ..Default::default()
        },
        multiview_mask: None,
        cache: None,
    };
    SurfacePipeline::new(device, &descriptor)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ModelPipelineBlend {
    Opaque,
    DitherDepth,
    VerticalFog,
    VerticalFogDepth,
    Weighted,
    Alpha,
    DitherAlpha,
    Multiply,
    Additive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ModelPipelineKey {
    Surface {
        layout: MaterialLayoutKind,
        debug: bool,
        blend: ModelPipelineBlend,
        lightshaft: bool,
        cull_backfaces: bool,
        sample_count: u32,
    },
    Outline {
        layout: MaterialLayoutKind,
        sample_count: u32,
    },
}

impl ModelPipelineKey {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Surface {
                blend: ModelPipelineBlend::Opaque,
                cull_backfaces: false,
                ..
            } => "weapon model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Opaque,
                cull_backfaces: true,
                ..
            } => "weapon culled model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::DitherDepth,
                cull_backfaces: false,
                ..
            } => "weapon dither depth pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::DitherDepth,
                cull_backfaces: true,
                ..
            } => "weapon dither depth culled pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Alpha,
                cull_backfaces: false,
                ..
            } => "weapon transparent model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Alpha,
                cull_backfaces: true,
                ..
            } => "weapon transparent culled model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::DitherAlpha,
                cull_backfaces: false,
                ..
            } => "weapon dithered transparent model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::DitherAlpha,
                cull_backfaces: true,
                ..
            } => "weapon dithered transparent culled model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Multiply,
                cull_backfaces: false,
                ..
            } => "weapon multiply occlusion model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Multiply,
                cull_backfaces: true,
                ..
            } => "weapon multiply occlusion culled model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Additive,
                lightshaft: true,
                cull_backfaces: false,
                ..
            } => "weapon lightshaft pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Additive,
                lightshaft: true,
                cull_backfaces: true,
                ..
            } => "weapon lightshaft culled pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Additive,
                lightshaft: false,
                cull_backfaces: false,
                ..
            } => "weapon additive model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::Additive,
                lightshaft: false,
                cull_backfaces: true,
                ..
            } => "weapon additive culled model pipeline",
            Self::Surface {
                blend: ModelPipelineBlend::VerticalFog,
                ..
            } => "vertical fog color",
            Self::Surface {
                blend: ModelPipelineBlend::VerticalFogDepth,
                ..
            } => "vertical fog depth",
            Self::Surface { blend: ModelPipelineBlend::Weighted, .. } => "weighted transparency",
            Self::Outline { .. } => "weapon outline pipeline",
        }
    }
}

impl ModelPipelineBlend {
    pub(crate) fn blend_state(self) -> Option<wgpu::BlendState> {
        match self {
            Self::Opaque | Self::DitherDepth | Self::VerticalFogDepth => None,
            Self::VerticalFog => Some(wgpu::BlendState {
                color: wgpu::BlendState::ALPHA_BLENDING.color,
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
            ModelPipelineBlend::Alpha | ModelPipelineBlend::DitherAlpha => {
                Some(wgpu::BlendState::ALPHA_BLENDING)
            }
            ModelPipelineBlend::Multiply => Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::Src,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
            ModelPipelineBlend::Weighted | ModelPipelineBlend::Additive => Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                },
            }),
        }
    }

    pub(crate) fn writes_depth(self) -> bool {
        matches!(
            self,
            Self::Opaque | Self::DitherDepth | Self::VerticalFogDepth
        )
    }

    pub(crate) fn depth_compare(self) -> wgpu::CompareFunction {
        match self {
            ModelPipelineBlend::DitherAlpha => wgpu::CompareFunction::Equal,
            _ => wgpu::CompareFunction::LessEqual,
        }
    }

    pub(crate) fn fragment_entry(self) -> &'static str {
        match self {
            ModelPipelineBlend::Weighted => "fs_oit",
            ModelPipelineBlend::DitherDepth => "fs_dither_depth",
            _ => "fs_main",
        }
    }

    pub(crate) fn color_write_mask(self) -> wgpu::ColorWrites {
        match self {
            Self::DitherDepth | Self::VerticalFogDepth => wgpu::ColorWrites::empty(),
            _ => wgpu::ColorWrites::ALL,
        }
    }
}
