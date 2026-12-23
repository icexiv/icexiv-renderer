//! The depth attachment is read-only during the PASS_WATER_Z fog draws.
use super::*;

pub(super) struct VerticalFogPass {
    depth_layout: wgpu::BindGroupLayout,
    depth_binding: u32,
    color: SurfacePipeline,
    depth: SurfacePipeline,
}

impl VerticalFogPass {
    pub(super) fn new(context: &ModelRenderContext) -> Self {
        let device = &context.gpu.device;
        let multisampled = context.gpu.msaa_samples > 1;
        let depth_binding = u32::from(multisampled);
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("vertical fog scene depth"),
            entries: &depth_entries(multisampled),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("vertical fog layout"),
            bind_group_layouts: &[
                Some(&context.gpu.camera_layout),
                Some(&context.gpu.material_bind_group_layout[&MaterialLayoutKind::VerticalFog]),
                Some(&context.gpu.joint_bind_group_layout),
                Some(&depth_layout),
            ],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("verticalfog.shpk main view"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!(concat!(env!("OUT_DIR"), "/vertical_fog.wgsl")).into(),
            ),
        });
        let depth_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("vertical fog depth-only layout"),
                bind_group_layouts: &[
                    Some(&context.gpu.camera_layout),
                    Some(&context.gpu.material_bind_group_layout[&MaterialLayoutKind::VerticalFog]),
                    Some(&context.gpu.joint_bind_group_layout),
                ],
                immediate_size: 0,
            });
        // Native rasterizer 0x7: solid, CCW front, cull back for both submissions.
        let color = create_model_pipeline_with_fragment_entry(
            device,
            &shader,
            &layout,
            "vertical fog color",
            ModelPipelineBlend::VerticalFog,
            if multisampled {
                "fs_vertical_fog_ms"
            } else {
                "fs_vertical_fog"
            },
            true,
            context.gpu.msaa_samples,
        );
        let depth = create_model_pipeline_with_fragment_entry(
            device,
            &shader,
            &depth_pipeline_layout,
            "vertical fog depth",
            ModelPipelineBlend::VerticalFogDepth,
            "fs_vertical_fog_depth",
            true,
            context.gpu.msaa_samples,
        );
        Self {
            depth_layout,
            depth_binding,
            color,
            depth,
        }
    }

    pub(super) fn bind_depth(
        &self,
        device: &wgpu::Device,
        depth: &wgpu::TextureView,
        cache: &mut BindingCache,
    ) -> wgpu::BindGroup {
        cache.bind(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("vertical fog scene depth"),
                layout: &self.depth_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: self.depth_binding,
                    resource: wgpu::BindingResource::TextureView(depth),
                }],
            },
        )
    }

    pub(super) fn draw_meshes(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        scene_depth: Option<&wgpu::BindGroup>,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        // The native dispatcher walks the LOD mesh range in authored order at
        // both stage-10 keys, 0x400000 (color) and 0xfffffd (depth).
        let pipeline = if scene_depth.is_some() {
            &self.color
        } else {
            &self.depth
        };
        pass.set_pipeline(&pipeline.gpu);
        if let Some(depth) = scene_depth {
            pass.set_bind_group(3, depth, &[]);
        }
        for (index, instance) in instances
            .iter()
            .enumerate()
            .filter(|(_, m)| m.surfaces_visible && m.vertical_fog_gain > 0.)
        {
            for batch in instance
                .batches_for_lod(&lods[index])
                .filter(|b| b.pass() == PreparedRenderPass::VerticalFog)
            {
                pass.set_vertex_buffer(0, instance.asset.vertex_buffer.slice(..));
                pass.set_index_buffer(
                    instance.asset.index_buffer.slice(..),
                    wgpu::IndexFormat::Uint32,
                );
                pass.set_bind_group(
                    1,
                    &instance.asset.material_bind_groups[batch.material_bind_group_index].group,
                    &[],
                );
                pass.set_bind_group(2, &instance.joint_bind_group, &[]);
                let indices = batch.index_start..batch.index_start + batch.index_count;
                pass.draw_indexed(indices.clone(), 0, 0..1);
                if let Some(draws) = capture {
                    draws.push(SurfaceDraw {
                        instance: index,
                        lod: batch.lod,
                        batch: inspection::draw_batch_index(instance, batch),
                        indices,
                        sorted: false,
                        pipeline: pipeline.state.clone(),
                    });
                }
            }
        }
    }
}

pub(super) fn depth_entries(multisampled: bool) -> [wgpu::BindGroupLayoutEntry; 1] {
    let depth_binding = u32::from(multisampled);
    [wgpu::BindGroupLayoutEntry {
        binding: depth_binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled,
        },
        count: None,
    }]
}
