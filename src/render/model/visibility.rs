//! Directional shadow and screen-space visibility prepasses for forward lighting.
use super::*;
use glam::{Mat4, Vec3};
use wgpu::{
    BindGroupLayoutEntry as LayoutEntry, BindingType as Type, ShaderStages as Stage,
    TextureFormat as Format, TextureUsages as Usage,
};

pub(super) fn uniform_layout() -> LayoutEntry {
    LayoutEntry {
        binding: 0,
        visibility: Stage::VERTEX_FRAGMENT,
        ty: Type::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

pub(super) fn caster_layout() -> [LayoutEntry; 3] {
    [
        uniform_layout(),
        LayoutEntry {
            binding: 9,
            visibility: Stage::VERTEX,
            ty: Type::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        LayoutEntry {
            binding: 10,
            visibility: Stage::VERTEX,
            ty: Type::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ]
}

pub(super) fn camera_layout() -> Vec<LayoutEntry> {
    let mut entries = caster_layout().to_vec();
    let depth = Type::Texture {
        sample_type: wgpu::TextureSampleType::Depth,
        view_dimension: wgpu::TextureViewDimension::D2Array,
        multisampled: false,
    };
    let fragment = |binding, ty| LayoutEntry {
        binding,
        visibility: Stage::FRAGMENT,
        ty,
        count: None,
    };
    entries.extend([
        noise_layout(),
        fragment(
            11,
            Type::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::CubeArray,
                multisampled: false,
            },
        ),
        fragment(
            14,
            Type::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        ),
        fragment(2, depth),
        fragment(6, depth),
        fragment(
            7,
            Type::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
        ),
        fragment(8, Type::Sampler(wgpu::SamplerBindingType::Comparison)),
    ]);
    entries
}

pub(super) struct Maps {
    pub(super) probes: probes::ProbeArray,
    pub(super) probe_volumes: wgpu::Buffer,
    empty_depth: wgpu::TextureView,
    empty_ao: wgpu::TextureView,
    directional: wgpu::TextureView,
    pub(super) point: wgpu::TextureView,
    ao: wgpu::TextureView,
    wave: wgpu::TextureView,
    linear: wgpu::Sampler,
    comparison: wgpu::Sampler,
}

impl Maps {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let depth = depth_texture(device, [1; 2], 2).create_view(&Default::default());
        let neutral = texture(
            device,
            [1; 2],
            Format::Rg16Float,
            Usage::TEXTURE_BINDING | Usage::COPY_DST | Usage::COPY_SRC,
            "empty RG",
        )
        .create_view(&Default::default());
        let sampler = |compare| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                compare,
                ..Default::default()
            })
        };
        Self {
            probes: probes::ProbeArray::empty(device),
            probe_volumes: probes::create_volume_buffer(device),
            empty_depth: depth.clone(),
            empty_ao: neutral.clone(),
            directional: depth.clone(),
            point: depth,
            ao: neutral.clone(),
            wave: neutral,
            linear: sampler(None),
            comparison: sampler(Some(wgpu::CompareFunction::LessEqual)),
        }
    }

    pub(super) fn wave_texture(&self) -> &wgpu::Texture {
        self.wave.texture()
    }

    pub(super) fn caster_entries<'a>(
        &'a self,
        camera: &'a wgpu::Buffer,
    ) -> [wgpu::BindGroupEntry<'a>; 3] {
        [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 9,
                resource: wgpu::BindingResource::TextureView(&self.wave),
            },
            wgpu::BindGroupEntry {
                binding: 10,
                resource: wgpu::BindingResource::Sampler(&self.linear),
            },
        ]
    }

    pub(super) fn caster_group(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        camera: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("caster camera"),
            layout,
            entries: &self.caster_entries(camera),
        })
    }

    pub(super) fn entries<'a>(
        &'a self,
        camera: &'a wgpu::Buffer,
        noise: &'a wgpu::Buffer,
    ) -> Vec<wgpu::BindGroupEntry<'a>> {
        let mut entries = self.caster_entries(camera).to_vec();
        entries.extend([
            wgpu::BindGroupEntry {
                binding: 11,
                resource: wgpu::BindingResource::TextureView(&self.probes.view),
            },
            wgpu::BindGroupEntry {
                binding: 14,
                resource: self.probe_volumes.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: noise.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&self.directional),
            },
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(&self.point),
            },
            wgpu::BindGroupEntry {
                binding: 7,
                resource: wgpu::BindingResource::TextureView(&self.ao),
            },
            wgpu::BindGroupEntry {
                binding: 8,
                resource: wgpu::BindingResource::Sampler(&self.comparison),
            },
        ]);
        entries
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct CascadeSize {
    pub side: u32,
    pub layers: u32,
}

