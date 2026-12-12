//! A single dominant, area-weighted water plane. Store the area vector in
//! model space so instance scaling and placement can change the winner.
use super::*;
use glam::{Mat4, Vec3};

pub(crate) fn mesh_plane(vertices: &[GpuVertex], indices: &[u32]) -> Option<(Vec3, Vec3)> {
    let mut area = Vec3::ZERO;
    let mut center = Vec3::ZERO;
    let mut weight = 0.;
    for t in indices.chunks_exact(3) {
        let p = |i: usize| vertices.get(t[i] as usize).map(|v| Vec3::from(v.position));
        let (a, b, c) = (p(0)?, p(1)?, p(2)?);
        let mut n = (b - a).cross(c - a);
        if n.y < 0. {
            n = -n;
        }
        if n.y < n.length() * 0.95 {
            continue;
        }
        area += n;
        center += (a + b + c) * (n.y / 3.);
        weight += n.y;
    }
    (weight > 0.).then(|| (area, center / weight))
}

pub(super) fn dominant(
    instances: &[&ModelInstance],
    lods: &[FrameLod],
    options: ModelRenderOptions,
) -> Option<glam::Vec4> {
    if !options.water_planar_reflections || !options.water_screen_reflections {
        return None;
    }
    let mut largest = 0.;
    let mut result = None;
    for (m, lod) in instances
        .iter()
        .zip(lods)
        .filter(|(m, _)| m.surfaces_visible && m.asset.has_water_plane)
    {
        for b in m
            .batches_for_lod(lod)
            .filter(|b| refraction::uses_screen_refraction(b, options))
        {
            let Some((area, center)) = b.water_plane else {
                continue;
            };
            let basis = glam::Mat3::from_mat4(m.world);
            let det = basis.determinant();
            if det.abs() < 1e-10 {
                continue;
            }
            let world_area = basis.inverse().transpose() * area * det.abs();
            let n = world_area.normalize_or_zero();
            if n.y >= 0.95 && world_area.length_squared() > largest {
                largest = world_area.length_squared();
                result = Some(n.extend(-n.dot(m.world.transform_point3(center))));
            }
        }
    }
    result
}

pub(super) struct Mirror {
    camera: wgpu::Buffer,
    group: wgpu::BindGroup,
    depth: wgpu::TextureView,
    viewport: [u32; 2],
    pipelines: [Option<SurfacePipeline>; 2],
}
impl Mirror {
    pub(super) fn prepare(
        ctx: &ModelRenderContext,
        old: Option<Self>,
        viewport: [u32; 2],
        uniform: &CameraUniform,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
    ) -> Self {
        let device = &ctx.device;
        let depth = || {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("planar depth"),
                    size: wgpu::Extent3d {
                        width: viewport[0],
                        height: viewport[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Depth24Plus,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let mut pass = old.unwrap_or_else(|| {
            let camera = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mirror camera"),
                size: std::mem::size_of::<CameraUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = visibility::camera_group(
                device,
                &ctx.camera_layout,
                &camera,
                &ctx.visibility_buffer,
            );
            Self {
                camera,
                group,
                depth: depth(),
                viewport,
                pipelines: [None, None],
            }
        });
        if pass.viewport != viewport {
            pass.depth = depth();
            pass.viewport = viewport;
        }
        let p = glam::Vec4::from(uniform.water_plane);
        let n = p.truncate().extend(0.);
        let mirror = Mat4::IDENTITY - Mat4::from_cols(n * p.x, n * p.y, n * p.z, n * p.w) * 2.;
        let mut u = *uniform;
        let vp = Mat4::from_cols_array_2d(&u.view_proj) * mirror;
        u.view_proj = vp.to_cols_array_2d();
        u.inverse_view_proj = vp.inverse().to_cols_array_2d();
        for v in [
            &mut u.camera_position,
            &mut u.view_right,
            &mut u.view_up,
            &mut u.view_dir,
        ] {
            *v = (mirror * glam::Vec4::from(*v)).to_array();
        }
        // Screen-space AO belongs to the main camera only.
        u.visibility_layout[3] = 0;
        ctx.queue
            .write_buffer(&pass.camera, 0, bytemuck::bytes_of(&u));
        for (m, lod) in instances
            .iter()
            .zip(lods)
            .filter(|(m, _)| m.surfaces_visible)
        {
            for b in m.batches_for_lod(lod).filter(|b| receiver(b)) {
                let cull = !b.render_backfaces();
                pass.pipelines[cull as usize].get_or_insert_with(|| {
                    create_model_pipeline_with_fragment_entry(
                        device,
                        ctx.model_shader.as_ref().unwrap(),
                        &ctx.model_pipeline_layout,
                        "planar mirror",
                        ModelPipelineBlend::Opaque,
                        "fs_mirror",
                        cull,
                        1,
                    )
                });
            }
        }
        pass
    }
    pub(super) fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        auras: &[&WeaponVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("planar mirror"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, &self.group, &[]);
        for (i, m) in instances
            .iter()
            .enumerate()
            .filter(|(_, m)| m.surfaces_visible)
        {
            for b in m.batches_for_lod(&lods[i]).filter(|b| receiver(b)) {
                pass.set_vertex_buffer(0, m.asset.vertex_buffer.slice(..));
                pass.set_index_buffer(m.asset.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                self.pipelines[usize::from(!b.render_backfaces())]
                    .as_ref()
                    .unwrap()
                    .draw(&mut pass, (i, m), b, None, auras, dissolves, &mut None);
            }
        }
    }
}
fn receiver(b: &DrawBatch) -> bool {
    b.index_count > 0
        && b.draw_role.renders_in_main_pass()
        && b.prepared_material.shader_family != MaterialShaderFamily::Water
        && matches!(
            b.pass(),
            PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
        )
}
