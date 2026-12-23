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
    vfx_group: wgpu::BindGroup,
    depth: wgpu::TextureView,
    viewport: [u32; 2],
    pipelines: HashMap<(MaterialLayoutKind, bool), SurfacePipeline>,
    alpha: HashMap<(MaterialLayoutKind, bool), SurfacePipeline>,
    indices: Option<wgpu::Buffer>,
    transparent: Vec<SceneTransparentDraw>,
    depth_row: [f32; 4],
}
impl Mirror {
    pub(super) fn rebind(&mut self, gpu: &SharedGpu, maps: &visibility::Maps) {
        self.group = visibility::camera_group(
            &gpu.device, &gpu.camera_layout, &self.camera, maps, &gpu.bg_noise_table,
        );
    }

    pub(super) fn prepare(
        ctx: &ModelRenderContext,
        old: Option<Self>,
        viewport: [u32; 2],
        uniform: &CameraUniform,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
    ) -> Self {
        let device = &ctx.gpu.device;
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
                &ctx.gpu.camera_layout,
                &camera,
                &ctx.targets.maps,
                &ctx.gpu.bg_noise_table,
            );
            Self {
                vfx_group: vfx_camera_group(device, &ctx.gpu.vfx_camera_layout, &camera),
                camera,
                group,
                depth: depth(),
                viewport,
                pipelines: HashMap::new(),
                alpha: HashMap::new(),
                indices: None,
                transparent: Vec::new(),
                depth_row: [0.; 4],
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
        u.occlusion_params = [0.; 4];
        u.material_optics[3] = 1.;
        pass.depth_row = preview_camera_depth_row(&u);
        // Keep the main camera's transparent index streams intact. Pack only
        // reflected triangles in back-to-front order into a single reusable buffer.
        let sorted = sorted_scene_transparent_draws(
            instances,
            lods,
            -Vec3::from_slice(&u.view_dir),
            ModelRenderOptions {
                weighted_oit: false,
                ..Default::default()
            },
        );
        pass.transparent.clear();
        let mut indices = Vec::new();
        for mut draw in sorted.draws {
            let b = &instances[draw.instance_index].asset.draw_batches[draw.batch_index];
            if b.prepared_material.shader_family == MaterialShaderFamily::Water
                || !b.draw_role.renders_in_main_pass()
                || b.prepared_material.shader_family == MaterialShaderFamily::CharacterOcclusion
            {
                continue;
            }
            let cull = !b.render_backfaces();
            pass.alpha.entry((b.layout, cull)).or_insert_with(|| {
                create_model_pipeline_with_fragment_entry(
                    device,
                    ctx.model_shader(b.layout, false),
                    &ctx.gpu.model_pipeline_layout[&b.layout],
                    "mirror alpha",
                    ModelPipelineBlend::Alpha,
                    "fs_mirror_alpha",
                    cull,
                    1,
                )
            });
            let start = draw.index_start as usize;
            draw.index_start = indices.len() as u32;
            indices.extend_from_slice(
                &sorted.indices[draw.instance_index][start..start + draw.index_count as usize],
            );
            pass.transparent.push(draw);
        }
        if !indices.is_empty() {
            let bytes = bytemuck::cast_slice(&indices);
            if pass
                .indices
                .as_ref()
                .is_none_or(|b| b.size() < bytes.len() as u64)
            {
                pass.indices = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("mirror transparent indices"),
                    size: bytes.len() as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            ctx.gpu.queue
                .write_buffer(pass.indices.as_ref().unwrap(), 0, bytes);
        }
        ctx.gpu.queue
            .write_buffer(&pass.camera, 0, bytemuck::bytes_of(&u));
        for (m, lod) in instances
            .iter()
            .zip(lods)
            .filter(|(m, _)| m.surfaces_visible)
        {
            for b in m.batches_for_lod(lod).filter(|b| receiver(b)) {
                let cull = !b.render_backfaces();
                pass.pipelines.entry((b.layout, cull)).or_insert_with(|| {
                    create_model_pipeline_with_fragment_entry(
                        device,
                        ctx.model_shader(b.layout, false),
                        &ctx.gpu.model_pipeline_layout[&b.layout],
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
        encoder: &mut FrameEncoder,
        target: &wgpu::TextureView,
        ctx: &ModelRenderContext,
        batches: &[&VfxParticles],
        scene: Option<&wgpu::BindGroup>,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        auras: &[&ModelVfxAuraResource],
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
        let mut state = PassStateCache::default();
        state.set_bind_group0(&mut pass, &self.group);
        for (i, m) in instances
            .iter()
            .enumerate()
            .filter(|(_, m)| m.surfaces_visible)
        {
            for b in view::solid_batches(m, &lods[i]).filter(|b| receiver(b)) {
                state.set_vertex_buffer(&mut pass, &m.asset.vertex_buffer);
                state.set_index_buffer(&mut pass, &m.asset.index_buffer);
                self.pipelines[&(b.layout, !b.render_backfaces())].draw_cached(
                    &mut pass,
                    &mut state,
                    (i, m),
                    b,
                    None,
                    auras,
                    dissolves,
                    &mut None,
                );
            }
        }
        for d in &self.transparent {
            let m = instances[d.instance_index];
            let b = &m.asset.draw_batches[d.batch_index];
            state.set_vertex_buffer(&mut pass, &m.asset.vertex_buffer);
            state.set_index_buffer(&mut pass, self.indices.as_ref().unwrap());
            self.alpha[&(b.layout, !b.render_backfaces())].draw_cached(
                &mut pass,
                &mut state,
                (d.instance_index, m),
                b,
                Some(d.index_start..d.index_start + d.index_count),
                auras,
                dissolves,
                &mut None,
            );
        }
        // The main scene depth and screen copies are unavailable in this view.
        // Soft particles use the ordinary depth-tested variant.
        for (i, item) in ordered_vfx_batches(batches, self.depth_row, false) {
            if match item {
                VfxDrawItem::Quad(r) => r.screen_copy,
                VfxDrawItem::Mesh(r) => r.screen_copy,
                VfxDrawItem::Polyline(r) => r.screen_copy,
                VfxDrawItem::Decal(..) => true,
            } {
                continue;
            }
            pass.set_bind_group(2, scene.unwrap(), &[]);
            ctx.draw_vfx_item(&mut pass, i, batches[i], item, Some(&self.vfx_group));
        }
    }
}
fn receiver(b: &DrawBatch) -> bool {
    b.index_count > 0
        && b.draw_role.renders_in_main_pass()
        && b.prepared_material.shader_family != MaterialShaderFamily::Water
        && b.solid_pass().is_some()
}
