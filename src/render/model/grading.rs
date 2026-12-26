use super::*;
use crate::scene::world_environment::{
    WeatherColorFilter, WeatherLighting, WeatherToneMap,
    color_filter::{COLOR_FILTER_LUT_WIDTH, TONE_MAP_LUT_WIDTH},
};
use glam::Vec3;
use std::sync::Arc;

/// RGB cube with red varying fastest, then green, then blue. Legacy grades
/// display-linear values, GameSqrtUnorm grades the ToneAdjust signal.
#[derive(Debug)]
pub struct ColorLut(Lattice);

#[derive(Debug)]
enum Lattice {
    Pixels { side: u32, rgb: Vec<[u8; 3]> },
    Volume(wgpu::TextureView),
}

impl ColorLut {
    pub fn new(side: u32, rgb: Vec<[u8; 3]>) -> anyhow::Result<Self> {
        anyhow::ensure!(
            (2..=64).contains(&side) && rgb.len() == side.pow(3) as usize,
            "expected a 2..64 cubical RGB lattice"
        );
        Ok(Self(Lattice::Pixels { side, rgb }))
    }

    pub(crate) fn volume(view: wgpu::TextureView) -> anyhow::Result<Self> {
        let tex = view.texture();
        anyhow::ensure!(
            tex.width() >= 2
                && tex.width() == tex.height()
                && tex.width() == tex.depth_or_array_layers(),
            "expected a cubic Volume TEX color lattice"
        );
        Ok(Self(Lattice::Volume(view)))
    }

    fn weather(gain: Vec3, saturation: f32, gamma: f32) -> Self {
        const N: u32 = 32;
        let rgb = (0..N.pow(3))
            .map(|i| {
                let c = Vec3::new((i % N) as f32, (i / N % N) as f32, (i / (N * N)) as f32)
                    / (N - 1) as f32;
                let luma = c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
                let graded = (Vec3::splat(luma).lerp(c, saturation) * gain)
                    .clamp(Vec3::ZERO, Vec3::ONE)
                    .powf(gamma);
                graded.to_array().map(|v| (v * 255.).round() as u8)
            })
            .collect();
        Self(Lattice::Pixels { side: N, rgb })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct ColorFilterUniform {
    c_filter: [[f32; 4]; 3],
    c_filter_dark: [[f32; 4]; 3],
    lut_param: [f32; 4],
    dark_param: [f32; 4],
}

/// Persistent grading render pipelines and layouts kept in `PipelineCache`
/// across `park()` / `resume()` so transient LUT textures can be released with
/// zero shader/pipeline recompilation.
#[derive(Default)]
pub(super) struct GradePipelines {
    lut3d_layout: Option<wgpu::BindGroupLayout>,
    lut3d_pipelines: HashMap<wgpu::TextureFormat, SurfacePipeline>,
    color_filter_layout: Option<wgpu::BindGroupLayout>,
    color_filter_pipelines: HashMap<wgpu::TextureFormat, SurfacePipeline>,
}

impl GradePipelines {
    pub(super) fn ensure_lut3d(
        &mut self,
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        post_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> &wgpu::BindGroupLayout {
        let layout = self.lut3d_layout.get_or_insert_with(|| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("3D color LUT"),
                entries: &entries(),
            })
        });
        self.lut3d_pipelines.entry(format).or_insert_with(|| {
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("graded compose"),
                bind_group_layouts: &[Some(post_layout), Some(layout)],
                immediate_size: 0,
            });
            create_post_pipeline(
                device,
                shader,
                &pipeline_layout,
                "graded compose",
                "graded_fs",
                format,
            )
        });
        layout
    }

    pub(super) fn ensure_color_filter(
        &mut self,
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        post_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> &wgpu::BindGroupLayout {
        let layout = self.color_filter_layout.get_or_insert_with(|| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ENVB ToneMapLut + ColorFilter"),
                entries: &color_filter_entries(),
            })
        });
        self.color_filter_pipelines
            .entry(format)
            .or_insert_with(|| {
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("color filter compose"),
                        bind_group_layouts: &[Some(post_layout), Some(layout)],
                        immediate_size: 0,
                    });
                create_post_pipeline(
                    device,
                    shader,
                    &pipeline_layout,
                    "color filter compose",
                    "color_filter_fs",
                    format,
                )
            });
        layout
    }

    pub(super) fn lut3d_pipeline(&self, format: wgpu::TextureFormat) -> Option<&wgpu::RenderPipeline> {
        self.lut3d_pipelines.get(&format).map(|p| &p.gpu)
    }

    pub(super) fn color_filter_pipeline(
        &self,
        format: wgpu::TextureFormat,
    ) -> Option<&wgpu::RenderPipeline> {
        self.color_filter_pipelines.get(&format).map(|p| &p.gpu)
    }

    pub(super) fn surface_pipeline(
        &self,
        mode: ActiveGradeMode,
        format: wgpu::TextureFormat,
    ) -> Option<&SurfacePipeline> {
        match mode {
            ActiveGradeMode::Lut3d => self.lut3d_pipelines.get(&format),
            ActiveGradeMode::ColorFilter => self.color_filter_pipelines.get(&format),
        }
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(super) fn pipeline_ids(&self) -> Vec<String> {
        let mut ids = Vec::new();
        for (fmt, p) in &self.lut3d_pipelines {
            ids.push(format!("grade_3d_{fmt:?}:{:?}", p.gpu));
        }
        for (fmt, p) in &self.color_filter_pipelines {
            ids.push(format!("grade_cf_{fmt:?}:{:?}", p.gpu));
        }
        ids.sort();
        ids
    }
}

