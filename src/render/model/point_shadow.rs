//! Packed map/character depth layers for omnidirectional and spot lights.
use super::*;

const FACE_SIZE: u32 = 128;
pub(super) const WIDTH: u32 = FACE_SIZE * 2;
const DIRECTIONS: [[f32; 3]; 4] = [[-1., 1., 1.], [1., 1., -1.], [1., -1., 1.], [-1., -1., -1.]];

pub(super) struct PointShadowPass {
    pipeline: HashMap<MaterialLayoutKind, wgpu::RenderPipeline>,
    layers: Vec<wgpu::TextureView>,
    faces: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
}

fn occupied(lights: &LocalShadows) -> impl Iterator<Item = (usize, &LocalShadow)> {
    lights
        .iter()
        .enumerate()
        .filter_map(|(slot, s)| s.as_ref().map(|shadow| (slot, shadow)))
}

impl PointShadowPass {
    pub(super) fn prepare_layout(
        &mut self,
        context: &ModelRenderContext,
        kind: MaterialLayoutKind,
    ) {
        if self.pipeline.contains_key(&kind) {
            return;
        }
        let device = &context.gpu.device;
        let shader = context.model_shader(kind, false);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("point-light shadow caster"),
            bind_group_layouts: &[
                Some(&context.gpu.caster_layout),
                Some(&context.gpu.material_bind_group_layout[&kind]),
                Some(&context.gpu.joint_bind_group_layout),
                Some(&context.gpu.surface_overlay_bind_group_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("point-light shadow caster"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_main"),
                buffers: &[GpuVertex::layout()],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_point_shadow"),
                compilation_options: Default::default(),
                targets: &[],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.pipeline.insert(kind, pipeline);
    }
    pub(super) fn layer_count(&self) -> u32 {
        self.layers.len() as u32
    }

    pub(super) fn new(context: &mut ModelRenderContext, layer_count: u32) -> Self {
        let device = &context.gpu.device;
        let target = visibility::depth_texture(device, [WIDTH; 2], layer_count);
        context.targets.maps.point = target.create_view(&Default::default());
        let layers = visibility::depth_layers(&target);
        let faces = (0..16)
            .map(|_| {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("point-light shadow camera"),
                    size: std::mem::size_of::<CameraUniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group =
                    context
                        .targets
                        .maps
                        .caster_group(device, &context.gpu.caster_layout, &buffer);
                (buffer, group)
            })
            .collect();
        Self {
            pipeline: HashMap::new(),
            layers,
            faces,
        }
    }

    pub(super) fn rebind(
        &mut self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        maps: &visibility::Maps,
    ) {
        for (buffer, group) in &mut self.faces {
            *group = maps.caster_group(device, layout, buffer);
        }
    }

    pub(super) fn prepare(
        &self,
        queue: &wgpu::Queue,
        camera: &mut CameraUniform,
        lights: &LocalShadows,
        shadow_bias: ShadowBiasParams,
    ) {
        // Logical slots can be sparse. Pack only occupied slots in the depth array.
        for (pair, (slot, light)) in occupied(lights).enumerate() {
            let origin = glam::Vec3::from_slice(&camera.local_lights[light.light_index].position);
            let s = light.settings;
            let spot = matches!(light.projection, Projection::Spot { .. });
            camera.shadow_info[slot] = [
                light.light_index as u32,
                u32::from(spot),
                u32::from(s.map) | (u32::from(s.character) << 1),
                pair as u32 * 2,
            ];
            let slot_fov = match light.projection {
                Projection::Omni => 140_f32.to_radians(),
                Projection::Spot { outer, .. } => 2.0 * outer,
            };
            let denom = (2.0 * (slot_fov * 0.5).tan()).max(1e-4);
            let persp_bias = shadow_bias.perspective_depth_bias[slot.min(3)] / denom;
            camera.local_lights[light.light_index].padding = persp_bias.to_bits();
            for (face, &direction) in DIRECTIONS.iter().enumerate().take(if spot { 1 } else { 4 }) {
                let (fov, dir, roll) = match light.projection {
                    Projection::Omni => (
                        140_f32.to_radians(),
                        glam::Vec3::from(direction).normalize(),
                        15_f32.to_radians(),
                    ),
                    Projection::Spot { direction, outer } => (2. * outer, direction, 0.),
                };
                let projection = glam::Mat4::perspective_rh(fov, 1., s.near, s.far);
                let up = if dir.y.abs() > 0.99 {
                    glam::Vec3::Z
                } else {
                    glam::Vec3::Y
                };
                let view = glam::Mat4::look_to_rh(origin, dir, up);
                let matrix =
                    (projection * glam::Mat4::from_rotation_z(roll) * view).to_cols_array_2d();
                let i = slot * 4 + face;
                camera.shadow_projection[i] = matrix;
                let mut caster = *camera;
                caster.view_proj = matrix;
                queue.write_buffer(&self.faces[i].0, 0, bytemuck::bytes_of(&caster));
            }
        }
    }

    pub(super) fn draw(
        &self,
        encoder: &mut FrameEncoder,
        scene: visibility::Casters,
        lights: &LocalShadows,
    ) {
        for (pair, (slot, shadow)) in occupied(lights).enumerate() {
            let light = shadow.settings;
            let spot = matches!(shadow.projection, Projection::Spot { .. });
            let side = if spot { WIDTH } else { FACE_SIZE };
            for (class, enabled) in [light.map, light.character].into_iter().enumerate() {
                if !enabled {
                    continue;
                }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("point-light shadow depth"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.layers[pair * 2 + class],
                        stencil_ops: None,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(1.),
                            store: wgpu::StoreOp::Store,
                        }),
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });

                for face in 0..if spot { 1 } else { 4 } {
                    pass.set_viewport(
                        ((face & 1) as u32 * side) as f32,
                        ((face >> 1) as u32 * side) as f32,
                        side as f32,
                        side as f32,
                        0.,
                        1.,
                    );
                    let mut state = PassStateCache::default();
                    state.set_bind_group0(&mut pass, &self.faces[slot * 4 + face].1);
                    for (i, model) in scene
                        .models
                        .iter()
                        .enumerate()
                        .filter(|(_, model)| model.surfaces_visible)
                    {
                        state.set_vertex_buffer(&mut pass, &model.asset.vertex_buffer);
                        state.set_index_buffer(&mut pass, &model.asset.index_buffer);
                        for batch in model.batches_for_lod(&scene.lods[i]) {
                            let is_character = batch.model_path.starts_with("chara/");
                            let is_map = batch.model_path.starts_with("bg/")
                                || batch.model_path.starts_with("bgcommon/");
                            if !(if class == 0 { is_map } else { is_character })
                                || batch.index_count < 3
                            {
                                continue;
                            }
                            let casts = matches!(
                                batch.pass(),
                                PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
                            );
                            if batch.draw_role != ModelMeshDrawRole::ShadowOnly
                                && !(batch.draw_role.renders_in_main_pass() && casts)
                            {
                                continue;
                            }
                            state.set_pipeline(&mut pass, &self.pipeline[&batch.layout]);
                            draw_model_batch_range_cached(
                                &mut pass,
                                &mut state,
                                &model.joint_bind_group,
                                &model.asset.material_bind_groups,
                                &model.asset.surface_overlay_bind_groups,
                                scene.auras,
                                scene.dissolves,
                                batch,
                                batch.index_start..batch.index_start + batch.index_count,
                            );
                        }
                    }
                }
            }
        }
    }
}
