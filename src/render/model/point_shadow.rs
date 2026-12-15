//! Four perspective depth views used by the game-affecting Apricot point light.
use super::*;
use crate::assets::VfxPointShadow;

const FACE_SIZE: u32 = 128;
const WIDTH: u32 = FACE_SIZE * 2;
const BYTES_PER_ATLAS: u64 = WIDTH as u64 * WIDTH as u64 * 4;
const DIRECTIONS: [[f32; 3]; 4] = [
    [-1., 1., 1.], [1., 1., -1.], [1., -1., 1.], [-1., -1., -1.],
];

pub(super) const BUFFER_BYTES: u64 = 4 * BYTES_PER_ATLAS;

pub(super) struct PointShadowPass {
    pipeline: HashMap<MaterialLayoutKind, wgpu::RenderPipeline>,
    target: wgpu::Texture,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    faces: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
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
                Some(&context.gpu.camera_layout),
                Some(&context.gpu.material_bind_group_layout[&kind]),
                Some(&context.gpu.joint_bind_group_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("point-light shadow caster"),
            layout: Some(&layout),
            vertex: wgpu::VertexState { module: shader, entry_point: Some("vs_main"), buffers: &[GpuVertex::layout()], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: shader, entry_point: Some("fs_point_shadow"), compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::R32Float, blend: None, write_mask: wgpu::ColorWrites::RED })],
            }),
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus, depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual), stencil: Default::default(), bias: Default::default(),
            }),
            multisample: Default::default(), multiview_mask: None, cache: None,
        });
        self.pipeline.insert(kind, pipeline);
    }
    pub(super) fn new(context: &mut ModelRenderContext) -> Self {
        let device = &context.gpu.device;
        let make_target = |format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("point-light tetrahedral shadow atlas"),
                size: Self::extent(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        let target = make_target(wgpu::TextureFormat::R32Float, wgpu::TextureUsages::COPY_SRC);
        let color = target.create_view(&Default::default());
        let depth = make_target(
            wgpu::TextureFormat::Depth24Plus,
            wgpu::TextureUsages::empty(),
        )
        .create_view(&Default::default());
        let faces = (0..8)
            .map(|_| {
                let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("point-light shadow camera"),
                    size: std::mem::size_of::<CameraUniform>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("point-light shadow camera"),
                    layout: &context.gpu.camera_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: context.gpu.bg_noise_table.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: context.targets.visibility_buffer.as_entire_binding(),
                        },
                    ],
                });
                (buffer, group)
            })
            .collect();
        Self {
            pipeline: HashMap::new(),
            target,
            color,
            depth,
            faces,
        }
    }

    fn extent() -> wgpu::Extent3d {
        wgpu::Extent3d { width: WIDTH, height: WIDTH, depth_or_array_layers: 1 }
    }

    pub(super) fn prepare(&self, queue: &wgpu::Queue, camera: &mut CameraUniform, lights: &[Option<VfxPointShadow>; 2]) {
        if std::env::var_os("ICEXIV_POINT_INSPECT").is_some() { eprintln!("shadow prep {:?} {:?} {:?}", lights, camera.point_position, camera.point_color); }
        for (slot, light) in lights.iter().enumerate() {
            let Some(light) = light else { continue };
            let origin = glam::Vec3::from_slice(&camera.point_position[slot]);
            let projection = glam::Mat4::perspective_rh(140_f32.to_radians(), 1., light.near, light.far);
            let roll = glam::Mat4::from_rotation_z(15_f32.to_radians());
            camera.point_shadow_size[slot] = FACE_SIZE;
            camera.point_shadow_size[slot + 2] = u32::from(light.map) | (u32::from(light.character) << 1);
            for (face, &direction) in DIRECTIONS.iter().enumerate() {
                let view = glam::Mat4::look_to_rh(origin, glam::Vec3::from(direction).normalize(), glam::Vec3::Y);
                let matrix = (projection * roll * view).to_cols_array_2d();
                let i = slot * 4 + face;
                camera.point_shadow_projection[i] = matrix;
                queue.write_buffer(&self.faces[i].0, 0, bytemuck::bytes_of(&matrix));
            }
        }
    }

    pub(super) fn draw(&self, encoder: &mut FrameEncoder, buffer: &wgpu::Buffer, models: &[&ModelInstance], lods: &[FrameLod], lights: &[Option<VfxPointShadow>; 2]) {
        if std::env::var_os("ICEXIV_POINT_INSPECT").is_some() { for m in models {eprintln!("casters {:?}",m.asset.draw_batches.iter().map(|b| (&b.model_path,b.pass())).collect::<Vec<_>>());} }
        for (slot, light) in lights.iter().enumerate() {
            let Some(light) = light else { continue };
            for (class, enabled) in [light.map, light.character].into_iter().enumerate() {
                if !enabled { continue; }
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("point-light shadow depth"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.color, depth_slice: None, resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::WHITE), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth, stencil_ops: None,
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.), store: wgpu::StoreOp::Discard }),
                    }),
                    timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
                });

                for face in 0..4 {
                    pass.set_viewport(((face & 1) as u32 * FACE_SIZE) as f32, ((face >> 1) as u32 * FACE_SIZE) as f32, FACE_SIZE as f32, FACE_SIZE as f32, 0., 1.);
                    pass.set_bind_group(0, &self.faces[slot * 4 + face].1, &[]);
                    for (i, model) in models.iter().enumerate().filter(|(_, model)| model.surfaces_visible) {
                        pass.set_bind_group(2, &model.joint_bind_group, &[]);
                        pass.set_vertex_buffer(0, model.asset.vertex_buffer.slice(..));
                        pass.set_index_buffer(model.asset.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                        for batch in model.batches_for_lod(&lods[i]) {
                            let is_character = batch.model_path.starts_with("chara/");
                            let is_map = batch.model_path.starts_with("bg/") || batch.model_path.starts_with("bgcommon/");
                            if !(if class == 0 { is_map } else { is_character }) || batch.index_count < 3 { continue; }
                            let casts = batch.pass() == PreparedRenderPass::Opaque
                                || (batch.pass() == PreparedRenderPass::Cutout
                                    && batch.prepared_material.shader_family == MaterialShaderFamily::Skin);
                            if batch.draw_role != ModelMeshDrawRole::ShadowOnly
                                && !(batch.draw_role.renders_in_main_pass() && casts)
                            {
                                continue;
                            }
                            pass.set_pipeline(&self.pipeline[&batch.layout]);
                            pass.set_bind_group(
                                1,
                                &model.asset.material_bind_groups[batch.material_bind_group_index]
                                    .group,
                                &[],
                            );
                            pass.draw_indexed(
                                batch.index_start..batch.index_start + batch.index_count,
                                0,
                                0..1,
                            );
                        }
                    }
                }
                drop(pass);
                encoder.raw.copy_texture_to_buffer(self.target.as_image_copy(), wgpu::TexelCopyBufferInfo {
                    buffer, layout: wgpu::TexelCopyBufferLayout { offset: (slot * 2 + class) as u64 * BYTES_PER_ATLAS, bytes_per_row: Some(WIDTH * 4), rows_per_image: Some(WIDTH) },
                }, Self::extent());
            }
        }
    }
}