pub(super) fn shadow_side(o: ModelRenderOptions) -> u32 {
    match (o.shadow_resolution, o.quality_tier) {
        (ShadowResolution::Low512, _) => 512,
        (ShadowResolution::Normal1024, QualityTier::Medium) => 512,
        (ShadowResolution::Normal1024, _) => 1024,
        (ShadowResolution::High2048, QualityTier::Medium) => 1024,
        (ShadowResolution::High2048, _) => 2048,
        (ShadowResolution::Auto, QualityTier::Medium) => 512,
        (ShadowResolution::Auto, _) => 1024,
    }
}

pub(super) fn cascade_size(o: ModelRenderOptions) -> CascadeSize {
    let layers = match o.shadow_cascades {
        ShadowCascades::Two => 2,
        ShadowCascades::Three => 3,
        ShadowCascades::Four | ShadowCascades::Focus { .. } => 4,
    };
    CascadeSize {
        side: shadow_side(o),
        layers,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Targets {
    shadows: Option<CascadeSize>,
    ao: Option<[u32; 2]>,
    ao_mode: AoMode,
    temporal: bool,
}

pub(super) fn ao_size(viewport: [u32; 2], options: ModelRenderOptions) -> Option<[u32; 2]> {
    let base = match options.ao_mode {
        AoMode::Off => return None,
        AoMode::Ssao => viewport.into_iter().max().unwrap().div_ceil(1536).max(1),
        AoMode::Gtao => 2,
    };
    let divisor = if options.quality_tier == QualityTier::Medium {
        base * 2
    } else {
        base
    };
    Some(viewport.map(|v| v.div_ceil(divisor).max(1)))
}

pub(super) fn raw_format(mode: AoMode) -> Format {
    if mode == AoMode::Gtao {
        Format::Rg16Float
    } else {
        Format::Rg32Float
    }
}

pub(super) fn depth_pyramid_levels([w, h]: [u32; 2]) -> u32 {
    (w.max(h).max(1).ilog2() + 1).min(5)
}

pub(super) fn depth_pyramid_bytes(size: [u32; 2]) -> u64 {
    (0..depth_pyramid_levels(size))
        .map(|level| {
            u64::from((size[0] >> level).max(1)) * u64::from((size[1] >> level).max(1)) * 2
        })
        .sum()
}

impl Targets {
    fn new(viewport: [u32; 2], options: ModelRenderOptions) -> Self {
        Self {
            shadows: options.shadows_enabled.then(|| cascade_size(options)),
            ao: ao_size(viewport, options),
            ao_mode: options.ao_mode,
            temporal: options.temporal_ao(),
        }
    }
}

// Fit camera-depth slices in light space, clipped to the scene's bounding sphere AABB.
// Retain the full caster depth range, including casters behind the viewer.
fn fit_cascades(
    camera: &mut CameraUniform,
    center: Vec3,
    radius: f32,
    options: ModelRenderOptions,
) {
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
    let size = cascade_size(options);
    let focus = match options.shadow_cascades {
        ShadowCascades::Focus { center, radius }
            if radius.is_finite() && radius > 0. && Vec3::from(center).is_finite() =>
        {
            Vec3::from(center).extend(radius.max(0.001))
        }
        _ => glam::Vec4::ZERO,
    };
    camera.cascade_focus = focus.to_array();
    let count = size.layers as usize - usize::from(focus.w > 0.);
    let mut start = near;
    for i in 0..count {
        let t = (i + 1) as f32 / count as f32;
        camera.cascade_splits[i] = 0.5 * (near * (far / near).powf(t) + near + (far - near) * t);
    }
    let overlap = (0.04 * (far - near)).min((camera.cascade_splits[0] - near) * 0.4);
    camera.cascade_params = [
        count as f32,
        overlap,
        options.shadow_filter as u32 as f32,
        3.99 * radius,
    ];
    let vp = Mat4::from_cols_array_2d(&camera.view_proj);
    let horizontal = Vec3::from_slice(&camera.view_right) / vp.row(0).truncate().length();
    let vertical = Vec3::from_slice(&camera.view_up) / vp.row(1).truncate().length();
    for i in 0..size.layers as usize {
        let end = camera.cascade_splits[i] + overlap;
        let (lo, hi) = if i == count {
            let c = view.transform_point3(focus.truncate()).truncate();
            (c - focus.w, c + focus.w)
        } else {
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
            start = camera.cascade_splits[i] - overlap;
            (lo, hi)
        };
        let extent = (hi - lo)
            .max_element()
            .max(if i == count { 0.001 } else { radius * 0.01 })
            * 1.02;
        let texel = extent / size.side as f32;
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
        camera.cascade_texels[i] = texel;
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

pub(super) fn depth_texture(device: &wgpu::Device, size: [u32; 2], layers: u32) -> wgpu::Texture {
    let mut usage = Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING;
    if cfg!(test) {
        usage |= Usage::COPY_SRC;
    }
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("visibility depth"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: layers,
        },
        dimension: wgpu::TextureDimension::D2,
        format: Format::Depth32Float,
        mip_level_count: 1,
        sample_count: 1,
        usage,
        view_formats: &[],
    })
}

pub(super) fn depth_layers(texture: &wgpu::Texture) -> Vec<wgpu::TextureView> {
    (0..texture.depth_or_array_layers())
        .map(|i| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: i,
                array_layer_count: Some(1),
                ..Default::default()
            })
        })
        .collect()
}

