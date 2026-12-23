//! Two adjacent six-face cubes. TEX stores all six faces of each mip together.
use super::*;
use crate::scene::world_environment::reflection::{LEVELS, ProbeMap};
use icexiv_data::tex::Tex;
use std::sync::Weak;

pub(super) struct ProbeArray {
    pub view: wgpu::TextureView,
    sources: Option<[Weak<ProbeMap>; 2]>,
    pub params: [f32; 4],
    pub ambient_bias: f32,
    pub replace_blend: f32,
}

fn array(
    device: &wgpu::Device,
    side: u32,
    levels: u32,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("environment reflections"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: 12,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::CubeArray),
            ..Default::default()
        })
}

impl ProbeArray {
    pub fn empty(device: &wgpu::Device) -> Self {
        // WebGPU zero-initializes both cubes. Zero alpha means use the analytic environment.
        Self {
            view: array(device, 1, 1, wgpu::TextureFormat::Rgba8Unorm),
            sources: None,
            params: [0.; 4],
            ambient_bias: 0.,
            replace_blend: 1.,
        }
    }

    fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        maps: &[Arc<ProbeMap>; 2],
    ) -> Option<Self> {
        let bc = device
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let format = if bc {
            wgpu::TextureFormat::Bc7RgbaUnorm
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let view = array(device, 256, LEVELS, format);
        for (layer, map) in maps.iter().enumerate() {
            let tex = Tex::parse(&map.bytes).ok()?;
            for (i, mip) in tex.mips().take(LEVELS as usize).enumerate() {
                let side = u32::from(mip.width());
                let decoded;
                let bytes = if bc {
                    mip.data()
                } else {
                    decoded = mip.decode_rgba8(6 * 256 * 256 * 4).ok()?;
                    &decoded
                };
                // BC7 L7 is logically 2x2, physically one 4x4 block per face.
                let (extent, rows, pitch) = if bc {
                    (side.max(4), side.div_ceil(4), side.div_ceil(4) * 16)
                } else {
                    (side, side, side * 4)
                };
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        mip_level: i as u32,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer as u32 * 6,
                        },
                        ..view.texture().as_image_copy()
                    },
                    bytes,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(pitch),
                        rows_per_image: Some(rows),
                    },
                    wgpu::Extent3d {
                        width: extent,
                        height: extent,
                        depth_or_array_layers: 6,
                    },
                );
            }
        }
        Some(Self {
            view,
            sources: Some(maps.each_ref().map(Arc::downgrade)),
            params: [0.; 4],
            ambient_bias: 0.,
            replace_blend: 1.,
        })
    }
}

impl ModelRenderContext {
    /// Bind the scene's current reflection pair. Calibration changes only update the camera.
    pub fn set_environment_probes(&mut self, scene: &crate::scene::Scene) {
        let current = &mut self.targets.maps.probes;
        let maps = scene.probes.maps.as_ref();
        let changed = match (&current.sources, maps) {
            (Some(previous), Some(next)) => previous
                .iter()
                .zip(next)
                .any(|(a, b)| a.as_ptr() != Arc::as_ptr(b)),
            (None, None) => false,
            _ => true,
        };
        if changed {
            *current = maps
                .and_then(|pair| ProbeArray::upload(&self.gpu.device, &self.gpu.queue, pair))
                .unwrap_or_else(|| ProbeArray::empty(&self.gpu.device));
        }
        if current.sources.is_some() {
            let p = &scene.environment().probe;
            let gain = finite_or(p.probe_specular_intensity, 1.).clamp(0., 16.)
                * finite_or(p.probe_exposure_scale, 1.).clamp(0., 16.);
            let blend = p
                .probe_blend
                .filter(|b| b.is_finite())
                .unwrap_or(scene.probes.blend);
            current.params = [
                gain,
                finite_or(p.probe_rotation_y, 0.),
                finite_or(p.probe_mip_bias, 0.).clamp(-6., 6.),
                blend.clamp(0., 1.),
            ];
            current.ambient_bias = finite_or(p.probe_ambient_bias, 0.).clamp(-4., 4.);
            current.replace_blend = finite_or(p.probe_replace_blend, 1.).clamp(0., 1.);
        }
        if changed {
            visibility::refresh(self);
        }
    }
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
mod tests;
