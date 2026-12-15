//! Directional shadow and screen-space visibility prepasses for forward lighting.
use super::*;
use glam::{Mat4, Vec3};
use wgpu::{TextureFormat as Format, TextureUsages as Usage};

pub(super) fn buffer(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("scene lighting visibility maps"),
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

pub(super) fn layout_entry() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 2,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

const CASCADE_SIDE: u32 = 1024;
const CASCADES: usize = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Targets {
    shadows: bool,
    ao: Option<[u32; 2]>,
}

impl Targets {
    fn new(viewport: [u32; 2], options: ModelRenderOptions) -> Self {
        // Preserve aspect ratio and bound memory on very large export targets.
        let divisor = viewport.into_iter().max().unwrap().div_ceil(1536).max(1);
        Self {
            shadows: options.shadows_enabled,
            ao: options
                .ssao_enabled
                .then(|| viewport.map(|v| v.div_ceil(divisor).max(1))),
        }
    }

    fn layout(self) -> [u32; 4] {
        let first = (point_shadow::BUFFER_BYTES / 4) as u32;
        let side = if self.shadows { CASCADE_SIDE } else { 0 };
        let ao = first + side * side * CASCADES as u32;
        let stride = self
            .ao
            .map_or(0, |[width, _]| (width * 2).next_multiple_of(64));
        [first, side, ao, stride]
    }

    fn bytes(self) -> u64 {
        let [_, _, start, stride] = self.layout();
        4 * u64::from(start + stride * self.ao.map_or(0, |s| s[1]))
    }
}

// Fit camera-depth slices in light space, clipped to the scene's bounding sphere AABB.
// Retain the full caster depth range, including casters behind the viewer.
fn fit_cascades(camera: &mut CameraUniform, center: Vec3, radius: f32) {
    let eye = Vec3::from_slice(&camera.camera_position);
    let forward = -Vec3::from_slice(&camera.view_dir);
    let light = Vec3::from_slice(&camera.light_dir)
        .try_normalize()
        .unwrap_or(Vec3::Y);
    let up = if light.y.abs() > 0.95 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    let radius = radius.max(0.1) * 1.1;
    let view = Mat4::look_at_rh(center + light * (2. * radius), center, up);
    let distance = (center - eye).dot(forward);
    let near = (distance - radius).max(0.01);
    let far = (distance + radius).max(near + 0.01);
    let split = 0.5 * ((near * far).sqrt() + (near + far) * 0.5);
    let overlap = 0.04 * (far - near);
    camera.cascade_params = [split, overlap, 0., 0.];
    let vp = Mat4::from_cols_array_2d(&camera.view_proj);
    let horizontal = Vec3::from_slice(&camera.view_right) / vp.row(0).truncate().length();
    let vertical = Vec3::from_slice(&camera.view_up) / vp.row(1).truncate().length();
    for (i, (start, end)) in [(near, split + overlap), ((split - overlap).max(near), far)]
        .into_iter()
        .enumerate()
    {
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = -min;
        for x in [-1., 1.] {
            for y in [-1., 1.] {
                let ray = forward + x * horizontal + y * vertical;
                for z in [start, end] {
                    let corner = view.transform_point3(eye + ray * z);
                    min = min.min(corner);
                    max = max.max(corner);
                }
            }
        }
        let lo = min.truncate().max(glam::Vec2::splat(-radius));
        let hi = max.truncate().min(glam::Vec2::splat(radius));
        let extent = (hi - lo).max_element().clamp(radius * 0.01, 2. * radius) * 1.01;
        let texel = extent / CASCADE_SIDE as f32;
        let mid = (((lo + hi) * 0.5) / texel).round() * texel;
        let half = extent * 0.5;
        let proj = Mat4::orthographic_rh(
            mid.x - half,
            mid.x + half,
            mid.y - half,
            mid.y + half,
            0.01 * radius,
            4. * radius,
        );
        camera.cascade_projection[i] = (proj * view).to_cols_array_2d();
        camera.cascade_params[2 + i] = texel;
    }
}

fn texture(
    device: &wgpu::Device,
    size: [u32; 2],
    format: Format,
    usage: Usage,
    label: &str,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: Usage::RENDER_ATTACHMENT | usage,
        view_formats: &[],
    })
}

