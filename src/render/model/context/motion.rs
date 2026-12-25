//! Main-view motion. Commit poses and wave fields only after the prepass reads the prior submission.
use super::*;
use wgpu::{TextureFormat as Format, TextureUsages as Usage};

pub(super) fn layout() -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = visibility::caster_layout().to_vec();
    let mut transform = visibility::uniform_layout();
    transform.binding = 12;
    entries.push(transform);
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 13,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    });
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: 15,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    });
    entries
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Transform {
    stable: [[f32; 4]; 4],
    previous: [[f32; 4]; 4],
    // xyz is previous wind. w is set only when the previous main frame is valid.
    wind: [f32; 4],
    bg_wind: [f32; 4],
    time: [f32; 4],
    prev_wave_area: [f32; 4],
    prev_wave_params: [f32; 4],
}

fn create_prev_wave(device: &wgpu::Device, size: wgpu::Extent3d) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("previous BG dynamic wave"),
            size: wgpu::Extent3d {
                width: size.width.max(1),
                height: size.height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: Format::Rg16Float,
            usage: Usage::TEXTURE_BINDING | Usage::COPY_DST,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

#[derive(Default)]
pub(super) struct MotionPipelines {
    layout: Option<wgpu::BindGroupLayout>,
    pipelines: HashMap<(MaterialLayoutKind, bool), wgpu::RenderPipeline>,
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
impl MotionPipelines {
    pub(super) fn pipeline_ids(&self) -> Vec<String> {
        let mut ids: Vec<_> = self
            .pipelines
            .iter()
            .map(|(k, p)| format!("motion_{k:?}:{p:?}"))
            .collect();
        ids.sort();
        ids
    }
}

pub(super) struct MotionPass {
    transform: wgpu::Buffer,
    poses: Vec<wgpu::Buffer>,
    prev_wave: wgpu::TextureView,
    pub velocity: wgpu::TextureView,
    pub expected: wgpu::TextureView,
    pub depth: wgpu::TextureView,
    pub previous: Option<wgpu::TextureView>,
    wind: [f32; 4],
    bg_wind: [f32; 4],
    time: f32,
    wave_area: [f32; 4],
    wave_params: [f32; 4],
}

impl MotionPass {
    fn new(device: &wgpu::Device, size: [u32; 2], color_history: bool) -> Self {
        let view = |label, format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    format,
                    usage: usage | Usage::TEXTURE_BINDING,
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    dimension: wgpu::TextureDimension::D2,
                    mip_level_count: 1,
                    sample_count: 1,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let render = Usage::RENDER_ATTACHMENT | Usage::COPY_SRC;
        Self {
            velocity: view("velocity", Format::Rg16Float, render),
            expected: view("expected previous Z", Format::R16Float, render),
            depth: view("motion depth", Format::Depth32Float, render),
            previous: color_history.then(|| {
                view(
                    "previous motion depth",
                    Format::Depth32Float,
                    Usage::COPY_DST,
                )
            }),
            transform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("motion transforms"),
                size: std::mem::size_of::<Transform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            poses: Vec::new(),
            prev_wave: create_prev_wave(
                device,
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            ),
            wind: [0.; 4],
            bg_wind: [0.; 4],
            time: 0.,
            wave_area: [0.; 4],
            wave_params: [0.; 4],
        }
    }

    pub(super) fn draw(
        &self,
        ctx: &ModelRenderContext,
        encoder: &mut FrameEncoder,
        scene: visibility::Casters,
    ) {
        let groups = self
            .poses
            .iter()
            .map(|pose| {
                let mut entries = ctx
                    .targets
                    .maps
                    .caster_entries(&ctx.frame.camera_buffer)
                    .to_vec();
                entries.push(wgpu::BindGroupEntry {
                    binding: 12,
                    resource: self.transform.as_entire_binding(),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 13,
                    resource: pose.as_entire_binding(),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 15,
                    resource: wgpu::BindingResource::TextureView(&self.prev_wave),
                });
                let motion_layout = ctx
                    .pipelines
                    .motion_pipelines
                    .layout
                    .as_ref()
                    .expect("motion layout prepared");
                encoder.cache.bind(
                    &ctx.gpu.device,
                    &wgpu::BindGroupDescriptor {
                        label: Some("motion pose"),
                        layout: motion_layout,
                        entries: &entries,
                    },
                )
            })
            .collect::<Vec<_>>();
        let colors = [&self.velocity, &self.expected].map(|view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })
        });
        visibility::draw_depth(
            &self.depth,
            encoder,
            &ctx.pipelines.motion_pipelines.pipelines,
            &groups,
            &colors,
            &scene,
            false,
        );
        for (m, prev) in scene.models.iter().zip(&self.poses) {
            encoder
                .raw
                .copy_buffer_to_buffer(&m.joint_buffer, 0, prev, 0, prev.size());
        }
        let cur_wave = ctx.targets.maps.wave_texture();
        let prev_wave = self.prev_wave.texture();
        if cur_wave.size() == prev_wave.size() {
            encoder.raw.copy_texture_to_texture(
                cur_wave.as_image_copy(),
                prev_wave.as_image_copy(),
                cur_wave.size(),
            );
        }
    }

    pub(super) fn finish(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(previous) = &self.previous {
            encoder.copy_texture_to_texture(
                self.depth.texture().as_image_copy(),
                previous.texture().as_image_copy(),
                self.depth.texture().size(),
            );
        }
    }
}

