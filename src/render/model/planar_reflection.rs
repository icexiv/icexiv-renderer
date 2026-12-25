//! Multi-height clustered planar water reflections. Store each mesh's area vector
//! in model space so instance scaling and placement cluster visible water surfaces
//! into up to MAX_PLANES independent reflection heights.
use super::*;
use glam::{Mat4, Vec3, Vec4};

pub(super) const MAX_PLANES: usize = 4;
const CLUSTER_HEIGHT_EPS: f32 = 0.25;
const CLUSTER_NORMAL_DOT: f32 = 0.98;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuWaterPlanes {
    pub planes: [[f32; 4]; MAX_PLANES],
    /// x: active plane count (0..=4), yzw: reserved
    pub count: [u32; 4],
}

impl GpuWaterPlanes {
    pub(crate) fn from_planes(planes: &[Vec4]) -> Self {
        let mut out = Self {
            planes: [[0.0; 4]; MAX_PLANES],
            count: [0; 4],
        };
        let n = planes.len().min(MAX_PLANES);
        out.count[0] = n as u32;
        for (dst, src) in out.planes.iter_mut().zip(planes.iter().take(n)) {
            *dst = src.to_array();
        }
        out
    }
}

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

struct PlaneCluster {
    normal_sum: Vec3,
    offset_sum: f32,
    area_sum: f32,
}

impl PlaneCluster {
    fn representative(&self) -> Vec4 {
        let n = self.normal_sum.normalize_or_zero();
        let d = self.offset_sum / self.area_sum.max(1e-8);
        n.extend(d)
    }

    fn plane_height(&self) -> f32 {
        let rep = self.representative();
        -rep.w / rep.y.max(1e-4)
    }
}

/// Cluster raw world-space `(normal, point, area)` water plane samples by height
/// and orientation into up to `MAX_PLANES` area-ranked planes.
pub(crate) fn cluster_samples(mut samples: Vec<(Vec3, Vec3, f32)>, max_planes: usize) -> Vec<Vec4> {
    if samples.is_empty() || max_planes == 0 {
        return Vec::new();
    }
    samples.sort_by(|a, b| b.2.total_cmp(&a.2));
    let mut clusters: Vec<PlaneCluster> = Vec::new();
    for (n, center, area) in samples {
        let d = -n.dot(center);
        let y = -d / n.y.max(1e-4);
        if let Some(c) = clusters.iter_mut().find(|c| {
            let rep = c.representative();
            rep.truncate().dot(n) >= CLUSTER_NORMAL_DOT
                && (c.plane_height() - y).abs() <= CLUSTER_HEIGHT_EPS
        }) {
            c.normal_sum += n * area;
            c.offset_sum += d * area;
            c.area_sum += area;
        } else {
            clusters.push(PlaneCluster {
                normal_sum: n * area,
                offset_sum: d * area,
                area_sum: area,
            });
        }
    }
    clusters.sort_by(|a, b| b.area_sum.total_cmp(&a.area_sum));
    clusters
        .into_iter()
        .take(max_planes.min(MAX_PLANES))
        .map(|c| c.representative())
        .collect()
}

pub(super) fn clustered(
    instances: &[&ModelInstance],
    lods: &[FrameLod],
    options: ModelRenderOptions,
) -> Vec<Vec4> {
    if !options.water_planar_reflections || !options.water_screen_reflections {
        return Vec::new();
    }
    let mut samples = Vec::new();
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
            let area_mag = world_area.length();
            if area_mag <= 1e-8 {
                continue;
            }
            let n = world_area / area_mag;
            if n.y >= 0.95 {
                samples.push((n, m.world.transform_point3(center), area_mag));
            }
        }
    }
    cluster_samples(samples, MAX_PLANES)
}

struct MirrorLayer {
    camera: wgpu::Buffer,
    group: wgpu::BindGroup,
    vfx_group: wgpu::BindGroup,
    transparent: Vec<SceneTransparentDraw>,
    depth_row: [f32; 4],
}

#[derive(Default)]
pub(super) struct MirrorPipelines {
    pipelines: HashMap<(MaterialLayoutKind, bool), SurfacePipeline>,
    alpha: HashMap<(MaterialLayoutKind, bool), SurfacePipeline>,
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
impl MirrorPipelines {
    pub(super) fn pipeline_ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self
            .pipelines
            .iter()
            .map(|(k, p)| format!("mirror_opaque_{k:?}:{:?}", p.gpu))
            .chain(
                self.alpha
                    .iter()
                    .map(|(k, p)| format!("mirror_alpha_{k:?}:{:?}", p.gpu)),
            )
            .collect();
        ids.sort();
        ids
    }
}