struct DepthTarget {
    texture: wgpu::Texture,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

impl DepthTarget {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let depth = texture(
            device,
            size,
            Format::Depth24Plus,
            Usage::empty(),
            "visibility depth test",
        )
        .create_view(&Default::default());
        let texture = texture(
            device,
            size,
            Format::R32Float,
            Usage::COPY_SRC | Usage::TEXTURE_BINDING,
            "visibility depth map",
        );
        let color = texture.create_view(&Default::default());
        Self {
            texture,
            color,
            depth,
        }
    }

    fn draw(
        &self,
        encoder: &mut FrameEncoder,
        pipelines: &HashMap<MaterialLayoutKind, [wgpu::RenderPipeline; 2]>,
        camera: &wgpu::BindGroup,
        scene: &Casters,
        shadow: bool,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("visibility depth"),
            color_attachments: &[attachment(&self.color)],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                stencil_ops: None,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Discard,
                }),
            }),
            ..Default::default()
        });
        pass.set_bind_group(0, camera, &[]);
        for (&model, lod) in scene.models.iter().zip(scene.lods) {
            if !model.surfaces_visible || model.asset.draw_batches.is_empty() {
                continue;
            }

            pass.set_vertex_buffer(0, model.asset.vertex_buffer.slice(..));
            pass.set_index_buffer(
                model.asset.index_buffer.slice(..),
                wgpu::IndexFormat::Uint32,
            );
            for batch in model.batches_for_lod(lod).filter(|b| {
                b.draw_role.renders_in_main_pass()
                    && matches!(
                        b.pass(),
                        PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
                    )
            }) {
                pass.set_pipeline(
                    &pipelines[&batch.layout][usize::from(!shadow && !batch.render_backfaces())],
                );
                draw_model_batch_range(
                    &mut pass,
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

fn attachment(view: &wgpu::TextureView) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        resolve_target: None,
        depth_slice: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
            store: wgpu::StoreOp::Store,
        },
    })
}

fn copy_map(
    encoder: &mut FrameEncoder,
    map: &wgpu::Texture,
    buffer: &wgpu::Buffer,
    start: u32,
    stride: u32,
) {
    encoder.raw.copy_texture_to_buffer(
        map.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: u64::from(start) * 4,
                bytes_per_row: Some(stride * 4),
                rows_per_image: None,
            },
        },
        map.size(),
    );
}

pub(super) fn noise_layout() -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 5,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(std::mem::size_of_val(&CLIENT_BG_NOISE) as u64),
        },
        count: None,
    }
}

pub(super) fn camera_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    camera: &wgpu::Buffer,
    visibility: &wgpu::Buffer,
    noise: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene camera"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: visibility.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: noise.as_entire_binding(),
            },
        ],
    })
}

struct AmbientTargets {
    depth: DepthTarget,
    raw: wgpu::TextureView,
    filtered: wgpu::Texture,
    output: wgpu::TextureView,
    sample: wgpu::BindGroup,
    blur: wgpu::BindGroup,
}

pub(super) struct Casters<'a> {
    pub(super) models: &'a [&'a ModelInstance],
    pub(super) lods: &'a [FrameLod],
    pub(super) auras: &'a [&'a WeaponVfxAuraResource],
    pub(super) dissolves: &'a [&'a VfxDissolveResource],
}

pub(super) struct VisibilityPass {
    pipelines: HashMap<MaterialLayoutKind, [wgpu::RenderPipeline; 2]>,
    cameras: [(wgpu::Buffer, wgpu::BindGroup); CASCADES],
    sample: wgpu::RenderPipeline,
    blur: wgpu::RenderPipeline,
    shadow: Option<DepthTarget>,
    ambient: Option<AmbientTargets>,
    targets: Targets,
}

