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
            label: Some("model camera uniform"),
            size: std::mem::size_of::<CameraUniform>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bg_noise_table = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("static cNoiseTables0"),
            contents: bytemuck::cast_slice(&CLIENT_BG_NOISE),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let maps = visibility::Maps::new(&device);
        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("scene camera"),
                entries: &visibility::camera_layout(),
            });
        let caster_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("caster camera"),
            entries: &visibility::caster_layout(),
        });
        // VFX decals already bind fourteen fragment textures and only need the camera uniform.
        let vfx_camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("VFX camera"),
            entries: &[visibility::uniform_layout()],
        });
        let vfx_camera = vfx_camera_group(&device, &vfx_camera_layout, &camera_buffer);
        let camera_bind_group = visibility::camera_group(
            &device,
            &camera_bind_group_layout,
            &camera_buffer,
            &maps,
            &bg_noise_table,
        );

        let material_bind_group_layout: HashMap<_, _> = MaterialLayoutKind::ALL
            .iter()
            .map(|&kind| {
                (
                    kind,
                    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                        label: Some("model material bind group layout"),
                        entries: &material_entries(kind),
                    }),
                )
            })
            .collect();

        let neutral_dissolve = DissolveBuffers::new(&device, &queue, [None; 2], [0; 2], 0)
            .expect("neutral 1x1 Dissolve maps");
        let joint_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model joint and Dissolve bind group layout"),
                entries: &dissolve::layout_entries(),
            });

        let surface_overlay_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model surface overlay bind group layout"),
                entries: &overlay_entries(),
            });

        let pipeline_layout = material_bind_group_layout
            .iter()
            .map(|(&kind, layout)| {
                (
                    kind,
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("model pipeline layout"),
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
                entries: &post_entries(),
            });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("model-bloom-pass pipeline layout"),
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
                label: Some("model vfx particle bind group layout"),
                entries: &vfx_entries(),
            });
        let vfx_scene_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model vfx scene-copy bind group layout"),
                entries: &vfx_scene_entries(),
            });
        let vfx_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("model vfx particle pipeline layout"),
            bind_group_layouts: &[
                Some(&vfx_camera_layout),
                Some(&vfx_bind_group_layout),
                Some(&vfx_scene_bind_group_layout),
            ],
            immediate_size: 0,
        });
        // Soft-particle VFX always samples the resolved 1x soft-depth snapshot
        // at pixel rate, regardless of scene MSAA sample count.
        let vfx_soft_depth_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model vfx soft-particle depth bind group layout"),
                entries: &vfx_soft_depth_entries(1),
            });
        let vfx_soft_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("model vfx soft-particle pipeline layout"),
                bind_group_layouts: &[
                    Some(&vfx_camera_layout),
                    Some(&vfx_bind_group_layout),
                    Some(&vfx_soft_depth_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let (
            vfx_depth_copy_bind_group_layout,
            vfx_depth_copy_pipeline_layout,
            vfx_decal_bind_group_layout,
            vfx_decal_pipeline_layout,
        ) = sample_layouts(
            &device,
            &vfx_camera_layout,
            &vfx_bind_group_layout,
            msaa_samples,
        );
        let vfx_decal_vertex_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("model vfx decal cube vertices"),
                contents: bytemuck::cast_slice(&VFX_DECAL_CUBE_VERTICES),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let vfx_decal_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model vfx decal cube indices"),
            contents: bytemuck::cast_slice(&VFX_DECAL_CUBE_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });
        // Keep a deterministic cube for TR draws without a valid file cube or
        // an application-supplied scene reflection provider.
        let reflection_cube_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model vfx preview reflection cube"),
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
                label: Some("model vfx preview reflection cube view"),
                dimension: Some(wgpu::TextureViewDimension::Cube),
                ..Default::default()
            });
        let vfx_reflection_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("model vfx reflection cube sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let portrait_fallback = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model vfx portrait fallback"),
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
            label: Some("model vfx portrait sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("model postprocess sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let compose_uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model compose uniform"),
            contents: bytemuck::bytes_of(&PostUniform {
                params: compose_post_params(DEFAULT_BLOOM_STRENGTH, format),
                mask: [0.; 4],
                filter: [0.; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            capabilities: DeviceCapabilities::new(device.limits(), device.features()),
            requested_samples: msaa_samples,
            ledger: Default::default(),
            depth: None,
            gpu: SharedGpu {
                material_textures: Default::default(),
                device,
                queue,
                model_pipeline_layout: pipeline_layout,
                sky_textures: None,
                post_pipeline_layout,
                bg_noise_table,
                camera_layout: camera_bind_group_layout,
                vfx_camera_layout,
                caster_layout,
                material_bind_group_layout,
                surface_overlay_bind_group_layout,
                joint_bind_group_layout,
                neutral_dissolve,
                post_sampler,
                post_bind_group_layout,
                vfx_pipeline_layout,
                vfx_soft_pipeline_layout,
                vfx_depth_copy_pipeline_layout,
                custom_lut: None,
                vision_luts: Default::default(),
                vfx_decal_pipeline_layout,
                vfx_bind_group_layout,
                vfx_scene_bind_group_layout,
                vfx_soft_depth_bind_group_layout,
                vfx_depth_copy_bind_group_layout,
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
                stars: None,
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
                scatter_pipelines: Default::default(),
                oit_pipeline: None,
                motion_pipelines: Default::default(),
                mirror_pipelines: Default::default(),
                refraction_pipelines: Default::default(),
                grade_pipelines: Default::default(),
            },
            targets: RenderTargets {
                maps,
                visibility: None,
                motion: None,
                point_shadow_pass: None,
                lens: None,
                grade: None,
                temporal: Default::default(),
                oit: None,
                vertical_fog: None,
                scattering: None,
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
                wave_field: None,
                vfx_camera,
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

fn material_entries(kind: MaterialLayoutKind) -> Vec<wgpu::BindGroupLayoutEntry> {
    kind.bindings()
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
                    0 | 13 | 16 | 17 => wgpu::BindingType::Buffer {
                        ty: if matches!(binding, 0 | 17) {
                            wgpu::BufferBindingType::Uniform
                        } else {
                            wgpu::BufferBindingType::Storage { read_only: true }
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    18 | 19 | 22 => wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    _ => wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: if matches!(binding, 11 | 12 | 15 | 32 | 35 | 36) {
                            wgpu::TextureViewDimension::D2Array
                        } else {
                            wgpu::TextureViewDimension::D2
                        },
                        multisampled: false,
                    },
                },
                count: None,
            }
        })
        .collect::<Vec<_>>()
}
fn overlay_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
    [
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
    ]
}

#[cfg(test)]
pub(in crate::render::model) fn pipeline_entries(
    kind: MaterialLayoutKind,
    entry: &str,
) -> [Vec<wgpu::BindGroupLayoutEntry>; 4] {
    let camera = match entry {
        "fs_motion" => motion::layout(),
        "fs_visibility_depth" | "fs_point_shadow" => visibility::caster_layout().to_vec(),
        "fs_refract" => refraction::refraction_layout(),
        "fs_decal_material_lighting" | "fs_scatter_decal" => deferred_decal::lighting_layout(),
        _ => visibility::camera_layout(),
    };
    let extra = match entry {
        "fs_vertical_fog_depth" => Vec::new(),
        "fs_vertical_fog" | "fs_vertical_fog_ms" => {
            vertical_fog::depth_entries(entry.ends_with("_ms")).to_vec()
        }
        _ => overlay_entries().to_vec(),
    };
    [
        camera,
        material_entries(kind),
        dissolve::layout_entries(),
        extra,
    ]
}

fn sample_layouts(
    device: &wgpu::Device,
    vfx_camera_layout: &wgpu::BindGroupLayout,
    vfx_bind_group_layout: &wgpu::BindGroupLayout,
    msaa_samples: u32,
) -> (
    wgpu::BindGroupLayout,
    wgpu::PipelineLayout,
    wgpu::BindGroupLayout,
    wgpu::PipelineLayout,
) {
    let vfx_depth_copy_bind_group_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model vfx depth-copy source bind group layout"),
            entries: &vfx_soft_depth_entries(msaa_samples),
        });
    let vfx_depth_copy_pipeline_layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("model vfx depth-copy pipeline layout"),
            bind_group_layouts: &[
                Some(vfx_camera_layout),
                Some(vfx_bind_group_layout),
                Some(&vfx_depth_copy_bind_group_layout),
            ],
            immediate_size: 0,
        });
    let vfx_decal_bind_group_layout =
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model vfx decal projection bind group layout"),
            entries: &vfx_decal_entries(msaa_samples),
        });
    let vfx_decal_pipeline_layout =
        device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("model vfx decal pipeline layout"),
            bind_group_layouts: &[
                Some(vfx_camera_layout),
                Some(vfx_bind_group_layout),
                Some(&vfx_decal_bind_group_layout),
            ],
            immediate_size: 0,
        });

    (
        vfx_depth_copy_bind_group_layout,
        vfx_depth_copy_pipeline_layout,
        vfx_decal_bind_group_layout,
        vfx_decal_pipeline_layout,
    )
}