pub(super) struct Mirror {
    layers: Vec<MirrorLayer>,
    depth: wgpu::TextureView,
    viewport: [u32; 2],
    indices: Option<wgpu::Buffer>,
}

impl Mirror {
    pub(super) fn rebind(&mut self, gpu: &SharedGpu, maps: &visibility::Maps) {
        for layer in &mut self.layers {
            layer.group = visibility::camera_group(
                &gpu.device,
                &gpu.camera_layout,
                &layer.camera,
                maps,
                &gpu.bg_noise_table,
            );
        }
    }

    pub(super) fn prepare(
        ctx: &mut ModelRenderContext,
        old: Option<Self>,
        viewport: [u32; 2],
        uniform: &CameraUniform,
        planes: &[Vec4],
        instances: &[&ModelInstance],
        lods: &[FrameLod],
    ) -> Self {
        let make_depth = |device: &wgpu::Device| {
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
        let mut pass = old.unwrap_or_else(|| Self {
            layers: Vec::new(),
            depth: make_depth(&ctx.gpu.device),
            viewport,
            indices: None,
        });
        if pass.viewport != viewport {
            pass.depth = make_depth(&ctx.gpu.device);
            pass.viewport = viewport;
        }
        let plane_count = planes.len().min(MAX_PLANES);
        while pass.layers.len() < plane_count {
            let device = &ctx.gpu.device;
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
            let vfx_group = vfx_camera_group(device, &ctx.gpu.vfx_camera_layout, &camera);
            pass.layers.push(MirrorLayer {
                camera,
                group,
                vfx_group,
                transparent: Vec::new(),
                depth_row: [0.; 4],
            });
        }
        pass.layers.truncate(plane_count);

        let mut indices = Vec::new();
        for (layer, &p) in pass.layers.iter_mut().zip(planes.iter().take(plane_count)) {
            let n = p.truncate().extend(0.);
            let mirror =
                Mat4::IDENTITY - Mat4::from_cols(n * p.x, n * p.y, n * p.z, n * p.w) * 2.;
            let mut u = *uniform;
            u.water_plane = p.to_array();
            let vp = Mat4::from_cols_array_2d(&u.view_proj) * mirror;
            u.view_proj = vp.to_cols_array_2d();
            u.inverse_view_proj = vp.inverse().to_cols_array_2d();
            for v in [
                &mut u.camera_position,
                &mut u.view_right,
                &mut u.view_up,
                &mut u.view_dir,
            ] {
                *v = (mirror * Vec4::from(*v)).to_array();
            }
            // Screen-space AO belongs to the main camera only.
            u.occlusion_params = [0.; 4];
            u.material_optics[3] = 1.;
            layer.depth_row = preview_camera_depth_row(&u);
            // Pack reflected triangles in back-to-front order into the shared index buffer.
            let sorted = sorted_scene_transparent_draws(
                instances,
                lods,
                -Vec3::from_slice(&u.view_dir),
                ModelRenderOptions {
                    weighted_oit: false,
                    ..Default::default()
                },
            );
            layer.transparent.clear();
            for mut draw in sorted.draws {
                let b = &instances[draw.instance_index].asset.draw_batches[draw.batch_index];
                if b.prepared_material.shader_family == MaterialShaderFamily::Water
                    || !b.draw_role.renders_in_main_pass()
                    || b.prepared_material.shader_family == MaterialShaderFamily::CharacterOcclusion
                {
                    continue;
                }
                let cull = !b.render_backfaces();
                if !ctx.pipelines.mirror_pipelines.alpha.contains_key(&(b.layout, cull)) {
                    let shader = ctx.model_shader(b.layout, false).clone();
                    let pipe = create_model_pipeline_with_fragment_entry(
                        &ctx.gpu.device,
                        &shader,
                        &ctx.gpu.model_pipeline_layout[&b.layout],
                        "mirror alpha",
                        ModelPipelineBlend::Alpha,
                        "fs_mirror_alpha",
                        cull,
                        1,
                    );
                    ctx.pipelines.mirror_pipelines.alpha.insert((b.layout, cull), pipe);
                }
                let start = draw.index_start as usize;
                draw.index_start = indices.len() as u32;
                indices.extend_from_slice(
                    &sorted.indices[draw.instance_index][start..start + draw.index_count as usize],
                );
                layer.transparent.push(draw);
            }
            ctx.gpu
                .queue
                .write_buffer(&layer.camera, 0, bytemuck::bytes_of(&u));
        }
        if !indices.is_empty() {
            let bytes = bytemuck::cast_slice(&indices);
            if pass
                .indices
                .as_ref()
                .is_none_or(|b| b.size() < bytes.len() as u64)
            {
                pass.indices = Some(ctx.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("mirror transparent indices"),
                    size: bytes.len() as u64,
                    usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            ctx.gpu
                .queue
                .write_buffer(pass.indices.as_ref().unwrap(), 0, bytes);
        }
        for (m, lod) in instances
            .iter()
            .zip(lods)
            .filter(|(m, _)| m.surfaces_visible)
        {
            for b in m.batches_for_lod(lod).filter(|b| receiver(b)) {
                let cull = !b.render_backfaces();
                if !ctx.pipelines.mirror_pipelines.pipelines.contains_key(&(b.layout, cull)) {
                    let shader = ctx.model_shader(b.layout, false).clone();
                    let pipe = create_model_pipeline_with_fragment_entry(
                        &ctx.gpu.device,
                        &shader,
                        &ctx.gpu.model_pipeline_layout[&b.layout],
                        "planar mirror",
                        ModelPipelineBlend::Opaque,
                        "fs_mirror",
                        cull,
                        1,
                    );
                    ctx.pipelines
                        .mirror_pipelines
                        .pipelines
                        .insert((b.layout, cull), pipe);
                }
            }
        }
        pass
    }

    pub(super) fn draw(
        &self,
        encoder: &mut FrameEncoder,
        snapshot: &RefractionPass,
        ctx: &ModelRenderContext,
        batches: &[&VfxParticles],
        scene: Option<&wgpu::BindGroup>,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        auras: &[&ModelVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) {
        for (layer_idx, layer) in self.layers.iter().enumerate() {
            let target = snapshot.mirror_view(layer_idx as u32);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("planar mirror"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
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
            state.set_bind_group0(&mut pass, &layer.group);
            for (i, m) in instances
                .iter()
                .enumerate()
                .filter(|(_, m)| m.surfaces_visible)
            {
                for b in view::solid_batches(m, &lods[i]).filter(|b| receiver(b)) {
                    state.set_vertex_buffer(&mut pass, &m.asset.vertex_buffer);
                    state.set_index_buffer(&mut pass, &m.asset.index_buffer);
                    ctx.pipelines.mirror_pipelines.pipelines[&(b.layout, !b.render_backfaces())]
                        .draw_cached(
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
            for d in &layer.transparent {
                let m = instances[d.instance_index];
                let b = &m.asset.draw_batches[d.batch_index];
                state.set_vertex_buffer(&mut pass, &m.asset.vertex_buffer);
                state.set_index_buffer(&mut pass, self.indices.as_ref().unwrap());
                ctx.pipelines.mirror_pipelines.alpha[&(b.layout, !b.render_backfaces())]
                    .draw_cached(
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
            for (i, item) in ordered_vfx_batches(batches, layer.depth_row, false) {
                if match item {
                    VfxDrawItem::Quad(r) => r.screen_copy,
                    VfxDrawItem::Mesh(r) => r.screen_copy,
                    VfxDrawItem::Polyline(r) => r.screen_copy,
                    VfxDrawItem::Decal(..) => true,
                } {
                    continue;
                }
                pass.set_bind_group(2, scene.unwrap(), &[]);
                ctx.draw_vfx_item(&mut pass, i, batches[i], item, Some(&layer.vfx_group));
            }
        }
    }
}

fn receiver(b: &DrawBatch) -> bool {
    b.index_count > 0
        && b.draw_role.renders_in_main_pass()
        && b.prepared_material.shader_family != MaterialShaderFamily::Water
        && b.solid_pass().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_plane_clustering_merges_coplanar_and_separates_stepped_heights() {
        let samples = vec![
            (Vec3::Y, Vec3::new(0.0, 0.0, 0.0), 10.0),
            (Vec3::Y, Vec3::new(4.0, 0.12, 2.0), 6.0), // within 0.25m of y=0 -> merges
            (Vec3::Y, Vec3::new(0.0, 2.5, 0.0), 12.0),
            (Vec3::Y, Vec3::new(0.0, 5.0, 0.0), 8.0),
            (Vec3::Y, Vec3::new(0.0, 8.0, 0.0), 4.0),
            (Vec3::Y, Vec3::new(0.0, 12.0, 0.0), 2.0), // 5th smallest -> dropped at MAX_PLANES=4
        ];
        let planes = cluster_samples(samples, MAX_PLANES);
        assert_eq!(planes.len(), 4);
        // Ranked by total area descending: y~0 (16), y=2.5 (12), y=5.0 (8), y=8.0 (4).
        let heights: Vec<f32> = planes.iter().map(|p| -p.w / p.y).collect();
        assert!((heights[0] - 0.045).abs() < 0.01, "merged y={}", heights[0]);
        assert!((heights[1] - 2.5).abs() < 1e-4);
        assert!((heights[2] - 5.0).abs() < 1e-4);
        assert!((heights[3] - 8.0).abs() < 1e-4);
    }
}
