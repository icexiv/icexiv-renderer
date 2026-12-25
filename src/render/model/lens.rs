use super::*;
use glam::{Mat4, Vec3};

fn halton(mut i: u32, base: u32) -> f32 {
    let mut result = 0.;
    let mut scale = 1.;
    while i != 0 {
        scale /= base as f32;
        result += (i % base) as f32 * scale;
        i /= base;
    }
    result
}

/// One key for main-view color, motion, ambient occlusion and exposure. Mirrors render
/// through an immutable context, never through the main-view advance call.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct HistoryKey {
    requested: QualityTier,
    effective: QualityTier,
    mode: OutputColorMode,
    exposure: bool,
    taa: bool,
    camera_only: bool,
    temporal_ao: bool,
    ao: AoMode,
    models: u64,
    cut: bool,
}
impl HistoryKey {
    pub(super) fn main(
        o: ModelRenderOptions,
        requested: QualityTier,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
    ) -> Self {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        if o.taa_enabled || o.auto_exposure || o.temporal_ao() {
            o.lod_override.hash(&mut hash);
            lods.hash(&mut hash);
            for m in instances {
                m.joint_buffer.hash(&mut hash);
                m.asset.vertex_buffer.hash(&mut hash);
                for material in &m.asset.material_bind_groups {
                    material.group.hash(&mut hash);
                }
                m.surfaces_visible.hash(&mut hash);
                m.optics.visor_enabled.hash(&mut hash);
                let flags = m.optics.pack().flags;
                (flags[1] >> 8, flags[2] >> 16).hash(&mut hash);
            }
        }
        Self {
            requested,
            effective: o.quality_tier,
            mode: o.output_color_mode,
            exposure: o.auto_exposure,
            taa: o.taa_enabled,
            camera_only: o.taa_camera_only,
            temporal_ao: o.temporal_ao(),
            ao: o.ao_mode,
            models: hash.finish(),
            cut: o.history_cut,
        }
    }
}

#[derive(Default)]
pub(super) struct TemporalSequence {
    key: Option<HistoryKey>,
    /// Shared validity of the previous stable view, including exposure-only frames.
    history_valid: bool,
    last_up: Vec3,
    last: Option<(Mat4, [u32; 2], Vec3, Vec3, f32)>,
    samples: u32,
}

impl TemporalSequence {
    pub(super) fn samples(&self) -> u32 {
        self.samples
    }

    pub(super) fn advance(
        &mut self,
        camera: &mut CameraUniform,
        size: [u32; 2],
        distance: f32,
        mut key: HistoryKey,
    ) -> Option<(Mat4, f32)> {
        if !key.taa && !key.exposure && !key.temporal_ao {
            *self = Self::default();
            return None;
        }
        let cut = std::mem::take(&mut key.cut);
        if cut || self.key != Some(key) {
            self.key = Some(key);
            self.last = None;
        }
        let eye = Vec3::from_slice(&camera.camera_position);
        let dir = Vec3::from_slice(&camera.view_dir);
        let up = Vec3::from_slice(&camera.view_up);
        let previous = self
            .last
            .filter(|(_, prev_size, last_eye, last_dir, last_distance)| {
                *prev_size == size
                    && self.last_up.dot(up) > 0.9
                    && dir.dot(*last_dir) > 0.9
                    && eye.distance(*last_eye) < 0.35 * distance
                    && (0.75..1.33).contains(&(distance / last_distance))
            });
        self.last_up = up;
        self.history_valid = previous.is_some();
        if !self.history_valid {
            self.samples = 0;
        }
        let stable_vp = Mat4::from_cols_array_2d(&camera.view_proj);
        self.last = Some((stable_vp, size, eye, dir, distance));
        if !key.taa {
            if key.temporal_ao {
                self.samples = self.samples.wrapping_add(1);
                return previous.map(|(vp, ..)| (vp, 0.875));
            }
            return None;
        }
        let i = self.samples % 16 + 1;
        let offset = Vec3::new(
            (halton(i, 2) - 0.5) * 2. / size[0].max(1) as f32,
            (halton(i, 3) - 0.5) * 2. / size[1].max(1) as f32,
            0.,
        );
        // History lives on the stable pixel grid. Only rasterization moves with
        // the jitter; a stationary scene accumulates distinct subpixel samples.
        let vp = Mat4::from_translation(offset) * stable_vp;
        camera.view_proj = vp.to_cols_array_2d();
        camera.inverse_view_proj = vp.inverse().to_cols_array_2d();
        let weight = 1. - 1. / (1 + self.samples.min(9)) as f32;
        self.samples = self.samples.wrapping_add(1);
        previous.map(|(vp, ..)| (vp, weight))
    }
}