impl VisibilityPass {
    pub(super) fn prepare_layout(
        &mut self,
        context: &ModelRenderContext,
        kind: MaterialLayoutKind,
    ) {
        if self.pipelines.contains_key(&kind) {
            return;
        }
        let device = &context.gpu.device;
        let shader = context.model_shader(kind, false);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("visibility casters"),
            immediate_size: 0,
            bind_group_layouts: &[
                Some(&context.gpu.camera_layout),
                Some(&context.gpu.material_bind_group_layout[&kind]),
                Some(&context.gpu.joint_bind_group_layout),
                Some(&context.gpu.surface_overlay_bind_group_layout),
            ],
        });
        let pipelines = [None, Some(wgpu::Face::Back)].map(|cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("visibility depth"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[GpuVertex::layout()],
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("fs_visibility_depth"),
                    compilation_options: Default::default(),
                    targets: &[Some(Format::R32Float.into())],
                }),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: Format::Depth24Plus,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..Default::default()
                },
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        });
        self.pipelines.insert(kind, pipelines);
    }
    fn new(context: &mut ModelRenderContext) -> Self {
        let device = &context.gpu.device;
        let cameras = std::array::from_fn(|_| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cascade camera"),
                size: std::mem::size_of::<CameraUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let group = camera_group(
                device,
                &context.gpu.camera_layout,
                &buffer,
                &context.targets.visibility_buffer,
                &context.gpu.bg_noise_table,
            );
            (buffer, group)
        });
        let ao_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("screen space ambient occlusion"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!(concat!(env!("OUT_DIR"), "/ssao.wgsl")).into(),
            ),
        });
        let fullscreen = |entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &ao_shader,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &ao_shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(Format::Rg32Float.into())],
                }),
                depth_stencil: None,
                primitive: Default::default(),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            pipelines: HashMap::new(),
            cameras,
            sample: fullscreen("fs_occlusion"),
            blur: fullscreen("fs_bilateral"),
            shadow: None,
            ambient: None,
            targets: Targets {
                shadows: false,
                ao: None,
            },
        }
    }

    fn resize(&mut self, device: &wgpu::Device, camera: &wgpu::Buffer, targets: Targets) {
        if targets.shadows && self.shadow.is_none() {
            self.shadow = Some(DepthTarget::new(device, [CASCADE_SIDE; 2]));
        }
        if targets.ao != self.targets.ao {
            self.ambient = targets.ao.map(|size| {
                let depth = DepthTarget::new(device, size);
                let raw = texture(
                    device,
                    size,
                    Format::Rg32Float,
                    Usage::TEXTURE_BINDING,
                    "raw SSAO",
                )
                .create_view(&Default::default());
                let filtered = texture(
                    device,
                    size,
                    Format::Rg32Float,
                    Usage::COPY_SRC,
                    "bilateral SSAO",
                );
                let output = filtered.create_view(&Default::default());
                let group = |pipeline: &wgpu::RenderPipeline, view: &wgpu::TextureView| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("SSAO inputs"),
                        layout: &pipeline.get_bind_group_layout(0),
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: camera.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(view),
                            },
                        ],
                    })
                };
                let sample = group(&self.sample, &depth.color);
                let blur = group(&self.blur, &raw);
                AmbientTargets {
                    depth,
                    raw,
                    filtered,
                    output,
                    sample,
                    blur,
                }
            });
        }
        self.targets = targets;
    }

    pub(super) fn draw(
        &self,
        encoder: &mut FrameEncoder,
        camera: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        scene: Casters,
    ) {
        let [first, side, start, stride] = self.targets.layout();
        if self.targets.shadows {
            let map = self.shadow.as_ref().unwrap();
            for (i, (_, camera)) in self.cameras.iter().enumerate() {
                map.draw(encoder, &self.pipelines, camera, &scene, true);
                copy_map(
                    encoder,
                    &map.texture,
                    buffer,
                    first + i as u32 * side * side,
                    side,
                );
            }
        }
        if let Some(ao) = &self.ambient {
            ao.depth
                .draw(encoder, &self.pipelines, camera, &scene, false);
            for (pipeline, group, out) in [
                (&self.sample, &ao.sample, &ao.raw),
                (&self.blur, &ao.blur, &ao.output),
            ] {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("screen visibility"),
                    color_attachments: &[attachment(out)],
                    ..Default::default()
                });
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
            }
            copy_map(encoder, &ao.filtered, buffer, start, stride);
        }
    }
}