impl ModelRenderContext {
    // Keep assets, globals and user-provided textures. Only sample-dependent
    // pipelines, bindings and attachments change between 1x and 4x.
    pub(super) fn switch_samples(&mut self, samples: u32) {
        let g = &mut self.gpu;
        if g.msaa_samples == samples {
            return;
        }
        g.msaa_samples = samples;
        (
            g.vfx_depth_copy_bind_group_layout,
            g.vfx_depth_copy_pipeline_layout,
            g.vfx_decal_bind_group_layout,
            g.vfx_decal_pipeline_layout,
        ) = sample_layouts(
            &g.device,
            &g.vfx_camera_layout,
            &g.vfx_bind_group_layout,
            samples,
        );
        let p = &mut self.pipelines;
        p.model_pipelines.clear();
        p.sky_pipelines.clear();
        p.vfx_pipelines.clear();
        p.vfx_depth_copy_pipeline = None;
        p.vfx_soft_pipelines.clear();
        p.vfx_decal_shader = None;
        p.vfx_decal_pipelines.clear();
        p.scatter_pipelines.clear();
        p.oit_pipeline = None;
        p.refraction_pipelines.clear();
        let t = &mut self.targets;
        t.bindings = Default::default();
        t.oit = None;
        t.vertical_fog = None;
        t.scattering = None;
        t.refraction = None;
        t.water_receiver = None;
        t.material_decals = None;
        t.post_process = None;
        t.lens = None;
        self.depth = None;
        self.reset_temporal_history();
    }
}

