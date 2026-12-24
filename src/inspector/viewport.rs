use super::resources::{Model, Skeleton};
use crate::animation::PapPose;
use eframe::{
    egui::{self, Color32, Rect, Sense, Stroke, TextureId, Ui, pos2, vec2},
    egui_wgpu::RenderState,
    wgpu,
};
use glam::{Mat4, Vec3};
use crate::render::{
    ModelDebugMode, ModelInstance, ModelRenderContext, ModelRenderOptions, PreparedModelOptions,
};
use std::sync::mpsc;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Output {
    Scene,
    Depth,
    BloomX,
    BloomY,
    #[default]
    Compose,
}
impl Output {
    pub const ALL: [Self; 5] = [
        Self::Scene,
        Self::Depth,
        Self::BloomX,
        Self::BloomY,
        Self::Compose,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Scene => "Scene HDR",
            Self::Depth => "Scene depth",
            Self::BloomX => "Bloom · horizontal",
            Self::BloomY => "Bloom · vertical",
            Self::Compose => "Compose",
        }
    }
    pub fn io(self) -> &'static str {
        match self {
            Self::Scene => {
                "Indexed surfaces into RGBA16Float\nCamera, material, skin palette and surface overlay bind groups."
            }
            Self::Depth => {
                "Scene depth attachment: Depth24Plus\nDisplay: (1 - device depth)^0.2. Clear depth is black."
            }
            Self::BloomX => {
                "Scene HDR into RGBA16Float\nFullscreen triangle · bright threshold + horizontal blur."
            }
            Self::BloomY => {
                "Horizontal bloom into RGBA16Float\nFullscreen triangle · vertical blur."
            }
            Self::Compose => {
                "Scene HDR + vertical bloom into RGBA8Unorm\nFullscreen triangle · final color composition."
            }
        }
    }
}

pub const CHANNELS: &[ModelDebugMode] = &{
    use ModelDebugMode::*;
    [
        Final,
        BaseColor,
        Normal,
        Mask,
        Specular,
        Emissive,
        Alpha,
        MaterialProperties,
        Uv0,
        Uv1,
        Uv2,
        Uv3,
        VertexColor,
        VertexColor1,
        MeshRole,
        ColorTableIndex,
        MultiMap,
        TileProperties,
        SheenProperties,
        SphereProperties,
        TileMatrix,
        TileNormalArray,
        TileOrbArray,
        DetailDiffuseArray,
        DetailNormalArray,
        SecondaryNormal,
        Flow0,
        Flow1,
        UnsupportedInputs,
        ViewDirection,
        LitSpecular,
    ]
};

struct Targets {
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    display: wgpu::TextureView,
    color_id: TextureId,
    display_id: TextureId,
}

#[derive(Clone, Copy, PartialEq)]
struct Camera {
    yaw: f32,
    pitch: f32,
    distance: f32,
    pan: [f32; 2],
}
impl Default for Camera {
    fn default() -> Self {
        Self {
            yaw: 0.3,
            pitch: 0.1,
            distance: 3.,
            pan: [0.; 2],
        }
    }
}

pub struct Viewport {
    state: RenderState,
    pub context: ModelRenderContext,
    pub instance: Option<ModelInstance>,
    targets: Option<Targets>,
    pipeline: wgpu::RenderPipeline,
    probe_pipeline: wgpu::RenderPipeline,
    settings: wgpu::Buffer,
    frame: u64,
    probe_label: String,
    readback: Option<mpsc::Receiver<Result<String, wgpu::BufferAsyncError>>>,
    camera: Camera,
    pub output: Output,
    pub options: ModelRenderOptions,
    solo_lod: Option<u8>,
    pub exposure: f32,
    last: Option<(Camera, ModelRenderOptions)>,
    displayed: Option<(Output, f32)>,
    pub bones: bool,
}