pub(super) fn draw_depth(
    view: &wgpu::TextureView,
    encoder: &mut FrameEncoder,
    pipelines: &HashMap<(MaterialLayoutKind, bool), wgpu::RenderPipeline>,
    cameras: &[wgpu::BindGroup],
    colors: &[Option<wgpu::RenderPassColorAttachment>],
    scene: &Casters,
    shadow: bool,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("visibility depth"),
        color_attachments: colors,
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view,
            stencil_ops: None,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.),
                store: wgpu::StoreOp::Store,
            }),
        }),
        ..Default::default()
    });
    let mut state = PassStateCache::default();
    for (index, (&model, lod)) in scene.models.iter().zip(scene.lods).enumerate() {
        if !model.surfaces_visible || model.asset.draw_batches.is_empty() {
            continue;
        }

        state.set_bind_group0(&mut pass, &cameras[if colors.is_empty() { 0 } else { index }]);
        state.set_vertex_buffer(&mut pass, &model.asset.vertex_buffer);
        state.set_index_buffer(&mut pass, &model.asset.index_buffer);
        for batch in model.batches_for_lod(lod).filter(|b| {
            b.draw_role.renders_in_main_pass()
                && matches!(
                    b.pass(),
                    PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
                )
        }) {
            state.set_pipeline(
                &mut pass,
                &pipelines[&(batch.layout, !shadow && !batch.render_backfaces())],
            );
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

fn noise_layout() -> wgpu::BindGroupLayoutEntry {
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
    maps: &Maps,
    noise: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene camera"),
        layout,
        entries: &maps.entries(camera, noise),
    })
}