#[derive(Clone)]
enum Lut3dSource {
    Host(Arc<ColorLut>),
    Weather(Vec3, f32, f32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ActiveGradeMode {
    Lut3d,
    ColorFilter,
}

#[derive(Clone)]
struct ColorFilterKey {
    tone_map: WeatherToneMap,
    adapted_override: Option<f32>,
    color_filter: WeatherColorFilter,
    strength: f32,
    host_lut: Option<Arc<ColorLut>>,
}

impl PartialEq for ColorFilterKey {
    fn eq(&self, other: &Self) -> bool {
        self.tone_map == other.tone_map
            && self.adapted_override == other.adapted_override
            && self.color_filter == other.color_filter
            && self.strength == other.strength
            && match (&self.host_lut, &other.host_lut) {
                (None, None) => true,
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                _ => false,
            }
    }
}

struct ColorFilterResources {
    tonemap_tex: wgpu::Texture,
    tonemap_view: wgpu::TextureView,
    curve_tex: wgpu::Texture,
    curve_view: wgpu::TextureView,
    uniform_buf: wgpu::Buffer,
    dummy_3d_view: wgpu::TextureView,
    host_3d_tex: Option<wgpu::Texture>,
    group: wgpu::BindGroup,
    key: Option<ColorFilterKey>,
}

/// Transient grading textures/buffers/bind groups owned by `RenderTargets` and
/// released to 0 B on `park()`.
pub(super) struct GradeTargets {
    mode: ActiveGradeMode,
    lut3d: Option<(Lut3dSource, wgpu::BindGroup, Option<wgpu::Texture>)>,
    color_filter: Option<ColorFilterResources>,
}

impl GradeTargets {
    pub(super) fn new() -> Self {
        Self {
            mode: ActiveGradeMode::Lut3d,
            lut3d: None,
            color_filter: None,
        }
    }

    pub(super) fn prepare_lut3d(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        host: Option<&Arc<ColorLut>>,
        weather: Option<WeatherLighting>,
    ) {
        self.mode = ActiveGradeMode::Lut3d;
        let generated;
        let (source, lut) = if let Some(host) = host {
            if matches!(&self.lut3d, Some((Lut3dSource::Host(last), _, _)) if Arc::ptr_eq(last, host))
            {
                return;
            }
            (Lut3dSource::Host(host.clone()), &**host)
        } else {
            let w = weather.expect("weather LUT source");
            let (gain, sat, gamma) = (w.grade_gain, w.grade_saturation, w.grade_gamma);
            if matches!(&self.lut3d, Some((Lut3dSource::Weather(a, b, c), _, _)) if (*a, *b, *c) == (gain, sat, gamma))
            {
                return;
            }
            generated = ColorLut::weather(gain, sat, gamma);
            (Lut3dSource::Weather(gain, sat, gamma), &generated)
        };
        let (n, rgb) = match &lut.0 {
            Lattice::Volume(view) => {
                self.lut3d = Some((source, bind_lut3d_view(device, layout, view), None));
                return;
            }
            Lattice::Pixels { side, rgb } => (*side, rgb),
        };
        if self
            .lut3d
            .as_ref()
            .and_then(|(_, _, t)| t.as_ref())
            .is_none_or(|t| t.width() != n)
        {
            let tex = create_lut3d_texture(device, n);
            let group = bind_lut3d_view(device, layout, &tex.create_view(&Default::default()));
            self.lut3d = Some((source.clone(), group, Some(tex)));
        }
        let (key, _, tex) = self.lut3d.as_mut().unwrap();
        *key = source;
        upload_lut3d_pixels(queue, tex.as_ref().unwrap(), n, rgb);
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_color_filter(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        tone_map: WeatherToneMap,
        adapted_override: Option<f32>,
        color_filter: WeatherColorFilter,
        strength: f32,
        host_lut: Option<&Arc<ColorLut>>,
    ) {
        self.mode = ActiveGradeMode::ColorFilter;
        let next_key = ColorFilterKey {
            tone_map,
            adapted_override,
            color_filter,
            strength,
            host_lut: host_lut.cloned(),
        };
        if self
            .color_filter
            .as_ref()
            .is_some_and(|cf| cf.key.as_ref() == Some(&next_key))
        {
            return;
        }

        let res = self.color_filter.get_or_insert_with(|| {
            let tonemap_tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ENVB Track 9 ToneMapLut 1024x1"),
                size: wgpu::Extent3d {
                    width: TONE_MAP_LUT_WIDTH as u32,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let tonemap_view = tonemap_tex.create_view(&Default::default());
            let curve_tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ENVB Track 10 ColorFilter 256x1"),
                size: wgpu::Extent3d {
                    width: COLOR_FILTER_LUT_WIDTH as u32,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let curve_view = curve_tex.create_view(&Default::default());
            let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ENVB ColorFilter uniform"),
                size: std::mem::size_of::<ColorFilterUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let dummy_3d = create_lut3d_texture(device, 1);
            queue.write_texture(
                dummy_3d.as_image_copy(),
                &[255u8, 255, 255, 255],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            let dummy_3d_view = dummy_3d.create_view(&Default::default());
            let group = bind_color_filter(
                device,
                layout,
                &dummy_3d_view,
                &tonemap_view,
                &curve_view,
                &uniform_buf,
            );
            ColorFilterResources {
                tonemap_tex,
                tonemap_view,
                curve_tex,
                curve_view,
                uniform_buf,
                dummy_3d_view,
                host_3d_tex: None,
                group,
                key: None,
            }
        });

        // Upload 1024x1 R16Float ToneMapLut.
        let lut_f32 = tone_map.build_lut(adapted_override);
        let lut_f16: Vec<u16> = lut_f32
            .iter()
            .map(|&v| half::f16::from_f32(v.clamp(0.0, 65504.0)).to_bits())
            .collect();
        queue.write_texture(
            res.tonemap_tex.as_image_copy(),
            bytemuck::cast_slice(&lut_f16),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((TONE_MAP_LUT_WIDTH * 2) as u32),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: TONE_MAP_LUT_WIDTH as u32,
                height: 1,
                depth_or_array_layers: 1,
            },
        );

        // Upload 256x1 Rgba8Unorm ColorFilter 1D curve.
        let curve_u8 = color_filter.build_curve_lut_u8();
        let curve_rgba: Vec<[u8; 4]> = curve_u8.iter().map(|&v| [v, v, v, 255]).collect();
        queue.write_texture(
            res.curve_tex.as_image_copy(),
            bytemuck::cast_slice(&curve_rgba),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some((COLOR_FILTER_LUT_WIDTH * 4) as u32),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: COLOR_FILTER_LUT_WIDTH as u32,
                height: 1,
                depth_or_array_layers: 1,
            },
        );

        // Upload cFilter, cFilterForDark, cLutParam, cDarkFilterParam.
        let uniform = ColorFilterUniform {
            c_filter: color_filter.main_matrix_rows(),
            c_filter_dark: color_filter.dark_matrix_rows(),
            lut_param: [
                255.0 / 256.0,
                0.5 / 256.0,
                if color_filter.is_identity() {
                    0.0
                } else {
                    strength.clamp(0.0, 1.0)
                },
                1.0 / tone_map.range.max(0.001),
            ],
            dark_param: [
                color_filter.dark_threshold,
                color_filter.dark_width,
                color_filter.dark_colorize_weight,
                f32::from(color_filter.dark_blend_active()),
            ],
        };
        queue.write_buffer(&res.uniform_buf, 0, bytemuck::bytes_of(&uniform));

        // Rebind @binding(0) only when host 3D LUT changed.
        let host_changed = match (
            res.key.as_ref().and_then(|k| k.host_lut.as_ref()),
            host_lut,
        ) {
            (None, None) => false,
            (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
            _ => true,
        };
        if host_changed {
            if let Some(host) = host_lut {
                match &host.0 {
                    Lattice::Volume(view) => {
                        res.host_3d_tex = None;
                        res.group = bind_color_filter(
                            device,
                            layout,
                            view,
                            &res.tonemap_view,
                            &res.curve_view,
                            &res.uniform_buf,
                        );
                    }
                    Lattice::Pixels { side, rgb } => {
                        let tex = create_lut3d_texture(device, *side);
                        upload_lut3d_pixels(queue, &tex, *side, rgb);
                        let view = tex.create_view(&Default::default());
                        res.group = bind_color_filter(
                            device,
                            layout,
                            &view,
                            &res.tonemap_view,
                            &res.curve_view,
                            &res.uniform_buf,
                        );
                        res.host_3d_tex = Some(tex);
                    }
                }
            } else {
                res.host_3d_tex = None;
                res.group = bind_color_filter(
                    device,
                    layout,
                    &res.dummy_3d_view,
                    &res.tonemap_view,
                    &res.curve_view,
                    &res.uniform_buf,
                );
            }
        }
        res.key = Some(next_key);
    }

    pub(super) fn mode(&self) -> ActiveGradeMode {
        self.mode
    }

    pub(super) fn bind(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipelines: &GradePipelines,
        format: wgpu::TextureFormat,
    ) {
        match self.mode {
            ActiveGradeMode::Lut3d => {
                pass.set_pipeline(pipelines.lut3d_pipeline(format).unwrap());
                pass.set_bind_group(1, &self.lut3d.as_ref().unwrap().1, &[]);
            }
            ActiveGradeMode::ColorFilter => {
                pass.set_pipeline(pipelines.color_filter_pipeline(format).unwrap());
                pass.set_bind_group(1, &self.color_filter.as_ref().unwrap().group, &[]);
            }
        }
    }
}

fn create_lut3d_texture(device: &wgpu::Device, side: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("color grading cube"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: side,
        },
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba8Unorm,
        mip_level_count: 1,
        sample_count: 1,
        view_formats: &[],
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    })
}

fn upload_lut3d_pixels(queue: &wgpu::Queue, tex: &wgpu::Texture, side: u32, rgb: &[[u8; 3]]) {
    let rgba: Vec<_> = rgb.iter().map(|&[r, g, b]| [r, g, b, 255]).collect();
    queue.write_texture(
        tex.as_image_copy(),
        bytemuck::cast_slice(&rgba),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(side * 4),
            rows_per_image: Some(side),
        },
        wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: side,
        },
    );
}

fn bind_lut3d_view(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("color grading cube"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(view),
        }],
    })
}

