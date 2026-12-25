//! On-demand screen-space background grab-frame pass for `characterglass.shpk`
//! and `water.shpk` / `river.shpk` refraction.
//!
//! Snapshots the resolved HDR scene color (`Rgba16Float`) and a conservative
//! single-sample depth map (`Rg32Uint`, minimum sample under 4x MSAA) right
//! after Opaque + Cutout (+ VerticalFog) and before Glass / Transparent draws.
//! Color and planar reflection share a sampled array. Packed depth remains integer storage.
use super::*;

pub(super) fn uses_screen_refraction(batch: &DrawBatch, options: ModelRenderOptions) -> bool {
    options.debug_mode == ModelDebugMode::Final
        && batch.draw_role.renders_in_main_pass()
        && batch.index_count > 0
        && batch.pass().sorts_back_to_front()
        && matches!(
            batch.prepared_material.shader_family,
            MaterialShaderFamily::CharacterGlass | MaterialShaderFamily::Water
        )
        && !(batch.pass() == PreparedRenderPass::Glass
            && batch.uses_additive_glass_pipeline(options.glass_blend_mode))
}

fn create_snapshot_targets(
    device: &wgpu::Device,
    viewport: [u32; 2],
    mirror_layers: u32,
) -> (wgpu::Texture, wgpu::TextureView, wgpu::TextureView) {
    let size = wgpu::Extent3d {
        width: viewport[0],
        height: viewport[1],
        depth_or_array_layers: 1,
    };
    let color_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("screen refraction color snapshot"),
        size: wgpu::Extent3d {
            depth_or_array_layers: 1 + mirror_layers.min(planar_reflection::MAX_PLANES as u32),
            ..size
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: POST_FORMAT,
        usage: wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let depth_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("screen refraction depth snapshot"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rg32Uint,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::STORAGE_BINDING,
        view_formats: &[],
    });
    let depth_view = depth_texture.create_view(&wgpu::TextureViewDescriptor::default());
    (color_texture, color_view, depth_view)
}

fn create_camera_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    camera_buffer: &wgpu::Buffer,
    maps: &visibility::Maps,
    noise: &wgpu::Buffer,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
    planes_buffer: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("screen refraction camera"),
        layout,
        entries: &{
            let mut entries = maps.entries(camera_buffer, noise);
            entries.extend([
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: planes_buffer.as_entire_binding(),
                },
            ]);
            entries
        },
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RefractionPipelineKey {
    layout: MaterialLayoutKind,
    blend: ModelPipelineBlend,
    cull_backfaces: bool,
    sample_count: u32,
}

impl RefractionPipelineKey {
    fn for_batch(batch: &DrawBatch, dithered: bool, sample_count: u32) -> Self {
        Self {
            layout: batch.layout,
            blend: if dithered {
                ModelPipelineBlend::DitherAlpha
            } else {
                ModelPipelineBlend::Alpha
            },
            cull_backfaces: !batch.render_backfaces(),
            sample_count,
        }
    }

    fn label(self) -> &'static str {
        match self.blend {
            ModelPipelineBlend::DitherAlpha => "model dither transparent refraction",
            _ => "model transparent refraction",
        }
    }
}

#[derive(Default)]
pub(super) struct RefractionPipelines {
    camera_layout: Option<wgpu::BindGroupLayout>,
    depth_input_layout: Option<wgpu::BindGroupLayout>,
    depth_resolve_pipeline: Option<wgpu::RenderPipeline>,
    pipeline_layout: HashMap<MaterialLayoutKind, wgpu::PipelineLayout>,
    pipelines: HashMap<RefractionPipelineKey, SurfacePipeline>,
}