pub(super) fn temporal_layout() -> Vec<LayoutEntry> {
    let mut entries = vec![uniform_layout()];
    for binding in 1..=5 {
        entries.push(LayoutEntry {
            binding,
            visibility: Stage::FRAGMENT,
            ty: Type::Texture {
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
                sample_type: if binding == 1 {
                    wgpu::TextureSampleType::Depth
                } else {
                    wgpu::TextureSampleType::Float { filterable: true }
                },
            },
            count: None,
        });
    }
    entries
}

struct AoPipelines {
    shader: wgpu::ShaderModule,
    occlusion: wgpu::RenderPipeline,
    bilateral: wgpu::RenderPipeline,
    gtao_prefilter: Option<[wgpu::RenderPipeline; 2]>,
    temporal: Option<(wgpu::BindGroupLayout, SurfacePipeline)>,
}

impl AoPipelines {
    fn ensure_temporal(&mut self, device: &wgpu::Device) {
        if self.temporal.is_some() {
            return;
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("temporal AO"),
            entries: &temporal_layout(),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("temporal AO"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = create_post_pipeline(
            device,
            &self.shader,
            &pl,
            "temporal AO",
            "fs_temporal_ao",
            Format::Rg16Float,
        );
        self.temporal = Some((layout, pipeline));
    }
}

fn ao_pipelines(device: &wgpu::Device, mode: AoMode) -> AoPipelines {
    let ao_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("screen space ambient occlusion"),
        source: wgpu::ShaderSource::Wgsl(shaders::ssao().into()),
    });
    let fullscreen = |entry, format: Format| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: None,
            vertex: wgpu::VertexState {
                module: &ao_shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &ao_shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            depth_stencil: None,
            primitive: Default::default(),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    let occlusion = fullscreen("fs_occlusion", raw_format(mode));
    let bilateral = fullscreen("fs_bilateral", Format::Rg16Float);
    let gtao_prefilter = (mode == AoMode::Gtao).then(|| {
        [
            fullscreen("fs_prefilter_depth0", Format::R16Float),
            fullscreen("fs_prefilter_depth_mip", Format::R16Float),
        ]
    });
    AoPipelines {
        shader: ao_shader,
        occlusion,
        bilateral,
        gtao_prefilter,
        temporal: None,
    }
}

struct TemporalAo {
    history: wgpu::TextureView,
}
impl TemporalAo {
    fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let history = texture(
            device,
            size,
            Format::Rg16Float,
            Usage::COPY_DST | Usage::TEXTURE_BINDING,
            "AO history",
        )
        .create_view(&Default::default());
        Self { history }
    }

    fn resolve(
        &self,
        ctx: &ModelRenderContext,
        encoder: &mut FrameEncoder,
        ao: &AmbientTargets,
        layout: &wgpu::BindGroupLayout,
        pipeline: &SurfacePipeline,
    ) {
        let motion = ctx.targets.motion.as_ref().unwrap();
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: ctx.frame.camera_buffer.as_entire_binding(),
        }];
        for (i, v) in [
            &motion.depth,
            &ao.output,
            &self.history,
            &motion.velocity,
            &motion.expected,
        ]
        .into_iter()
        .enumerate()
        {
            entries.push(wgpu::BindGroupEntry {
                binding: i as u32 + 1,
                resource: wgpu::BindingResource::TextureView(v),
            });
        }
        let group = encoder.cache.bind(
            &ctx.gpu.device,
            &wgpu::BindGroupDescriptor {
                label: Some("temporal AO"),
                layout,
                entries: &entries,
            },
        );
        // Raw AO has no readers after the bilateral filter. Reuse it for resolve.
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("temporal AO"),
                color_attachments: &[attachment(&ao.raw)],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline.gpu);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.raw.copy_texture_to_texture(
            ao.raw.texture().as_image_copy(),
            self.history.texture().as_image_copy(),
            ao.raw.texture().size(),
        );
    }
}
struct AmbientTargets {
    temporal: Option<TemporalAo>,
    depth: wgpu::TextureView,
    pyramid_mips: Vec<wgpu::TextureView>,
    prefilter0: Option<wgpu::BindGroup>,
    prefilter_mips: Vec<wgpu::BindGroup>,
    raw: wgpu::TextureView,
    output: wgpu::TextureView,
    sample: wgpu::BindGroup,
    blur: wgpu::BindGroup,
}