/// Both sides of the focus band are linear in reciprocal camera-axis depth.
/// Packing the slopes here avoids a division and branch per gather tap.
fn coc_coefficients(lens: DepthOfField, orbit_distance: f32) -> [f32; 4] {
    let focus = if lens.focus_distance == 0. {
        orbit_distance
    } else {
        lens.focus_distance
    };
    let near = (focus - lens.focus_range).max(0.);
    let far = focus + lens.focus_range;
    [
        lens.near_radius,
        -near * lens.near_radius,
        lens.far_radius,
        -far * lens.far_radius,
    ]
}

#[repr(C)]
#[derive(bytemuck::Pod, bytemuck::Zeroable, Copy, Clone)]
struct Uniform {
    inv_vp: [[f32; 4]; 4],
    previous_vp: [[f32; 4]; 4],
    focus: [f32; 4],
    weight: [f32; 4],
}

pub(super) struct LensPass {
    multi: bool,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    temporal: Option<SurfacePipeline>,
    dof: Option<SurfacePipeline>,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    history: Option<(wgpu::Texture, wgpu::TextureView)>,
}

impl LensPass {
    pub(super) fn release_history(&mut self) {
        self.history = None;
    }
    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(super) fn has_history(&self) -> bool {
        self.history.is_some()
    }
    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(super) fn pipeline_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        if let Some(p) = &self.temporal {
            ids.push(format!("lens_taa:{:?}", p.gpu));
        }
        if let Some(p) = &self.dof {
            ids.push(format!("lens_dof:{:?}", p.gpu));
        }
        ids
    }
    pub(super) fn new(device: &wgpu::Device, samples: u32) -> Self {
        let multi = samples > 1;
        let entries = entries(multi);
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("HDR lens"),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("HDR lens"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let code = shaders::lens(multi);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("HDR lens"),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("HDR lens parameters"),
            size: std::mem::size_of::<Uniform>() as _,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            multi,
            shader,
            pipeline_layout,
            temporal: None,
            dof: None,
            layout,
            uniform,
            history: None,
        }
    }
    pub(super) fn prepare_pipelines(
        &mut self,
        device: &wgpu::Device,
        taa_enabled: bool,
        dof_enabled: bool,
    ) {
        if taa_enabled && self.temporal.is_none() {
            self.temporal = Some(create_post_pipeline(
                device,
                &self.shader,
                &self.pipeline_layout,
                "temporal_fs",
                "temporal_fs",
                POST_FORMAT,
            ));
        }
        if dof_enabled && self.dof.is_none() {
            self.dof = Some(create_post_pipeline(
                device,
                &self.shader,
                &self.pipeline_layout,
                "dof_fs",
                "dof_fs",
                POST_FORMAT,
            ));
        }
    }
    pub(super) fn prepare_history(&mut self, device: &wgpu::Device, post: &PostProcessState) {
        if self
            .history
            .as_ref()
            .is_none_or(|(t, _)| t.size() != post.scene_texture.size())
        {
            let t = create_post_texture(
                device,
                "temporal history",
                post.width,
                post.height,
                wgpu::TextureUsages::COPY_DST,
            );
            let view = t.create_view(&Default::default());
            self.history = Some((t, view));
        }
    }
    pub(super) fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut FrameEncoder,
        target: &FrameTarget,
        sampler: &wgpu::Sampler,
        stable_inverse_vp: [[f32; 4]; 4],
        previous: Option<(Mat4, f32)>,
        motion: Option<&motion::MotionPass>,
        options: ModelRenderOptions,
        orbit_distance: f32,
    ) {
        let post = target.post;
        let lens = options.depth_of_field.unwrap_or_default();

        let (prev, weight) = previous.unwrap_or((Mat4::IDENTITY, 0.));
        let motion = motion.filter(|m| m.previous.is_some());
        // For perspective depth z=A+B/viewZ recover A,B from the stable VP rows.
        let z = prev.row(2);
        let w = prev.row(3);
        let a = z.truncate().dot(w.truncate());
        let b = z.w - a * w.w;
        queue.write_buffer(
            &self.uniform,
            0,
            bytemuck::bytes_of(&Uniform {
                inv_vp: stable_inverse_vp,
                previous_vp: prev.to_cols_array_2d(),
                focus: coc_coefficients(lens, orbit_distance),
                weight: [weight, f32::from(motion.is_some()), a, b],
            }),
        );
        use wgpu::BindingResource as R;
        let passes = [
            options
                .taa_enabled
                .then(|| (self.temporal.as_ref().expect("temporal pipeline prepared"), true)),
            options
                .depth_of_field
                .map(|_| (self.dof.as_ref().expect("dof pipeline prepared"), false)),
        ];
        let count = passes.iter().flatten().count();
        for (i, (pipeline, temporal)) in passes.into_iter().flatten().enumerate() {
            let (source, destination) = target.lens_pair(encoder, i, count);
            let mut resources = vec![
                R::TextureView(source),
                R::TextureView(target.depth),
                R::TextureView(self.history.as_ref().map_or(source, |(_, v)| v)),
                R::Sampler(sampler),
                self.uniform.as_entire_binding(),
            ];
            if !self.multi {
                resources.extend([
                    R::TextureView(motion.map_or(source, |m| &m.velocity)),
                    R::TextureView(motion.map_or(source, |m| &m.expected)),
                    R::TextureView(
                        motion
                            .and_then(|m| m.previous.as_ref())
                            .unwrap_or(target.depth),
                    ),
                    R::TextureView(motion.map_or(target.depth, |m| &m.depth)),
                ]);
            }
            let bindings = encoder.cache.bind(
                device,
                &wgpu::BindGroupDescriptor {
                    label: Some("HDR lens"),
                    layout: &self.layout,
                    entries: &resources
                        .into_iter()
                        .enumerate()
                        .map(|(i, resource)| wgpu::BindGroupEntry {
                            binding: i as u32,
                            resource,
                        })
                        .collect::<Vec<_>>(),
                },
            );
            {
                let mut pass = target.post_process_write(
                    encoder,
                    if temporal {
                        "temporal resolve"
                    } else {
                        "depth of field"
                    },
                    destination,
                    wgpu::Color::BLACK,
                );
                pass.set_pipeline(&pipeline.gpu);
                pass.set_bind_group(0, &bindings, &[]);
                pass.draw(0..3, 0..1);
            }
            if temporal {
                encoder.stats.temporal_copy_bytes =
                    u64::from(post.width) * u64::from(post.height) * 8;
                encoder.raw.copy_texture_to_texture(
                    destination.texture().as_image_copy(),
                    self.history.as_ref().unwrap().0.as_image_copy(),
                    post.scene_texture.size(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_coc_preserves_the_focus_band_and_separates_near_far() {
        let lens = DepthOfField {
            focus_distance: 0.,
            focus_range: 1.,
            near_radius: 8.,
            far_radius: 16.,
        };
        let [n, ns, f, fs] = coc_coefficients(lens, 5.);
        let radius = |z: f32| (n + ns / z).min(0.) + (f + fs / z).max(0.);
        assert_eq!(radius(2.), -8.);
        for z in [4., 5., 6.] {
            assert_eq!(radius(z), 0.);
        }
        assert_eq!(radius(12.), 8.);
    }

    #[test]
    fn exposure_only_tracks_cuts_without_jitter() {
        let mut history = TemporalSequence::default();
        let options = ModelRenderOptions {
            auto_exposure: true,
            ..Default::default()
        };
        let camera = camera_uniform([0.; 3], 1., [64, 64], 0., 0., 2., [0.; 2], options);
        for (cut, valid) in [(false, false), (false, true), (true, false), (false, true)] {
            let mut c = camera;
            let key = HistoryKey::main(
                ModelRenderOptions {
                    history_cut: cut,
                    ..options
                },
                QualityTier::Auto,
                &[],
                &[],
            );
            assert!(history.advance(&mut c, [64, 64], 2., key).is_none());
            assert_eq!(c.view_proj, camera.view_proj);
            assert_eq!(history.history_valid, valid);
        }
    }

    #[test]
    fn history_invalidates_on_preset_output_model_and_host_cuts() {
        let mut history = TemporalSequence::default();
        let options = ModelRenderOptions {
            taa_enabled: true,
            ..Default::default()
        };
        let key = HistoryKey::main(options, QualityTier::Auto, &[], &[]);
        let mut advance = |key| {
            let mut c = camera_uniform([0.; 3], 1., [64, 64], 0., 0., 2., [0.; 2], options);
            history.advance(&mut c, [64, 64], 2., key).is_some()
        };
        assert!(!advance(key));
        for changed in [
            HistoryKey {
                requested: QualityTier::Low,
                ..key
            },
            HistoryKey {
                effective: QualityTier::Medium,
                ..key
            },
            HistoryKey {
                mode: OutputColorMode::GameSqrtUnorm,
                ..key
            },
            HistoryKey {
                exposure: true,
                ..key
            },
            HistoryKey {
                models: key.models.wrapping_add(1),
                ..key
            },
        ] {
            assert!(advance(key));
            assert!(!advance(changed));
            assert!(advance(changed));
            assert!(!advance(key));
        }
        assert!(!advance(HistoryKey { cut: true, ..key }));
        assert!(advance(key));
    }

    #[test]
    fn jitter_history_and_cuts() {
        let mut state = TemporalSequence::default();
        let camera =
            |size, yaw| camera_uniform([0.; 3], 1., size, yaw, 0., 2., [0.; 2], Default::default());
        let mut frame = |size, yaw, on| {
            let mut c = camera(size, yaw);
            let history = state.advance(
                &mut c,
                size,
                2.,
                HistoryKey::main(
                    ModelRenderOptions {
                        taa_enabled: on,
                        ..Default::default()
                    },
                    QualityTier::Auto,
                    &[],
                    &[],
                ),
            );
            (history, c.view_proj)
        };
        let (first, vp) = frame([100, 100], 0., true);
        assert!(first.is_none());
        assert_eq!(halton(1, 2), 0.5);
        assert_eq!(halton(2, 2), 0.25);
        assert!((halton(2, 3) - 2. / 3.).abs() < 1e-6);
        let (next, next_vp) = frame([100, 100], 0.01, true);
        assert_eq!(
            next,
            Some((
                Mat4::from_cols_array_2d(&camera([100, 100], 0.).view_proj),
                0.5
            ))
        );
        assert_ne!(next_vp, vp);
        assert!(frame([100, 80], 0., true).0.is_none());
        assert!(frame([100, 80], 2., true).0.is_none());
        let (_, disabled_vp) = frame([100, 100], 0., false);
        assert_eq!(disabled_vp, camera([100, 100], 0.).view_proj);
        assert_eq!(frame([100, 100], 0., true), (None, vp));
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    #[test]
    #[ignore = "requires native GPU and XIV_ALLOW_GPU_TESTS=1"]
    fn lens_switches_resize_and_lut_at_webgpu_limits() -> anyhow::Result<()> {
        use crate::render::test_support as gpu;
        gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
        let adapter =
            pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
        let mut limits = ModelRenderContext::required_limits(adapter.limits());
        limits.max_sampled_textures_per_shader_stage = 16;
        limits.max_samplers_per_shader_stage = 16;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                ..Default::default()
            }))?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        for samples in [1, 4] {
            let mut ctx =
                ModelRenderContext::new_with_msaa(device.clone(), queue.clone(), format, samples);
            for size in [[67, 51], [1, 1], [99, 76]] {
                let [w, h] = size;
                let target = gpu::create_target_texture(&device, w, h, format);
                let view = target.create_view(&Default::default());
                let depth = gpu::create_depth_texture(&device, w, h, samples)
                    .create_view(&Default::default());
                // A 2³ identity cube must interpolate the actual studio clear
                // color, including the half-texel offsets on all three axes.
                let identity = (0u8..8)
                    .map(|i| [i & 1, (i >> 1) & 1, (i >> 2) & 1].map(|bit| 255 * bit))
                    .collect();
                ctx.set_color_lut(Some(Arc::new(ColorLut::new(2, identity)?)));
                let mut original: Option<Vec<u8>> = None;
                for strength in [0., 1.] {
                    ctx.render_scene(
                        &[],
                        &view,
                        &depth,
                        size,
                        0.,
                        0.,
                        2.,
                        [0.; 2],
                        ModelRenderOptions {
                            color_grade_strength: strength,
                            ..Default::default()
                        },
                        None,
                        &[],
                        &[],
                    );
                    let rgba = gpu::read_texture_rgba(&ctx, &target, w, h)?;
                    if let Some(ref previous) = original {
                        // The hardware filters an RGB8 lattice in linear space.
                        // At studio-clear luminance a single linear code value
                        // can span several sRGB output codes.
                        let linear = crate::color::srgb_to_linear;
                        assert!(
                            rgba.chunks_exact(4)
                                .zip(previous.chunks_exact(4))
                                .all(|(a, b)| {
                                    a[3] == b[3]
                                        && (0..3).all(|c| {
                                            (linear(a[c]) - linear(b[c])).abs() <= 1. / 255.
                                        })
                                }),
                            "identity cube at {size:?}, {samples}x MSAA"
                        );
                    }
                    original = Some(rgba);
                }
                ctx.set_color_lut(Some(Arc::new(ColorLut::new(2, vec![[0, 255, 0]; 8])?)));
                for mask in 0..8 {
                    let options = ModelRenderOptions {
                        color_grade_strength: if mask & 1 == 1 { 1. } else { 0. },
                        depth_of_field: (mask & 2 != 0).then(DepthOfField::default),
                        taa_enabled: mask & 4 != 0,
                        ..Default::default()
                    };
                    ctx.render_scene(
                        &[],
                        &view,
                        &depth,
                        size,
                        0.,
                        0.,
                        2.,
                        [0.; 2],
                        options,
                        None,
                        &[],
                        &[],
                    );
                    let rgba = gpu::read_texture_rgba(&ctx, &target, w, h)?;
                    assert_eq!(rgba[..4] == [0, 255, 0, 255], mask & 1 != 0);
                }
            }
        }
        Ok(())
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    #[test]
    #[ignore = "requires native GPU and XIV_ALLOW_GPU_TESTS=1"]
    fn outline_writes_depth_for_dof_and_taa() -> anyhow::Result<()> {
        use crate::assets::ModelBounds;
        use crate::render::test_support as gpu;
        gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
        let adapter =
            pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: ModelRenderContext::required_limits(adapter.limits()),
                ..Default::default()
            }))?;

        // Unit cube with smooth outward vertex normals so the back-face outline
        // forms a continuous red border around the in-focus silhouette.
        let corners = [
            [-0.5f32, -0.5, -0.5],
            [0.5, -0.5, -0.5],
            [0.5, 0.5, -0.5],
            [-0.5, 0.5, -0.5],
            [-0.5, -0.5, 0.5],
            [0.5, -0.5, 0.5],
            [0.5, 0.5, 0.5],
            [-0.5, 0.5, 0.5],
        ];
        let mut mesh = super::super::tests::test_mesh("normal", 0.);
        let template = mesh.vertices[0].clone();
        mesh.vertices = corners
            .iter()
            .map(|&p| {
                let mut v = template.clone();
                v.position = p;
                v.normal = Vec3::from(p).normalize().to_array();
                v.uv0 = [0.5, 0.5];
                v
            })
            .collect();
        mesh.indices = vec![
            4, 5, 6, 4, 6, 7, // +Z
            1, 0, 3, 1, 3, 2, // -Z
            5, 1, 2, 5, 2, 6, // +X
            0, 4, 7, 0, 7, 3, // -X
            7, 6, 2, 7, 2, 3, // +Y
            0, 1, 5, 0, 5, 4, // -Y
        ];
        let mut material = fallback_material();
        material.toon_bands = 3;
        material.toon_reflection_scale = 0.0;
        material.outline_width = 0.08;
        material.outline_color = [1.0, 0.0, 0.0, 1.0];
        material.diffuse_color = [0.0, 0.0, 1.0];
        material.shader_package_name = Some("character.shpk".into());
        let model = crate::render::ModelData {
            bounds: ModelBounds {
                min: [-0.5; 3],
                max: [0.5; 3],
                center: [0.; 3],
                radius: 0.866,
            },
            materials: vec![material],
            textures: vec![],
            meshes: vec![mesh],
        };

        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let size = [128u32, 128];
        for samples in [1, 4] {
            let mut ctx =
                ModelRenderContext::new_with_msaa(device.clone(), queue.clone(), format, samples);
            let instance = ctx.create_model_with_skeleton(&model, Default::default(), None);
            let target = gpu::create_target_texture(&device, size[0], size[1], format);
            let view = target.create_view(&Default::default());
            let depth = gpu::create_depth_texture(&device, size[0], size[1], samples)
                .create_view(&Default::default());

            let base_opts = ModelRenderOptions {
                bloom: false,
                background_color: Some([0., 0., 0., 1.]),
                ..Default::default()
            };
            ctx.render_scene(
                &[&instance],
                &view,
                &depth,
                size,
                0.4,
                0.3,
                2.5,
                [0.; 2],
                base_opts,
                None,
                &[],
                &[],
            );
            let baseline = gpu::read_texture_rgba(&ctx, &target, size[0], size[1])?;
            let is_red_outline = |px: &[u8]| px[0] > 180 && px[1] < 60 && px[2] < 60;
            let outline_pixels: Vec<usize> = baseline
                .chunks_exact(4)
                .enumerate()
                .filter(|(_, px)| is_red_outline(px))
                .map(|(idx, _)| idx)
                .collect();
            assert!(
                outline_pixels.len() > 80,
                "expected visible red outline pixels at {samples}x MSAA, got {}",
                outline_pixels.len()
            );

            // Focus tightly on the cube with strong far-plane blur. Because the
            // outline writes depth, its rim pixels stay in focus rather than
            // sampling the far plane (z = 1) and smearing into the background.
            let dof = DepthOfField {
                focus_distance: 0.0,
                focus_range: 1.5,
                near_radius: 0.0,
                far_radius: 16.0,
            };
            let dof_opts = ModelRenderOptions {
                depth_of_field: Some(dof),
                ..base_opts
            };
            ctx.render_scene(
                &[&instance],
                &view,
                &depth,
                size,
                0.4,
                0.3,
                2.5,
                [0.; 2],
                dof_opts,
                None,
                &[],
                &[],
            );
            let with_dof = gpu::read_texture_rgba(&ctx, &target, size[0], size[1])?;
            let preserved = outline_pixels
                .iter()
                .filter(|&&idx| is_red_outline(&with_dof[idx * 4..idx * 4 + 4]))
                .count();
            assert!(
                preserved * 100 >= outline_pixels.len() * 90,
                "outline pixels lost under in-focus DOF at {samples}x MSAA: {preserved}/{}",
                outline_pixels.len()
            );

            // Combine Outline + TAA + DOF + LUT across two frames.
            let identity = (0u8..8)
                .map(|i| [i & 1, (i >> 1) & 1, (i >> 2) & 1].map(|bit| 255 * bit))
                .collect();
            ctx.set_color_lut(Some(Arc::new(ColorLut::new(2, identity)?)));
            let combined_opts = ModelRenderOptions {
                taa_enabled: true,
                depth_of_field: Some(dof),
                color_grade_strength: 1.0,
                ..base_opts
            };
            for _ in 0..2 {
                ctx.render_scene(
                    &[&instance],
                    &view,
                    &depth,
                    size,
                    0.4,
                    0.3,
                    2.5,
                    [0.; 2],
                    combined_opts,
                    None,
                    &[],
                    &[],
                );
            }
            let with_all = gpu::read_texture_rgba(&ctx, &target, size[0], size[1])?;
            let preserved_all = outline_pixels
                .iter()
                .filter(|&&idx| {
                    let px = &with_all[idx * 4..idx * 4 + 4];
                    px[0] > 140 && px[1] < 80 && px[2] < 80
                })
                .count();
            assert!(
                preserved_all * 100 >= outline_pixels.len() * 75,
                "outline pixels degraded under TAA+DOF+LUT at {samples}x MSAA: {preserved_all}/{}",
                outline_pixels.len()
            );
        }
        Ok(())
    }
}

pub(super) fn entries(multi: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
    use wgpu::{BindingType as B, TextureSampleType as T};
    let texture = |sample_type, multisampled| B::Texture {
        sample_type,
        multisampled,
        view_dimension: wgpu::TextureViewDimension::D2,
    };
    let mut types = vec![
        texture(T::Float { filterable: true }, false),
        texture(T::Depth, multi),
        texture(T::Float { filterable: true }, false),
        B::Sampler(wgpu::SamplerBindingType::Filtering),
        B::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
    ];
    if !multi {
        types.extend([
            texture(T::Float { filterable: true }, false),
            texture(T::Float { filterable: true }, false),
            texture(T::Depth, false),
            texture(T::Depth, false),
        ]);
    }
    types
        .into_iter()
        .enumerate()
        .map(|(i, ty)| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        })
        .collect()
}
