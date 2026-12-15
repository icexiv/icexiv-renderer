use super::*;
impl ModelRenderContext {
    /// MSAA 变体：`msaa_samples` 为场景 HDR 目标与全部场景管线的采样数
    /// （1 = 关闭，4 = 4x 多重采样，bloom/compose 前 resolve 到单采样纹理）。
    pub fn new_with_msaa(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        msaa_samples: u32,
    ) -> Self {
        let msaa_samples = if msaa_samples >= 3 { 4 } else { 1 };

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weapon camera uniform"),
            size: std::mem::size_of::<CameraUniform>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bg_noise_table = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("static cNoiseTables0"),
            contents: bytemuck::cast_slice(&CLIENT_BG_NOISE),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let visibility_buffer = visibility::buffer(&device, point_shadow::BUFFER_BYTES);
        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon camera bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    visibility::layout_entry(),
                    visibility::noise_layout(),
                ],
            });

        let camera_bind_group = visibility::camera_group(
            &device,
            &camera_bind_group_layout,
            &camera_buffer,
            &visibility_buffer,
            &bg_noise_table,
        );

        let material_bind_group_layout: HashMap<_, _> = MaterialLayoutKind::ALL
            .iter()
            .map(|&kind| {
                (
                    kind,
                    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some("model material bind group layout"),
                        entries: &kind
                            .bindings()
                            .iter()
                            .map(|&binding| {
                                if binding == 14 {
                                    return cube_texture_layout_entry(binding);
                                }
                                wgpu::BindGroupLayoutEntry {
                                    binding,
                                    visibility: if binding == 0 {
                                        wgpu::ShaderStages::VERTEX_FRAGMENT
                                    } else {
                                        wgpu::ShaderStages::FRAGMENT
                                    },
                                    ty: match binding {
                                        0 | 15..=17 | 32 => wgpu::BindingType::Buffer {
                                            ty: if matches!(binding, 0 | 17) {
                                                wgpu::BufferBindingType::Uniform
                                            } else {
                                                wgpu::BufferBindingType::Storage { read_only: true }
                                            },
                                            has_dynamic_offset: false,
                                            min_binding_size: None,
                                        },
                                        18..=22 => wgpu::BindingType::Sampler(
                                            wgpu::SamplerBindingType::Filtering,
                                        ),
                                        _ => wgpu::BindingType::Texture {
                                            sample_type: wgpu::TextureSampleType::Float {
                                                filterable: true,
                                            },
                                            view_dimension: wgpu::TextureViewDimension::D2,
                                            multisampled: false,
                                        },
                                    },
                                    count: None,
                                }
                            })
                            .collect::<Vec<_>>(),
                    }),
                )
            })
            .collect();

        let neutral_dissolve = DissolveBuffers::new(&device, &queue, [None; 2], [0; 2], 0, None)
            .expect("neutral 1x1 Dissolve maps");
        let joint_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model joint and Dissolve bind group layout"),
                entries: &dissolve::layout_entries(&device.limits()),
            });

        let surface_overlay_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model surface overlay bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

        let pipeline_layout = material_bind_group_layout
            .iter()
            .map(|(&kind, layout)| {
                (
                    kind,
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("weapon pipeline layout"),
                        bind_group_layouts: &[
                            Some(&camera_bind_group_layout),
                            Some(layout),
                            Some(&joint_bind_group_layout),
                            Some(&surface_overlay_bind_group_layout),
                        ],
                        immediate_size: 0,
                    }),
                )
            })
            .collect();

        let post_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("HDR postprocess bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("weapon-bloom-pass pipeline layout"),
            bind_group_layouts: &[Some(&post_bind_group_layout)],
            immediate_size: 0,
        });

        // Model, sky, postprocess, and VFX shader modules and RenderPipelines
        // are compiled lazily on first draw of each variant to avoid stalling
        // the browser GPU process with dozens of unused pipelines at startup.
        // 每组粒子一个 bind group：0..4 TC1..TC4/TD，5 参数，6..10 sampler，
        // 11 网格实例 storage，12/13 TP，14 Polyline storage，15/16 TN。
        let vfx_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon vfx particle bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 8,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 9,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 10,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 11,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 12,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 13,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 14,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 15,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 16,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    cube_texture_layout_entry(17),
                    vfx_scene_sampler_layout_entry(18),
                ],
            });
        let vfx_scene_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon vfx scene-copy bind group layout"),
                entries: &[
                    vfx_scene_texture_layout_entry(2),
                    vfx_scene_texture_layout_entry(3),
                    cube_texture_layout_entry(4),
                    vfx_scene_sampler_layout_entry(5),
                    vfx_scene_texture_layout_entry(6),
                    vfx_scene_sampler_layout_entry(7),
                ],
            });
        let vfx_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("weapon vfx particle pipeline layout"),
            bind_group_layouts: &[
                Some(&camera_bind_group_layout),
                Some(&vfx_bind_group_layout),
                Some(&vfx_scene_bind_group_layout),
            ],
            immediate_size: 0,
        });
        let vfx_soft_depth_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon vfx soft-particle depth bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: if msaa_samples > 1 { 1 } else { 0 },
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: msaa_samples > 1,
                        },
                        count: None,
                    },
                    vfx_scene_texture_layout_entry(2),
                    vfx_scene_texture_layout_entry(3),
                    cube_texture_layout_entry(4),
                    vfx_scene_sampler_layout_entry(5),
                    vfx_scene_texture_layout_entry(6),
                    vfx_scene_sampler_layout_entry(7),
                ],
            });
        let vfx_soft_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("weapon vfx soft-particle pipeline layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&vfx_bind_group_layout),
                    Some(&vfx_soft_depth_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let vfx_decal_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon vfx decal projection bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: msaa_samples > 1,
                        },
                        count: None,
                    },
                    vfx_scene_texture_layout_entry(2),
                    vfx_scene_texture_layout_entry(3),
                    cube_texture_layout_entry(4),
                    vfx_scene_sampler_layout_entry(5),
                    vfx_scene_texture_layout_entry(6),
                    vfx_scene_sampler_layout_entry(7),
                    wgpu::BindGroupLayoutEntry {
                        binding: 8,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: msaa_samples > 1,
                        },
                        count: None,
                    },
                ],
            });
        let vfx_decal_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("weapon vfx decal pipeline layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&vfx_bind_group_layout),
                    Some(&vfx_decal_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let vfx_decal_vertex_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("weapon vfx decal cube vertices"),
                contents: bytemuck::cast_slice(&VFX_DECAL_CUBE_VERTICES),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let vfx_decal_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("weapon vfx decal cube indices"),
            contents: bytemuck::cast_slice(&VFX_DECAL_CUBE_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });
        // Keep a deterministic cube for TR draws without a valid file cube or
        // an application-supplied scene reflection provider.
        let reflection_cube_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("weapon vfx preview reflection cube"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let reflection_faces: [[u8; 4]; 6] = [
            [180, 120, 96, 255],
            [72, 104, 160, 255],
            [112, 156, 208, 255],
            [28, 36, 56, 255],
            [128, 144, 176, 255],
            [52, 68, 92, 255],
        ];
        for (layer, face) in reflection_faces.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &reflection_cube_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                face,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: None,
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
        }
        let vfx_reflection_cube_view =
            reflection_cube_texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("weapon vfx preview reflection cube view"),
                dimension: Some(wgpu::TextureViewDimension::Cube),
                ..Default::default()
            });
        let vfx_reflection_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("weapon vfx reflection cube sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let portrait_fallback = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("weapon vfx portrait fallback"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &portrait_fallback,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: None,
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let vfx_portrait_view = portrait_fallback.create_view(&Default::default());
        let vfx_portrait_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("weapon vfx portrait sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("weapon postprocess sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let compose_uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("weapon compose uniform"),
            contents: bytemuck::bytes_of(&PostUniform {
                params: compose_post_params(DEFAULT_BLOOM_STRENGTH, format),
                mask: [0.; 4],
                filter: [0.; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            gpu: SharedGpu {
                material_textures: Default::default(),
                device,
                queue,
                model_pipeline_layout: pipeline_layout,
                sky_textures: None,
                post_pipeline_layout,
                bg_noise_table,
                camera_layout: camera_bind_group_layout,
                material_bind_group_layout,
                surface_overlay_bind_group_layout,
                joint_bind_group_layout,
                neutral_dissolve,
                post_sampler,
                post_bind_group_layout,
                vfx_pipeline_layout,
                vfx_soft_pipeline_layout,
                custom_lut: None,
                vfx_decal_pipeline_layout,
                vfx_bind_group_layout,
                vfx_scene_bind_group_layout,
                vfx_soft_depth_bind_group_layout,
                vfx_decal_bind_group_layout,
                vfx_decal_vertex_buffer,
                vfx_decal_index_buffer,
                vfx_reflection_cube_view,
                vfx_reflection_sampler,
                vfx_portrait_view,
                vfx_portrait_sampler,
                vfx_portrait_available: false,
                format,
                msaa_samples,
            },
            pipelines: PipelineCache {
                model_shaders: MaterialLayoutKind::ALL
                    .iter()
                    .map(|&kind| (kind, Default::default()))
                    .collect(),
                sky_shader: None,
                model_pipelines: HashMap::new(),
                sky_pipelines: HashMap::new(),
                post_shader: None,
                blur_pipeline: None,
                compose_pipelines: HashMap::new(),
                scene_effect_pipeline: None,
                vfx_shader: None,
                mirror_vfx: HashMap::new(),
                vfx_pipelines: HashMap::new(),
                parallel_mask_pipelines: HashMap::new(),
                vfx_depth_copy_pipeline: None,
                vfx_soft_pipelines: HashMap::new(),
                vfx_decal_shader: None,
                vfx_decal_pipelines: HashMap::new(),
            },
            targets: RenderTargets {
                visibility_buffer,
                visibility: None,
                point_shadow_pass: None,
                lens: None,
                grade: None,
                temporal: Default::default(),
                oit: None,
                vertical_fog: None,
                diffusion: None,
                mirror: None,
                refraction: None,
                bindings: Default::default(),
                history_valid: false,
                water_receiver: None,
                material_decals: None,
                post_process: None,
            },
            frame: FrameState {
                camera_buffer,
                camera_bind_group,
                wave_field: Vec::new(),
                light_cameras: SceneLightCameras::default(),
                compose_uniform_buffer,
                refraction_captures: 0,
                stats: Default::default(),
                view_projection: glam::Mat4::IDENTITY.to_cols_array_2d(),
                surface_draws: None,
            },
        }
    }
}