pub(super) struct Casters<'a> {
    pub(super) models: &'a [&'a ModelInstance],
    pub(super) lods: &'a [FrameLod],
    pub(super) auras: &'a [&'a ModelVfxAuraResource],
    pub(super) dissolves: &'a [&'a VfxDissolveResource],
}

pub(super) struct VisibilityPass {
    pipelines: HashMap<(MaterialLayoutKind, bool), wgpu::RenderPipeline>,
    scene_camera: wgpu::BindGroup,
    cameras: [(wgpu::Buffer, wgpu::BindGroup); 4],
    ao_pipelines: Option<AoPipelines>,
    shadow: Option<Vec<wgpu::TextureView>>,
    ambient: Option<AmbientTargets>,
    targets: Targets,
}

pub(super) fn depth_pipeline(
    context: &ModelRenderContext,
    kind: MaterialLayoutKind,
    motion: Option<&wgpu::BindGroupLayout>,
    cull_backfaces: bool,
) -> wgpu::RenderPipeline {
    let colors = [
        Some(Format::Rg16Float.into()),
        Some(Format::R16Float.into()),
    ];
    let device = &context.gpu.device;
    let shader = context.model_shader(kind, false);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("visibility casters"),
        immediate_size: 0,
        bind_group_layouts: &[
            Some(motion.unwrap_or(&context.gpu.caster_layout)),
            Some(&context.gpu.material_bind_group_layout[&kind]),
            Some(&context.gpu.joint_bind_group_layout),
            Some(&context.gpu.surface_overlay_bind_group_layout),
        ],
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("visibility depth"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(if motion.is_some() {
                "vs_motion"
            } else {
                "vs_main"
            }),
            compilation_options: Default::default(),
            buffers: &[GpuVertex::layout()],
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(if motion.is_some() {
                "fs_motion"
            } else {
                "fs_visibility_depth"
            }),
            compilation_options: Default::default(),
            targets: if motion.is_some() { &colors } else { &[] },
        }),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: Format::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: cull_backfaces.then_some(wgpu::Face::Back),
            ..Default::default()
        },
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

