use super::*;
use crate::scene::world_environment::WeatherLighting;
use glam::Vec3;
use std::sync::Arc;

/// Display-linear RGB cube with red varying fastest, then green, then blue.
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

#[derive(Clone)]
enum Source {
    Host(Arc<ColorLut>),
    Weather(Vec3, f32, f32),
}

pub(super) struct GradePass {
    pipeline: SurfacePipeline,
    layout: wgpu::BindGroupLayout,
    bound: Option<(Source, wgpu::BindGroup, Option<wgpu::Texture>)>,
}

impl GradePass {
    pub(super) fn new(
        device: &wgpu::Device,
        post_layout: &wgpu::BindGroupLayout,
        format: wgpu::TextureFormat,
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("3D color LUT"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                count: None,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D3,
                    multisampled: false,
                },
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("graded compose"),
            bind_group_layouts: &[Some(post_layout), Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("graded compose"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!(concat!(env!("OUT_DIR"), "/postprocess.wgsl")).into(),
            ),
        });
        let pipeline = create_post_pipeline(
            device,
            &shader,
            &pipeline_layout,
            "graded compose",
            "graded_fs",
            format,
        );
        Self {
            pipeline,
            layout,
            bound: None,
        }
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        host: Option<&Arc<ColorLut>>,
        weather: Option<WeatherLighting>,
    ) {
        let generated;
        let (source, lut) = if let Some(host) = host {
            if matches!(&self.bound, Some((Source::Host(last), _, _)) if Arc::ptr_eq(last, host)) {
                return;
            }
            (Source::Host(host.clone()), &**host)
        } else {
            let w = weather.expect("weather LUT source");
            let (gain, sat, gamma) = (w.grade_gain, w.grade_saturation, w.grade_gamma);
            if matches!(&self.bound, Some((Source::Weather(a,b,c), _, _)) if (*a,*b,*c) == (gain,sat,gamma))
            {
                return;
            }
            generated = ColorLut::weather(gain, sat, gamma);
            (Source::Weather(gain, sat, gamma), &generated)
        };
        let (n, rgb) = match &lut.0 {
            Lattice::Volume(view) => {
                self.bound = Some((source, self.bind_view(device, view), None));
                return;
            }
            Lattice::Pixels { side, rgb } => (*side, rgb),
        };
        let size = wgpu::Extent3d {
            width: n,
            height: n,
            depth_or_array_layers: n,
        };
        if self
            .bound
            .as_ref()
            .and_then(|(_, _, t)| t.as_ref())
            .is_none_or(|t| t.width() != n)
        {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("color grading cube"),
                size,
                dimension: wgpu::TextureDimension::D3,
                format: wgpu::TextureFormat::Rgba8Unorm,
                mip_level_count: 1,
                sample_count: 1,
                view_formats: &[],
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            });
            let group = self.bind_view(device, &tex.create_view(&Default::default()));
            self.bound = Some((source.clone(), group, Some(tex)));
        }
        let (key, _, tex) = self.bound.as_mut().unwrap();
        *key = source;
        let rgba: Vec<_> = rgb.iter().map(|&[r, g, b]| [r, g, b, 255]).collect();
        queue.write_texture(
            tex.as_ref().unwrap().as_image_copy(),
            bytemuck::cast_slice(&rgba),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(n * 4),
                rows_per_image: Some(n),
            },
            size,
        );
    }
    fn bind_view(&self, device: &wgpu::Device, view: &wgpu::TextureView) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("color grading cube"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        })
    }
    pub(super) fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline.gpu);
        pass.set_bind_group(1, &self.bound.as_ref().unwrap().1, &[]);
    }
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
}