impl RefractionPipelines {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(super) fn ensure_shared(&mut self, gpu: &SharedGpu) {
        if self.camera_layout.is_some() {
            return;
        }
        let device = &gpu.device;
        let multisampled = gpu.msaa_samples > 1;
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("screen refraction camera layout"),
            entries: &refraction_layout(),
        });
        let depth_input_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("screen refraction depth source layout"),
                entries: &depth_entries(multisampled),
            });
        let depth_resolve_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("screen refraction depth resolve layout"),
            bind_group_layouts: &[Some(&depth_input_layout)],
            immediate_size: 0,
        });
        let depth_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("screen refraction depth resolve shader"),
            source: wgpu::ShaderSource::Wgsl(shaders::refraction_depth().into()),
        });
        let depth_resolve_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("screen refraction depth resolve"),
                layout: Some(&depth_resolve_layout),
                vertex: wgpu::VertexState {
                    module: &depth_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &depth_shader,
                    entry_point: Some(if multisampled {
                        "fs_depth_4x"
                    } else {
                        "fs_depth_1x"
                    }),
                    targets: &[Some(wgpu::TextureFormat::Rg32Uint.into())],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        let pipeline_layout = [
            MaterialLayoutKind::OpticalGlass,
            MaterialLayoutKind::OpticalWater,
        ]
        .map(|kind| {
            (
                kind,
                device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("model screen refraction pipeline layout"),
                    bind_group_layouts: &[
                        Some(&camera_layout),
                        Some(&gpu.material_bind_group_layout[&kind]),
                        Some(&gpu.joint_bind_group_layout),
                        Some(&gpu.surface_overlay_bind_group_layout),
                    ],
                    immediate_size: 0,
                }),
            )
        })
        .into();
        self.camera_layout = Some(camera_layout);
        self.depth_input_layout = Some(depth_input_layout);
        self.depth_resolve_pipeline = Some(depth_resolve_pipeline);
        self.pipeline_layout = pipeline_layout;
    }

    pub(super) fn camera_layout(&self) -> &wgpu::BindGroupLayout {
        self.camera_layout
            .as_ref()
            .expect("refraction camera layout prepared")
    }

    pub(super) fn ensure_pipeline(
        &mut self,
        device: &wgpu::Device,
        model_shader: &wgpu::ShaderModule,
        batch: &DrawBatch,
        dithered: bool,
        sample_count: u32,
    ) {
        let key = RefractionPipelineKey::for_batch(batch, dithered, sample_count);
        self.pipelines.entry(key).or_insert_with(|| {
            create_model_pipeline_with_fragment_entry(
                device,
                model_shader,
                &self.pipeline_layout[&batch.layout],
                key.label(),
                key.blend,
                "fs_refract",
                key.cull_backfaces,
                key.sample_count,
            )
        });
    }

    pub(super) fn pipeline_for(
        &self,
        batch: &DrawBatch,
        dithered: bool,
        sample_count: u32,
    ) -> &SurfacePipeline {
        let key = RefractionPipelineKey::for_batch(batch, dithered, sample_count);
        self.pipelines
            .get(&key)
            .expect("refraction pipeline prepared before drawing")
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(super) fn cached_pipeline_count(&self) -> usize {
        self.pipelines.len()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(super) fn pipeline_ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self
            .pipelines
            .iter()
            .map(|(k, p)| format!("refract_{k:?}:{:?}", p.gpu))
            .collect();
        if let Some(p) = &self.depth_resolve_pipeline {
            ids.push(format!("refract_depth:{p:?}"));
        }
        ids.sort();
        ids
    }
}

pub(super) struct RefractionPass {
    pub(super) viewport: [u32; 2],
    color_texture: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth_view: wgpu::TextureView,
    planes_buffer: wgpu::Buffer,
    pub(super) camera_bind_group: wgpu::BindGroup,
    depth_input_binding: u32,
    neutral_volume: wgpu::TextureView,
    volume_sampler: wgpu::Sampler,
}

pub(super) fn refraction_layout() -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = visibility::camera_layout();
    entries.extend([
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                multisampled: false,
                view_dimension: wgpu::TextureViewDimension::D2Array,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::ReadOnly,
                format: wgpu::TextureFormat::Rg32Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 16,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
    ]);
    entries
}