impl VisibilityPass {
    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(super) fn has_transient_targets(&self) -> bool {
        self.shadow.is_some() || self.ambient.is_some()
    }
    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(super) fn pipeline_ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self
            .pipelines
            .iter()
            .map(|(k, p)| format!("vis_depth_{k:?}:{p:?}"))
            .collect();
        if let Some(ao) = &self.ao_pipelines {
            ids.push(format!("ao_occ:{:?}", ao.occlusion));
            ids.push(format!("ao_bilat:{:?}", ao.bilateral));
            if let Some(pre) = &ao.gtao_prefilter {
                ids.push(format!("ao_pre0:{:?}", pre[0]));
                ids.push(format!("ao_pre1:{:?}", pre[1]));
            }
            if let Some((_, t)) = &ao.temporal {
                ids.push(format!("ao_temp:{:?}", t.gpu));
            }
        }
        ids.sort();
        ids
    }
    pub(super) fn prepare_layout(
        &mut self,
        context: &ModelRenderContext,
        kind: MaterialLayoutKind,
        cull_backfaces: bool,
    ) {
        if self.pipelines.contains_key(&(kind, cull_backfaces)) {
            return;
        }
        let pipeline = depth_pipeline(context, kind, None, cull_backfaces);
        self.pipelines.insert((kind, cull_backfaces), pipeline);
    }
    fn new(context: &ModelRenderContext) -> Self {
        let device = &context.gpu.device;
        let cameras = std::array::from_fn(|_| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cascade camera"),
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
        });
        Self {
            pipelines: HashMap::new(),
            scene_camera: context.targets.maps.caster_group(
                device,
                &context.gpu.caster_layout,
                &context.frame.camera_buffer,
            ),
            cameras,
            ao_pipelines: None,
            shadow: None,
            ambient: None,
            targets: Targets {
                shadows: None,
                ao: None,
                ao_mode: AoMode::Off,
                temporal: false,
            },
        }
    }

    fn resize(
        &mut self,
        device: &wgpu::Device,
        camera: &wgpu::Buffer,
        targets: Targets,
        maps: &mut Maps,
    ) -> bool {
        let mut changed = false;
        if let Some(size) = targets.shadows
            && targets.shadows != self.targets.shadows
        {
            let depth = depth_texture(device, [size.side; 2], size.layers);
            self.shadow = Some(depth_layers(&depth));
            maps.directional = depth.create_view(&Default::default());
            changed = true;
        }
        if targets.ao_mode != self.targets.ao_mode {
            self.ao_pipelines = None;
        }
        if targets.ao != self.targets.ao
            || targets.ao_mode != self.targets.ao_mode
            || targets.temporal != self.targets.temporal
        {
            self.ambient = targets.ao.map(|size| {
                let depth = depth_texture(device, size, 1).create_view(&Default::default());
                let raw = texture(
                    device,
                    size,
                    raw_format(targets.ao_mode),
                    Usage::TEXTURE_BINDING | Usage::COPY_SRC,
                    "raw AO",
                )
                .create_view(&Default::default());
                let filtered = texture(
                    device,
                    size,
                    Format::Rg16Float,
                    Usage::TEXTURE_BINDING,
                    "bilateral AO",
                );
                let output = filtered.create_view(&Default::default());
                maps.ao = if targets.temporal {
                    raw.clone()
                } else {
                    output.clone()
                };
                changed = true;
                let group = |binding, pipeline: &wgpu::RenderPipeline, view: &wgpu::TextureView| {
                    device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("AO inputs"),
                        layout: &pipeline.get_bind_group_layout(0),
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: camera.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding,
                                resource: wgpu::BindingResource::TextureView(view),
                            },
                        ],
                    })
                };
                let ao_pipes = self
                    .ao_pipelines
                    .get_or_insert_with(|| ao_pipelines(device, targets.ao_mode));
                let (pyramid_full, pyramid_mips, prefilter0, prefilter_mips) =
                    if targets.ao_mode == AoMode::Gtao {
                        let [prefilter0_pipe, prefilter_mip_pipe] =
                            ao_pipes.gtao_prefilter.as_ref().unwrap();
                        let levels = depth_pyramid_levels(size);
                        let pyramid_tex = device.create_texture(&wgpu::TextureDescriptor {
                            label: Some("AO depth pyramid"),
                            size: wgpu::Extent3d {
                                width: size[0],
                                height: size[1],
                                depth_or_array_layers: 1,
                            },
                            mip_level_count: levels,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: Format::R16Float,
                            usage: Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING,
                            view_formats: &[],
                        });
                        let full = pyramid_tex.create_view(&Default::default());
                        let mips: Vec<_> = (0..levels)
                            .map(|level| {
                                pyramid_tex.create_view(&wgpu::TextureViewDescriptor {
                                    base_mip_level: level,
                                    mip_level_count: Some(1),
                                    ..Default::default()
                                })
                            })
                            .collect();
                        let p0 = group(1, prefilter0_pipe, &depth);
                        let pmips: Vec<_> = mips
                            .iter()
                            .take(mips.len().saturating_sub(1))
                            .map(|prev| {
                                device.create_bind_group(&wgpu::BindGroupDescriptor {
                                    label: Some("AO depth mip input"),
                                    layout: &prefilter_mip_pipe.get_bind_group_layout(0),
                                    entries: &[wgpu::BindGroupEntry {
                                        binding: 2,
                                        resource: wgpu::BindingResource::TextureView(prev),
                                    }],
                                })
                            })
                            .collect();
                        (full, mips, Some(p0), pmips)
                    } else {
                        let dummy = texture(
                            device,
                            [1, 1],
                            Format::R16Float,
                            Usage::TEXTURE_BINDING,
                            "AO depth dummy",
                        )
                        .create_view(&Default::default());
                        (dummy, Vec::new(), None, Vec::new())
                    };
                let sample = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("AO occlusion inputs"),
                    layout: &ao_pipes.occlusion.get_bind_group_layout(0),
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: camera.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&depth),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&pyramid_full),
                        },
                    ],
                });
                let blur = group(2, &ao_pipes.bilateral, &raw);
                if targets.temporal {
                    ao_pipes.ensure_temporal(device);
                }
                AmbientTargets {
                    temporal: targets.temporal.then(|| TemporalAo::new(device, size)),
                    depth,
                    pyramid_mips,
                    prefilter0,
                    prefilter_mips,
                    raw,
                    output,
                    sample,
                    blur,
                }
            });
        }
        self.targets = targets;
        changed
    }

    pub(super) fn draw(
        &self,
        ctx: &ModelRenderContext,
        encoder: &mut FrameEncoder,
        scene: Casters,
    ) {
        if self.targets.shadows.is_some() {
            let layers = self.shadow.as_ref().unwrap();
            for (depth, (_, camera)) in layers.iter().zip(&self.cameras) {
                draw_depth(
                    depth,
                    encoder,
                    &self.pipelines,
                    std::slice::from_ref(camera),
                    &[],
                    &scene,
                    true,
                );
            }
        }
        if let Some(ao) = &self.ambient {
            draw_depth(
                &ao.depth,
                encoder,
                &self.pipelines,
                std::slice::from_ref(&self.scene_camera),
                &[],
                &scene,
                false,
            );
            let ao_pipes = self.ao_pipelines.as_ref().unwrap();
            if let Some(p0_group) = &ao.prefilter0 {
                let [prefilter0_pipe, prefilter_mip_pipe] =
                    ao_pipes.gtao_prefilter.as_ref().unwrap();
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("AO depth pyramid mip0"),
                        color_attachments: &[attachment(&ao.pyramid_mips[0])],
                        ..Default::default()
                    });
                    pass.set_pipeline(prefilter0_pipe);
                    pass.set_bind_group(0, p0_group, &[]);
                    pass.draw(0..3, 0..1);
                }
                for (group, out) in ao.prefilter_mips.iter().zip(ao.pyramid_mips.iter().skip(1)) {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("AO depth pyramid mip"),
                        color_attachments: &[attachment(out)],
                        ..Default::default()
                    });
                    pass.set_pipeline(prefilter_mip_pipe);
                    pass.set_bind_group(0, group, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            for (pipeline, group, out) in [
                (&ao_pipes.occlusion, &ao.sample, &ao.raw),
                (&ao_pipes.bilateral, &ao.blur, &ao.output),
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
            if let Some(temporal) = &ao.temporal {
                let (layout, pipeline) = ao_pipes
                    .temporal
                    .as_ref()
                    .expect("temporal AO pipeline prepared");
                temporal.resolve(ctx, encoder, ao, layout, pipeline);
            }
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
            self.frame.wave_field = None;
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
        self.frame.wave_field = Some([
            [center[0], center[1], radius.recip(), saturation],
            [scale, amplitude, 0., 0.],
        ]);
        if self.targets.maps.wave.texture().width() != side {
            let device = &self.gpu.device;
            self.targets.maps.wave = texture(
                device,
                [side; 2],
                Format::Rg16Float,
                Usage::TEXTURE_BINDING | Usage::COPY_DST | Usage::COPY_SRC,
                "BG dynamic wave",
            )
            .create_view(&Default::default());
            if let Some(pass) = &mut self.targets.visibility {
                pass.scene_camera = self.targets.maps.caster_group(
                    device,
                    &self.gpu.caster_layout,
                    &self.frame.camera_buffer,
                );
                for (buffer, group) in &mut pass.cameras {
                    *group =
                        self.targets
                            .maps
                            .caster_group(device, &self.gpu.caster_layout, buffer);
                }
            }
            if let Some(pass) = &mut self.targets.point_shadow_pass {
                pass.rebind(device, &self.gpu.caster_layout, &self.targets.maps);
            }
            refresh(self);
        }
        let data: Vec<u16> = rg
            .iter()
            .flatten()
            .map(|&v| half::f16::from_f32(v.clamp(-65504., 65504.)).to_bits())
            .collect();
        let wave = self.targets.maps.wave.texture();
        self.gpu.queue.write_texture(
            wave.as_image_copy(),
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(side * 4),
                ..Default::default()
            },
            wave.size(),
        );
        Ok(())
    }
}