pub(super) fn prepare(
    ctx: &mut ModelRenderContext,
    size: [u32; 2],
    models: &[&ModelInstance],
    lods: &[FrameLod],
    stable: [[f32; 4]; 4],
    previous: Option<(glam::Mat4, f32)>,
    o: ModelRenderOptions,
) {
    let motion_layout = ctx
        .pipelines
        .motion_pipelines
        .layout
        .get_or_insert_with(|| {
            ctx.gpu
                .device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("motion"),
                    entries: &layout(),
                })
        })
        .clone();
    let device = &ctx.gpu.device;
    let color = o.taa_enabled && !o.taa_camera_only;
    let mut motion = ctx
        .targets
        .motion
        .take()
        .filter(|m| {
            let t = m.depth.texture();
            [t.width(), t.height()] == size && m.previous.is_some() == color
        })
        .unwrap_or_else(|| MotionPass::new(device, size, color));
    let wave_size = ctx.targets.maps.wave_texture().size();
    if motion.prev_wave.texture().size() != wave_size {
        motion.prev_wave = create_prev_wave(device, wave_size);
        // Prior wave field resized; disable stale previous-frame wave offset for this frame.
        motion.wave_area = [0.; 4];
        motion.wave_params = [0.; 4];
    }
    motion.poses.truncate(models.len());
    for (i, (m, lod)) in models.iter().zip(lods).enumerate() {
        let bytes = JOINT_STORAGE_HEADER_SIZE + 64 * m.joint_count().max(1) as u64;
        if motion.poses.get(i).is_none_or(|p| p.size() != bytes) {
            let prev = ctx.gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("previous world and joints"),
                size: bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            if i == motion.poses.len() {
                motion.poses.push(prev);
            } else {
                motion.poses[i] = prev;
            }
        }
        for b in m.batches_for_lod(lod).filter(|b| {
            b.draw_role.renders_in_main_pass()
                && matches!(
                    b.pass(),
                    PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
                )
        }) {
            let cull = !b.render_backfaces();
            if !ctx
                .pipelines
                .motion_pipelines
                .pipelines
                .contains_key(&(b.layout, cull))
            {
                let pipeline = visibility::depth_pipeline(ctx, b.layout, Some(&motion_layout), cull);
                ctx.pipelines
                    .motion_pipelines
                    .pipelines
                    .insert((b.layout, cull), pipeline);
            }
        }
    }
    motion.wind[3] = f32::from(previous.is_some());
    let transform = Transform {
        stable,
        previous: previous.map_or(stable, |(m, _)| m.to_cols_array_2d()),
        wind: motion.wind,
        bg_wind: motion.bg_wind,
        time: [motion.time, 0., 0., 0.],
        prev_wave_area: motion.wave_area,
        prev_wave_params: motion.wave_params,
    };
    ctx.gpu
        .queue
        .write_buffer(&motion.transform, 0, bytemuck::bytes_of(&transform));
    motion.wind[..3].copy_from_slice(&o.material_wind);
    motion.bg_wind = [
        o.bg_wind_secondary[0],
        o.bg_wind_secondary[1],
        o.bg_wind_secondary[2],
        o.bg_wind_speed,
    ];
    motion.time = o.uv_scroll_time;
    if let Some([area, params]) = ctx.frame.wave_field {
        motion.wave_area = area;
        motion.wave_params = params;
    } else {
        motion.wave_area = [0.; 4];
        motion.wave_params = [0.; 4];
    }
    ctx.targets.motion = Some(motion);
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
impl ModelRenderContext {
    pub(crate) fn motion_textures(&self) -> Option<(&wgpu::Texture, &wgpu::Texture)> {
        let m = self.targets.motion.as_ref()?;
        Some((m.velocity.texture(), m.depth.texture()))
    }
}