impl RefractionPass {
    pub(super) fn new(
        context: &mut ModelRenderContext,
        viewport: [u32; 2],
        mirror_layers: u32,
    ) -> Self {
        context.pipelines.refraction_pipelines.ensure_shared(&context.gpu);
        let device = &context.gpu.device;
        let samples = context.gpu.msaa_samples;
        let multisampled = samples > 1;
        let depth_input_binding = u32::from(multisampled);
        let camera_layout = context.pipelines.refraction_pipelines.camera_layout();

        let planes_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("multi-height water planes"),
            contents: bytemuck::bytes_of(&planar_reflection::GpuWaterPlanes::from_planes(&[])),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let (color_texture, color_view, depth_view) =
            create_snapshot_targets(device, viewport, mirror_layers);
        let camera_bind_group = create_camera_bind_group(
            device,
            camera_layout,
            &context.frame.camera_buffer,
            &context.targets.maps,
            &context.gpu.bg_noise_table,
            &color_view,
            &depth_view,
            &planes_buffer,
        );

        let neutral_volume = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("empty caustic volume"),
                size: wgpu::Extent3d::default(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let volume_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            min_filter: wgpu::FilterMode::Linear,
            mag_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Self {
            viewport,
            color_texture,
            color_view,
            depth_view,
            planes_buffer,
            camera_bind_group,
            depth_input_binding,
            neutral_volume,
            volume_sampler,
        }
    }

    pub(super) fn rebind(
        &mut self,
        gpu: &SharedGpu,
        camera_layout: &wgpu::BindGroupLayout,
        camera: &wgpu::Buffer,
        maps: &visibility::Maps,
    ) {
        self.camera_bind_group = create_camera_bind_group(
            &gpu.device,
            camera_layout,
            camera,
            maps,
            &gpu.bg_noise_table,
            &self.color_view,
            &self.depth_view,
            &self.planes_buffer,
        );
    }

    pub(super) fn upload_planes(&self, queue: &wgpu::Queue, planes: &[glam::Vec4]) {
        let gpu = planar_reflection::GpuWaterPlanes::from_planes(planes);
        queue.write_buffer(&self.planes_buffer, 0, bytemuck::bytes_of(&gpu));
    }

    pub(super) fn resize(
        &mut self,
        device: &wgpu::Device,
        camera_layout: &wgpu::BindGroupLayout,
        camera_buffer: &wgpu::Buffer,
        maps: &visibility::Maps,
        noise: &wgpu::Buffer,
        viewport: [u32; 2],
        mirror_layers: u32,
    ) {
        let want_layers = 1 + mirror_layers.min(planar_reflection::MAX_PLANES as u32);
        if self.viewport == viewport && self.color_texture.depth_or_array_layers() == want_layers {
            return;
        }
        let (color_texture, color_view, depth_view) =
            create_snapshot_targets(device, viewport, mirror_layers);
        self.camera_bind_group = create_camera_bind_group(
            device,
            camera_layout,
            camera_buffer,
            maps,
            noise,
            &color_view,
            &depth_view,
            &self.planes_buffer,
        );
        self.color_texture = color_texture;
        self.color_view = color_view;
        self.depth_view = depth_view;
        self.viewport = viewport;
    }

    pub(super) fn mirror_view(&self, layer: u32) -> wgpu::TextureView {
        self.color_texture
            .create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: 1 + layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
    }

    pub(super) fn capture(
        &self,
        context: &ModelRenderContext,
        caustics: Option<&wgpu::TextureView>,
        encoder: &mut FrameEncoder,
        target: &FrameTarget,
        depth_view: &wgpu::TextureView,
    ) {
        let rp = &context.pipelines.refraction_pipelines;
        target.snapshot_scene(encoder, &self.color_texture);
        let depth_bind_group = encoder.cache.bind(
            &context.gpu.device,
            &wgpu::BindGroupDescriptor {
                label: Some("screen refraction depth source"),
                layout: rp.depth_input_layout.as_ref().expect("refraction depth layout prepared"),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: self.depth_input_binding,
                        resource: wgpu::BindingResource::TextureView(depth_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(
                            caustics.unwrap_or(&self.neutral_volume),
                        ),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.volume_sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: context.frame.camera_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: self.planes_buffer.as_entire_binding(),
                    },
                ],
            },
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("screen refraction depth resolve"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.depth_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(
            rp.depth_resolve_pipeline
                .as_ref()
                .expect("refraction depth pipeline prepared"),
        );
        pass.set_bind_group(0, &depth_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
#[path = "refraction/tests.rs"]
mod tests;

pub(super) fn depth_entries(multisampled: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
        wgpu::BindGroupLayoutEntry {
            binding: u32::from(multisampled),
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D3,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 5,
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