// Rebind consumers only when a texture handle changes.
pub(super) fn refresh(ctx: &mut ModelRenderContext) {
    ctx.frame.camera_bind_group = camera_group(
        &ctx.gpu.device,
        &ctx.gpu.camera_layout,
        &ctx.frame.camera_buffer,
        &ctx.targets.maps,
        &ctx.gpu.bg_noise_table,
    );
    if let Some(pass) = &mut ctx.targets.material_decals {
        pass.rebind(&ctx.gpu, &ctx.frame.camera_buffer, &ctx.targets.maps);
    }
    if let Some(pass) = &mut ctx.targets.refraction {
        pass.rebind(
            &ctx.gpu,
            ctx.pipelines.refraction_pipelines.camera_layout(),
            &ctx.frame.camera_buffer,
            &ctx.targets.maps,
        );
    }
    if let Some(pass) = &mut ctx.targets.mirror {
        pass.rebind(&ctx.gpu, &ctx.targets.maps);
    }
}

pub(super) fn release_inactive(ctx: &mut ModelRenderContext, o: ModelRenderOptions, point: bool) {
    let t = &mut ctx.targets;
    let mut changed = false;
    if !point && t.point_shadow_pass.take().is_some() {
        t.maps.point = t.maps.empty_depth.clone();
        changed = true;
    }
    if let Some(pass) = &mut t.visibility {
        if !o.shadows_enabled && pass.shadow.take().is_some() {
            t.maps.directional = t.maps.empty_depth.clone();
            pass.targets.shadows = None;
            changed = true;
        }
        if o.ao_mode == AoMode::Off && pass.ambient.take().is_some() {
            t.maps.ao = t.maps.empty_ao.clone();
            pass.targets.ao = None;
            changed = true;
        }
    }
    if changed {
        refresh(ctx);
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
    if let Some([area, params]) = ctx.frame.wave_field {
        camera.wave_area = area;
        camera.wave_params[..2].copy_from_slice(&params[..2]);
    }
    if targets.shadows.is_none() && targets.ao.is_none() {
        return;
    }
    if ctx.targets.visibility.is_none() {
        ctx.targets.visibility = Some(VisibilityPass::new(ctx));
    }
    if ctx.targets.visibility.as_mut().unwrap().resize(
        &ctx.gpu.device,
        &ctx.frame.camera_buffer,
        targets,
        &mut ctx.targets.maps,
    ) {
        refresh(ctx);
    }
    let pass = ctx.targets.visibility.as_ref().unwrap();
    if let Some(size) = targets.shadows {
        fit_cascades(camera, center.into(), radius, options);
        for (i, (buffer, _)) in pass.cameras.iter().take(size.layers as usize).enumerate() {
            let mut shadow_camera = *camera;
            shadow_camera.view_proj = camera.cascade_projection[i];
            ctx.gpu
                .queue
                .write_buffer(buffer, 0, bytemuck::bytes_of(&shadow_camera));
        }
    }
    if let Some([w, h]) = targets.ao {
        let gtao_level = match options.ao_mode {
            AoMode::Gtao => match options.quality_tier {
                QualityTier::High | QualityTier::Auto => 2.,
                QualityTier::Medium | QualityTier::Low => 1.,
            },
            _ => 0.,
        };
        camera.occlusion_params = [
            w as f32,
            h as f32,
            (radius * 0.095).clamp(0.035, 1.0),
            gtao_level,
        ];
        camera.local_counts[1] = ctx.targets.temporal.samples();
    }
}

#[cfg(test)]
#[path = "visibility/tests.rs"]
mod tests;