impl Viewport {
    pub fn new(state: RenderState) -> Self {
        let device = &state.device;
        let mut context = ModelRenderContext::new(device.clone(), state.queue.clone(), FORMAT);
        context.capture_surface_draws(true);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Inspector attachment display"),
            source: wgpu::ShaderSource::Wgsl(include_str!("attachment.wgsl").into()),
        });
        let pipeline = |entry, format: wgpu::TextureFormat| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let probe_pipeline = pipeline("probe", wgpu::TextureFormat::Rgba32Float);
        let pipeline = pipeline("fs", FORMAT);
        let settings = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Attachment display settings"),
            size: 16,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            state,
            context,
            instance: None,
            targets: None,
            pipeline,
            probe_pipeline,
            settings,
            frame: 0,
            readback: None,
            probe_label: String::new(),
            camera: Camera::default(),
            output: Output::Compose,
            options: ModelRenderOptions::default(),
            solo_lod: None,
            exposure: 0.,
            last: None,
            displayed: None,
            bones: false,
        }
    }

    pub fn set_model(&mut self, model: &Model, solo: Option<usize>) {
        self.probe_label.clear();
        self.readback = None;
        let mut options = PreparedModelOptions::default()
            .with_component_preview_layout(false)
            .with_enabled_attribute_mask(u32::MAX);
        self.solo_lod = solo.map(|index| model.data.meshes[index].lod.level);
        if let Some(index) = solo {
            options = options.with_hidden_mesh_indices(
                (0..model.data.meshes.len())
                    .filter(|&i| i != index)
                    .collect(),
            );
        }
        self.instance = Some(self.context.create_model_with_skeleton(
            &model.data,
            options,
            model.skeleton.as_ref().map(|s| &s.data),
        ));
        self.last = None;
    }
    pub fn reset_camera(&mut self) {
        self.context.reset_temporal_history();
        self.camera = Camera::default();
    }

    pub fn skin(&mut self, pose: Option<&PapPose>) {
        if let Some(instance) = &mut self.instance {
            let joints = instance
                .joint_names()
                .iter()
                .map(|name| {
                    pose.and_then(|p| p.bone_skin_matrix(name.as_bytes()))
                        .unwrap_or(Mat4::IDENTITY)
                        .to_cols_array()
                })
                .collect::<Vec<_>>();
            instance.update_joint_matrices(&self.context, &joints);
            self.last = None;
        }
    }

    fn release_targets(&mut self) {
        if let Some(old) = self.targets.take() {
            let mut r = self.state.renderer.write();
            r.free_texture(&old.color_id);
            r.free_texture(&old.display_id);
        }
    }
    fn resize(&mut self, size: [u32; 2]) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        self.release_targets();
        let device = &self.state.device;
        let view = |label, format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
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
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let color = view("Composed frame", FORMAT);
        let display = view("Attachment visualization", FORMAT);
        let depth = view("Scene depth", wgpu::TextureFormat::Depth24Plus);
        let mut r = self.state.renderer.write();
        let color_id = r.register_native_texture(device, &color, wgpu::FilterMode::Linear);
        let display_id = r.register_native_texture(device, &display, wgpu::FilterMode::Linear);
        self.targets = Some(Targets {
            size,
            color,
            depth,
            display,
            color_id,
            display_id,
        });
        self.last = None;
    }
    fn render(&mut self, size: [u32; 2]) -> TextureId {
        self.resize(size);
        let t = self.targets.as_ref().unwrap();
        let mut options = self.options;
        options.lod_override = self.solo_lod.or(options.lod_override);
        let key = (self.camera, options);
        if self.last != Some(key) {
            let c = self.camera;
            self.context.render_scene(
                &[self.instance.as_ref().unwrap()],
                &t.color,
                &t.depth,
                size,
                c.yaw,
                c.pitch,
                c.distance,
                c.pan,
                options,
                None,
                &[],
                &[],
            );
            self.last = Some(key);
            self.displayed = None;
            self.frame += 1;
        }
        if self.output != Output::Compose && self.displayed != Some((self.output, self.exposure)) {
            let encoder = self.attachment_pass(t, &self.pipeline, &t.display, [0; 2]);
            self.state.queue.submit([encoder.finish()]);
            self.displayed = Some((self.output, self.exposure));
        }
        if self.output == Output::Compose {
            t.color_id
        } else {
            t.display_id
        }
    }

    fn attachment_pass(
        &self,
        t: &Targets,
        pipeline: &wgpu::RenderPipeline,
        target: &wgpu::TextureView,
        xy: [u32; 2],
    ) -> wgpu::CommandEncoder {
        let frame = self.context.frame_attachments().unwrap();
        let color = match self.output {
            Output::BloomX => frame.bloom_horizontal,
            Output::BloomY => frame.bloom_vertical,
            Output::Compose => &t.color,
            _ => frame.scene,
        };
        let device = &self.state.device;
        let params = [
            self.exposure,
            if self.output == Output::Depth { 1. } else { 0. },
            xy[0] as f32,
            xy[1] as f32,
        ];
        self.state
            .queue
            .write_buffer(&self.settings, 0, bytemuck::cast_slice(&params));
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Selected frame attachment"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&t.depth),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.settings.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Display selected attachment"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder
    }

    fn probe(&mut self, xy: [u32; 2], ctx: egui::Context) {
        let device = &self.state.device;
        let size = wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        };
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Raw attachment texel"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Pixel probe readback"),
            size: 16,
            mapped_at_creation: false,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        });
        let mut encoder = self.attachment_pass(
            self.targets.as_ref().unwrap(),
            &self.probe_pipeline,
            &tex.create_view(&Default::default()),
            xy,
        );
        encoder.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: Default::default(),
            },
            size,
        );
        self.state.queue.submit([encoder.finish()]);
        let (tx, rx) = mpsc::channel();
        self.readback = Some(rx);
        self.probe_label = "Reading texel…".into();
        let output = self.output;
        let frame = self.frame;
        let buffer = buf.clone();
        buf.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let value = result.map(|()| {
                let rgba: [f32; 4] =
                    bytemuck::pod_read_unaligned(&buffer.slice(..).get_mapped_range());
                buffer.unmap();
                let value = if output == Output::Depth {
                    format!("Z {:.7}", rgba[0])
                } else {
                    format!("RGBA {rgba:.4?}")
                };
                format!("{} #{frame} ({}, {})  {value}", output.name(), xy[0], xy[1])
            });
            let _ = tx.send(value);
            ctx.request_repaint();
        });
    }
    pub fn size(&self) -> [u32; 2] {
        self.targets.as_ref().map_or([0; 2], |t| t.size)
    }
    pub fn show(&mut self, ui: &mut Ui, model: &Model, pose: Option<&PapPose>, bone: usize) {
        if let Some(rx) = &self.readback {
            let _ = self.state.device.poll(wgpu::PollType::Poll);
            if let Ok(value) = rx.try_recv() {
                self.probe_label = value.unwrap_or_else(|e| format!("Readback: {e}"));
                self.readback = None;
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(16));
            }
        }
        let name = &model.asset.label;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Viewport");
            ui.label(self.output.name());
            ui.separator();
            ui.label(name.rsplit('/').next().unwrap_or(name))
                .on_hover_text(name);
            if !self.probe_label.is_empty() {
                ui.add(egui::Label::new(&self.probe_label).truncate())
                    .on_hover_text(&self.probe_label);
            }
        });
        let (rect, r) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            Sense::click_and_drag(),
        );
        let delta = r.drag_motion();
        if r.dragged_by(egui::PointerButton::Primary) {
            let [d_yaw, d_pitch] = crate::render::model::screen_orbit_delta(
                -delta.x * 0.009,
                delta.y * 0.009,
                self.camera.pitch,
                self.options.camera_roll,
            );
            self.camera.yaw += d_yaw;
            self.camera.pitch = (self.camera.pitch + d_pitch).clamp(-1.35, 1.35);
        } else if r.dragged_by(egui::PointerButton::Secondary)
            || r.dragged_by(egui::PointerButton::Middle)
        {
            let scale = self.camera.distance / rect.height().max(1.);
            self.camera.pan[0] -= delta.x * scale;
            self.camera.pan[1] += delta.y * scale;
        }
        if r.hovered() {
            let delta = ui.input(|i| i.smooth_scroll_delta.y);
            self.camera.distance = (self.camera.distance * (-delta * 0.003).exp()).clamp(1.15, 24.);
        }
        if r.double_clicked() {
            self.reset_camera();
        }
        let px = rect.size() * ui.ctx().pixels_per_point();
        let scale =
            (self.state.device.limits().max_texture_dimension_2d as f32 / px.max_elem()).min(1.);
        let size = [
            (px.x * scale).round().max(1.) as u32,
            (px.y * scale).round().max(1.) as u32,
        ];
        let previous = self.frame;
        let id = self.render(size);
        if self.frame != previous {
            ui.ctx().request_repaint();
        }
        if r.clicked()
            && !r.double_clicked()
            && let Some(p) = r.interact_pointer_pos()
        {
            let uv = (p - rect.min) / rect.size();
            self.probe(
                [
                    ((uv.x * size[0] as f32) as u32).min(size[0] - 1),
                    ((uv.y * size[1] as f32) as u32).min(size[1] - 1),
                ],
                ui.ctx().clone(),
            );
        }
        ui.painter().image(
            id,
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
        if self.bones
            && let Some(sk) = &model.skeleton
        {
            let proj = Mat4::from_cols_array_2d(
                &self.context.frame_attachments().unwrap().view_projection,
            );
            draw_skeleton(ui, rect, sk, pose, bone, proj);
        }
    }
}