fn vfx_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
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
    ]
}

fn vfx_scene_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
        vfx_scene_texture_layout_entry(2),
        vfx_scene_texture_layout_entry(3),
        cube_texture_layout_entry(4),
        vfx_scene_sampler_layout_entry(5),
        vfx_scene_texture_layout_entry(6),
        vfx_scene_sampler_layout_entry(7),
    ]
}

fn vfx_soft_depth_entries(msaa_samples: u32) -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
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
    ]
}

fn vfx_decal_entries(msaa_samples: u32) -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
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
    ]
}

fn post_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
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
    ]
}

#[cfg(test)]
pub(in crate::render::model) fn auxiliary_layouts()
-> Vec<(&'static str, [Vec<wgpu::BindGroupLayoutEntry>; 4])> {
    let mut layouts = Vec::new();
    let mut push = |name, a, b, c| layouts.push((name, [a, b, c, vec![]]));
    let camera = || vec![visibility::uniform_layout()];
    push("temporal AO",visibility::temporal_layout(),vec![],vec![]);
    push("VFX", camera(), vfx_entries(), vfx_scene_entries());
    for samples in [1, 4] {
        push(
            "VFX soft",
            camera(),
            vfx_entries(),
            vfx_soft_depth_entries(samples),
        );
        push(
            "VFX decal",
            camera(),
            vfx_entries(),
            vfx_decal_entries(samples),
        );
        push("lens", lens::entries(samples > 1), vec![], vec![]);
        for (fur, label) in [(true, "fur"), (false, "sss")] {
            push(label, sss::entries(fur, samples), vec![], vec![]);
        }
        push(
            "refraction depth",
            refraction::depth_entries(samples > 1),
            vec![],
            vec![],
        );
    }
    push(
        "sky",
        visibility::camera_layout(),
        environment::sky_entries(),
        vec![],
    );
    push("post", post_entries(), vec![], vec![]);
    push("graded compose", post_entries(), grading::entries(), vec![]);
    push(
        "color filter compose",
        post_entries(),
        grading::color_filter_entries(),
        vec![],
    );
    layouts
}