fn bind_color_filter(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    lut3d_view: &wgpu::TextureView,
    tonemap_view: &wgpu::TextureView,
    curve_view: &wgpu::TextureView,
    uniform_buf: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ENVB ToneMapLut + ColorFilter bind group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(lut3d_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(tonemap_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(curve_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: uniform_buf.as_entire_binding(),
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cube_axes_and_neutral_grade() {
        assert!(ColorLut::new(0, vec![]).is_err());
        assert!(ColorLut::new(4, vec![[0; 3]; 8]).is_err());
        let cube = ColorLut::weather(Vec3::ONE, 1., 1.);
        let Lattice::Pixels { side, rgb } = cube.0 else {
            unreachable!()
        };
        let n = side as usize;
        assert_eq!(rgb[n - 1], [255, 0, 0]);
        assert_eq!(rgb[(n - 1) * n], [0, 255, 0]);
        assert_eq!(rgb[(n - 1) * n * n], [0, 0, 255]);
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    #[test]
    fn gpu_retail_s1t1_envb_track9_track10_color_filter_and_park_resume() -> anyhow::Result<()> {
        use crate::render::test_support as gpu;
        gpu::require_gpu_test_opt_in().map_err(anyhow::Error::msg)?;
        let game_dir = [
            std::env::var_os("XIV_GAME_DIR").map(std::path::PathBuf::from),
            Some(std::path::PathBuf::from("/home/azurice/Games/ffxiv/game")),
            Some(std::path::PathBuf::from("/home/azurice/LinuxGames/ffxiv/game")),
        ]
        .into_iter()
        .flatten()
        .find(|p| p.join("sqpack").is_dir())
        .ok_or_else(|| anyhow::anyhow!("FFXIV game directory not found"))?;
        let mut game = crate::assets::SqPackResource::from_existing(game_dir);
        let env = crate::scene::world_environment::WorldEnvironment::from_lvb(
            &mut game,
            "bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb",
            0,
            0,
            1,
        )?;
        let noon = env.sample(43_200.0)?;
        let midnight = env.sample(0.0)?;
        assert!(noon.tone_map.is_some());
        let cf_night = midnight.color_filter.expect("s1t1 night Track 10");
        assert!(cf_night.has_dark_blend && !cf_night.is_identity());

        // Build a saturated multi-color synthetic quad so saturation/brightness/contrast
        // grading shifts are crisp and measurable.
        let mut mat = crate::render::model::material::fallback_material();
        mat.diffuse_color = [1.0, 1.0, 1.0];
        mat.roughness = 0.65;
        let mut mesh = crate::render::model::tests::test_mesh("color_swatch", 0.0);
        for (i, v) in mesh.vertices.iter_mut().enumerate() {
            v.color = match i % 4 {
                0 => [0.95, 0.15, 0.12, 1.0],
                1 => [0.15, 0.85, 0.25, 1.0],
                2 => [0.18, 0.35, 0.95, 1.0],
                _ => [0.92, 0.78, 0.20, 1.0],
            };
        }
        let data = crate::render::ModelData {
            bounds: Default::default(),
            meshes: vec![mesh],
            materials: vec![mat],
            textures: Vec::new(),
        };

        let adapter =
            pollster::block_on(wgpu::Instance::default().request_adapter(&Default::default()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: ModelRenderContext::required_limits(adapter.limits()),
            ..Default::default()
        }))?;
        const SIDE: u32 = 160;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let mut ctx = ModelRenderContext::new_with_msaa(device.clone(), queue.clone(), format, 1);
        let target = gpu::create_target_texture(&device, SIDE, SIDE, format);
        let view = target.create_view(&Default::default());
        let model = ctx.create_model(&data, Default::default());

        let render = |ctx: &mut ModelRenderContext, opts: ModelRenderOptions| -> anyhow::Result<Vec<u8>> {
            ctx.render_frame(
                &[&model],
                &view,
                None,
                [SIDE, SIDE],
                0.0,
                0.0,
                2.0,
                [0.0; 2],
                opts,
                &[],
                &[],
                &[],
            )?;
            Ok(gpu::read_texture_rgba(ctx, &target, SIDE, SIDE)?)
        };

        // 1. Studio default (no ENVB): compose_fs runs with zero grade targets allocated.
        let studio_opts = ModelRenderOptions {
            bloom: false,
            output_color_mode: OutputColorMode::GameSqrtUnorm,
            ..Default::default()
        };
        let studio_a = render(&mut ctx, studio_opts)?;
        assert!(!ctx.has_grade_targets(), "Studio default must not allocate grade targets");
        let studio_b = render(&mut ctx, studio_opts)?;
        assert_eq!(studio_a, studio_b, "Studio default must be 0-diff deterministic");

        // 2. s1t1 night BEFORE (Track 10 stripped) vs AFTER (real Track 9 + Track 10 007V).
        let mut night_no_cf = midnight;
        night_no_cf.color_filter = None;
        let night_ungraded = render(
            &mut ctx,
            ModelRenderOptions {
                weather: Some(night_no_cf),
                ..studio_opts
            },
        )?;
        let night_graded = render(
            &mut ctx,
            ModelRenderOptions {
                weather: Some(midnight),
                ..studio_opts
            },
        )?;
        let noon_graded = render(
            &mut ctx,
            ModelRenderOptions {
                weather: Some(noon),
                ..studio_opts
            },
        )?;

        let diff_px = |a: &[u8], b: &[u8]| {
            a.chunks_exact(4)
                .zip(b.chunks_exact(4))
                .filter(|(x, y)| x != y)
                .count()
        };
        let mean_chroma = |rgba: &[u8]| -> f64 {
            let mut sum = 0.0f64;
            let mut count = 0usize;
            for px in rgba.chunks_exact(4) {
                let max = px[0].max(px[1]).max(px[2]);
                let min = px[0].min(px[1]).min(px[2]);
                if max > 12 {
                    sum += f64::from(max - min);
                    count += 1;
                }
            }
            sum / count.max(1) as f64
        };
        let night_delta = diff_px(&night_ungraded, &night_graded);
        let chroma_before = mean_chroma(&night_ungraded);
        let chroma_after = mean_chroma(&night_graded);
        eprintln!(
            "R3_S1T1_COLOR_FILTER night_diff_px={night_delta} chroma_before={chroma_before:.2} chroma_after={chroma_after:.2} noon_vs_night_diff_px={}",
            diff_px(&noon_graded, &night_graded)
        );
        assert!(night_delta > 500, "s1t1 night Track 10 grading must visibly alter output");
        assert!(
            chroma_after < chroma_before * 0.90,
            "s1t1 night saturation=-0.3 must desaturate output: before={chroma_before:.2} after={chroma_after:.2}"
        );

        // 3. park() releases transient grade targets while keeping ColorFilter pipeline compiled -> 0 recompiles & 0 diff.
        let pipes_before = ctx.grade_pipeline_ids();
        assert!(
            pipes_before.iter().any(|s| s.starts_with("grade_cf_")),
            "missing ColorFilter pipeline in PipelineCache"
        );
        let _ = ctx.release_transient_targets();
        assert!(!ctx.has_grade_targets(), "park() must release transient GradeTargets");
        assert_eq!(ctx.grade_pipeline_ids(), pipes_before);
        let night_resumed = render(
            &mut ctx,
            ModelRenderOptions {
                weather: Some(midnight),
                ..studio_opts
            },
        )?;
        assert_eq!(
            ctx.grade_pipeline_ids(),
            pipes_before,
            "resume() must incur 0 ColorFilter pipeline recompilations"
        );
        assert_eq!(night_resumed, night_graded, "resume() must produce 0 pixel diff");

        if let Some(dir) = std::env::var_os("XIV_TRACK_C_VERIFY_DIR") {
            let dir = std::path::Path::new(&dir);
            std::fs::create_dir_all(dir)?;
            for (name, buf) in [
                ("r3_s1t1_night_before_ungraded.png", &night_ungraded),
                ("r3_s1t1_night_after_track10.png", &night_graded),
                ("r3_s1t1_noon_track9_track10.png", &noon_graded),
                ("r3_studio_default.png", &studio_a),
            ] {
                image::save_buffer(dir.join(name), buf, SIDE, SIDE, image::ColorType::Rgba8)?;
            }
        }
        Ok(())
    }
}

pub(super) fn entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::FRAGMENT,
        count: None,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D3,
            multisampled: false,
        },
    }]
}

pub(super) fn color_filter_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
        wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D3,
                multisampled: false,
            },
        },
        wgpu::BindGroupLayoutEntry {
            binding: 1,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
        },
        wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
        },
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            count: None,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
        },
    ]
}