impl Drop for Viewport {
    fn drop(&mut self) {
        self.release_targets();
    }
}

fn draw_skeleton(
    ui: &Ui,
    rect: Rect,
    sk: &Skeleton,
    pose: Option<&PapPose>,
    selected: usize,
    proj: Mat4,
) {
    let p = ui.painter_at(rect);
    let points: Vec<_> = sk
        .data
        .bone_names
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let world = pose
                .and_then(|p| p.bone_world(name.as_bytes()))
                .unwrap_or_else(|| Mat4::from_cols_array(&sk.rest_world[i]));
            let h = proj * world.transform_point3(Vec3::ZERO).extend(1.);
            (h.w > 0. && (0.0..=h.w).contains(&h.z)).then(|| {
                rect.center() + vec2(h.x * rect.width(), -h.y * rect.height()) / (2. * h.w)
            })
        })
        .collect();
    let color = Color32::from_rgb(127, 219, 206);
    for (i, &parent) in sk.data.parent_indices.iter().enumerate() {
        if let Some(a) = points[i] {
            if let Some(&Some(b)) = points.get(parent as usize) {
                p.line_segment([a, b], Stroke::new(1.0_f32, color));
            }
            p.circle_filled(a, 1.8, color);
        }
    }
    if let Some(&Some(a)) = points.get(selected) {
        p.circle_stroke(a, 5., Stroke::new(2.0_f32, Color32::GOLD));
        p.text(
            a + vec2(7., 0.),
            egui::Align2::LEFT_CENTER,
            &sk.data.bone_names[selected],
            egui::FontId::monospace(12.),
            Color32::GOLD,
        );
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
#[path = "../../examples/support/snapshot_pixels.rs"]
mod snapshot_pixels;

#[cfg(all(test, feature = "gpu-tests"))]
#[test]
fn retail_inspector_camera_compose_and_depth_frames() -> anyhow::Result<()> {
    use super::game::Game;
    use std::{path::Path, sync::Arc};
    crate::render::test_support::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
    let game = Arc::new(Game::open(Path::new(&std::env::var("XIV_GAME_DIR")?))?);
    let path = "chara/equipment/e0672/model/c0101e0672_top.mdl";
    let model = Model::load(game.clone(), game.named(path)?, 2, None)?;
    let mut config = eframe::egui_wgpu::WgpuConfiguration::default();
    super::configure_gpu(&mut config);
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let state = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        Default::default(),
    ))?;
    eprintln!("inspector adapter {:?}", state.adapter.get_info());
    let mut view = Viewport::new(state);
    view.set_model(&model, None);
    let mut frames = Vec::new();
    for (name, yaw, output) in [
        ("inspector-front", 0.3, Output::Compose),
        ("inspector-back", 3.2, Output::Compose),
        ("inspector-depth", 3.2, Output::Depth),
    ] {
        view.camera.yaw = yaw;
        view.output = output;
        view.render([512; 2]);
        let t = view.targets.as_ref().unwrap();
        let tex = if output == Output::Compose {
            &t.color
        } else {
            &t.display
        };
        let frame = snapshot_pixels::read_pixels(
            &view.state.device,
            &view.state.queue,
            tex.texture(),
            tex.texture().size(),
        )?;
        let bg = &frame[..4];
        assert!(
            frame
                .chunks_exact(4)
                .filter(|p| *p != bg && p[0] > 10)
                .count()
                > 1000
        );
        if let Ok(dir) = std::env::var("XIV_PARITY_FRAMES") {
            snapshot_pixels::save(&Path::new(&dir).join(format!("{name}.png")), 512, &frame)?;
        }
        frames.push(frame);
    }
    assert_eq!(view.frame, 2);
    for pair in frames.windows(2) {
        assert!(
            pair[0]
                .chunks_exact(4)
                .zip(pair[1].chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count()
                > 1000
        );
    }
    Ok(())
}
