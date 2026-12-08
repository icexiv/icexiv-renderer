//! Depth of the nearest drawn water or river surface for Apricot's pass-10 decals.
use super::*;

pub(super) fn receives_water_decals(batch: &DrawBatch) -> bool {
    batch.draw_role.renders_in_main_pass()
        && batch.prepared_material.shader_family == MaterialShaderFamily::Water
        && batch.index_count > 0
}

pub(super) struct WaterDecalReceiver {
    pipelines: [wgpu::RenderPipeline; 2],
    pub(super) depth: wgpu::TextureView,
    viewport: [u32; 2],
}

impl WaterDecalReceiver {
    pub(super) fn new(context: &ModelRenderContext, viewport: [u32; 2]) -> Self {
        let device = &context.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("VFX water receiver shader"),
            source: wgpu::ShaderSource::Wgsl(
                dissolve::model_shader(device).into(),
            ),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("VFX water receiver layout"),
            bind_group_layouts: &[
                Some(&context.camera_layout),
                Some(&context.material_bind_group_layout),
                Some(&context.joint_bind_group_layout),
            ],
            immediate_size: 0,
        });
        let pipelines = [None, Some(wgpu::Face::Back)].map(|cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("VFX water receiver depth"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[GpuVertex::layout()],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_water_receiver"),
                    targets: &[],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth24Plus,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: context.msaa_samples,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
        });
        Self {
            pipelines,
            depth: Self::depth_view(device, viewport, context.msaa_samples),
            viewport,
        }
    }

    fn depth_view(device: &wgpu::Device, viewport: [u32; 2], samples: u32) -> wgpu::TextureView {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("VFX water receiver depth"),
                size: wgpu::Extent3d {
                    width: viewport[0],
                    height: viewport[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Depth24Plus,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default())
    }

    pub(super) fn resize(&mut self, device: &wgpu::Device, viewport: [u32; 2], samples: u32) {
        if self.viewport != viewport {
            self.depth = Self::depth_view(device, viewport, samples);
            self.viewport = viewport;
        }
    }

    pub(super) fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        camera: &wgpu::BindGroup,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("VFX water receiver pass"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, camera, &[]);
        for (i, &model) in instances.iter().enumerate() {
            if !model.surfaces_visible {
                continue;
            }
            for batch in model.batches_for_lod(&lods[i])
                .filter(|batch| receives_water_decals(batch))
            {
                pass.set_pipeline(&self.pipelines[usize::from(!batch.render_backfaces())]);
                pass.set_bind_group(
                    1,
                    &model.asset.material_bind_groups[batch.material_bind_group_index].group,
                    &[],
                );
                pass.set_bind_group(2, &model.joint_bind_group, &[]);
                pass.set_vertex_buffer(0, model.asset.vertex_buffer.slice(..));
                pass.set_index_buffer(model.asset.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(
                    batch.index_start..batch.index_start + batch.index_count,
                    0,
                    0..1,
                );
            }
        }
    }
}