impl ModelRenderContext {
    /// Supply one frame of the bgprop DynamicWave RG field in world XZ.
    /// The square spans center ± radius. An empty frame disables displacement.
    /// Default SHPK sampling scale and amplitude are 1 and 3 respectively.
    pub fn set_dynamic_wave(
        &mut self,
        side: u32,
        center: [f32; 2],
        radius: f32,
        saturation: f32,
        scale: f32,
        amplitude: f32,
        rg: &[[f32; 2]],
    ) -> anyhow::Result<()> {
        if rg.is_empty() {
            self.frame.wave_field.clear();
            return Ok(());
        }
        anyhow::ensure!(
            side <= 1024
                && rg.len() == side as usize * side as usize
                && radius > 0.
                && saturation > 0.
                && radius.recip().is_finite()
                && [center[0], center[1], radius, saturation, scale, amplitude]
                    .iter()
                    .all(|x| x.is_finite())
                && rg.iter().flatten().all(|x| x.is_finite()),
            "invalid dynamic wave field"
        );
        self.frame.wave_field.clear();
        self.frame.wave_field.extend([
            side as f32,
            center[0],
            center[1],
            radius.recip(),
            saturation,
            scale,
            amplitude,
        ]);
        self.frame.wave_field.extend_from_slice(bytemuck::cast_slice(rg));
        Ok(())
    }
}

pub(super) fn prepare(
    ctx: &mut ModelRenderContext,
    camera: &mut CameraUniform,
    viewport: [u32; 2],
    center: [f32; 3],
    radius: f32,
    options: ModelRenderOptions,
) {
    let targets = Targets::new(viewport, options);
    let required = targets.bytes() + 4 * ctx.frame.wave_field.len() as u64;
    if required > ctx.targets.visibility_buffer.size() {
        // Groups keep resource handles, so refresh every consumer of the shared buffer.
        ctx.targets.visibility_buffer = buffer(&ctx.gpu.device, required);
        ctx.frame.camera_bind_group = camera_group(
            &ctx.gpu.device,
            &ctx.gpu.camera_layout,
            &ctx.frame.camera_buffer,
            &ctx.targets.visibility_buffer,
            &ctx.gpu.bg_noise_table,
        );
        if let Some(pass) = &mut ctx.targets.visibility {
            for (buffer, group) in &mut pass.cameras {
                *group = camera_group(
                    &ctx.gpu.device,
                    &ctx.gpu.camera_layout,
                    buffer,
                    &ctx.targets.visibility_buffer,
                    &ctx.gpu.bg_noise_table,
                );
            }
        }
        ctx.frame.light_cameras = SceneLightCameras::default();
        ctx.targets.point_shadow_pass = None;
        ctx.targets.material_decals = None;
        ctx.targets.refraction = None;
        ctx.targets.mirror = None;
    }
    if !ctx.frame.wave_field.is_empty() {
        // Aligned buffer offsets stay exactly representable at WebGPU storage limits.
        camera.material_optics[2] = (targets.bytes() / 4) as f32;
        ctx.gpu.queue.write_buffer(
            &ctx.targets.visibility_buffer,
            targets.bytes(),
            bytemuck::cast_slice(&ctx.frame.wave_field),
        );
    }
    if !targets.shadows && targets.ao.is_none() {
        return;
    }
    if ctx.targets.visibility.is_none() {
        ctx.targets.visibility = Some(VisibilityPass::new(ctx));
    }
    let pass = ctx.targets.visibility.as_mut().unwrap();
    pass.resize(&ctx.gpu.device, &ctx.frame.camera_buffer, targets);
    camera.visibility_layout = targets.layout();
    if targets.shadows {
        fit_cascades(camera, center.into(), radius);
        for (i, (buffer, _)) in pass.cameras.iter().enumerate() {
            let mut shadow_camera = *camera;
            shadow_camera.view_proj = camera.cascade_projection[i];
            shadow_camera.occlusion_params[3] = 1.;
            ctx.gpu.queue
                .write_buffer(buffer, 0, bytemuck::bytes_of(&shadow_camera));
        }
    }
    if let Some([w, h]) = targets.ao {
        camera.occlusion_params = [w as f32, h as f32, (radius * 0.095).clamp(0.035, 1.0), 0.];
    }
}

#[cfg(test)]
#[path = "visibility/tests.rs"]
mod tests;
