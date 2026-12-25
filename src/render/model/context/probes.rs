//! Environment reflection cube array and per-pixel Top-3 EnvLocation volume table.
//! TEX stores all six faces of each mip together.
use super::*;
use bytemuck::Zeroable;
use crate::assets::formats::lvb::Shape;
use crate::scene::world_environment::reflection::{
    LEVELS, MAX_PROBE_CUBES, MAX_PROBE_VOLUMES, ProbeMap, ProbeVolumeEntry,
};
use icexiv_data::tex::Tex;
use std::sync::Weak;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuProbeVolume {
    pub inv_row0: [f32; 4],
    pub inv_row1: [f32; 4],
    pub inv_row2: [f32; 4],
    /// x: shape (0=Box, 1=Ellipsoid, 2=Cylinder), y: inv_fade, z: cube layer, w: weight_scale
    pub shape_fade_layer: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuProbeVolumeTable {
    /// x: active volume count (0..=64), y: fallback layer, z: cube count, w: flags
    pub header: [u32; 4],
    pub volumes: [GpuProbeVolume; MAX_PROBE_VOLUMES],
}

impl GpuProbeVolumeTable {
    pub(crate) fn from_entries(
        entries: &[ProbeVolumeEntry],
        cube_count: u32,
        fallback_layer: u32,
    ) -> Self {
        let mut table = Self::zeroed();
        let count = entries.len().min(MAX_PROBE_VOLUMES);
        table.header = [count as u32, fallback_layer, cube_count, 0];
        for (dst, entry) in table.volumes.iter_mut().zip(entries.iter().take(count)) {
            let cols = entry.inverse.to_cols_array_2d();
            dst.inv_row0 = [cols[0][0], cols[1][0], cols[2][0], cols[3][0]];
            dst.inv_row1 = [cols[0][1], cols[1][1], cols[2][1], cols[3][1]];
            dst.inv_row2 = [cols[0][2], cols[1][2], cols[2][2], cols[3][2]];
            let shape = match entry.shape {
                Shape::Box => 0.0,
                Shape::Ellipsoid => 1.0,
                Shape::Cylinder => 2.0,
            };
            dst.shape_fade_layer = [
                shape,
                entry.fade.max(1e-4).recip(),
                entry.layer as f32,
                1.0,
            ];
        }
        table
    }
}

pub(super) struct ProbeArray {
    pub view: wgpu::TextureView,
    sources: Option<Vec<Weak<ProbeMap>>>,
    pub params: [f32; 4],
    pub ambient_bias: f32,
    pub replace_blend: f32,
    pub volume_count: u32,
}

fn array(
    device: &wgpu::Device,
    side: u32,
    levels: u32,
    cubes: u32,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let cubes = cubes.clamp(2, MAX_PROBE_CUBES as u32);
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("environment reflections"),
            size: wgpu::Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: cubes * 6,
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

pub(super) fn create_volume_buffer(device: &wgpu::Device) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("local env probe volumes"),
        contents: bytemuck::bytes_of(&GpuProbeVolumeTable::zeroed()),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    })
}

impl ProbeArray {
    pub fn empty(device: &wgpu::Device) -> Self {
        // WebGPU zero-initializes both cubes. Zero alpha means use the analytic environment.
        Self {
            view: array(device, 1, 1, 2, wgpu::TextureFormat::Rgba8Unorm),
            sources: None,
            params: [0.; 4],
            ambient_bias: 0.,
            replace_blend: 1.,
            volume_count: 0,
        }
    }

    fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        maps: &[Arc<ProbeMap>],
    ) -> Option<Self> {
        if maps.is_empty() {
            return None;
        }
        let slice = &maps[..maps.len().min(MAX_PROBE_CUBES)];
        let bc = device
            .features()
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC);
        let format = if bc {
            wgpu::TextureFormat::Bc7RgbaUnorm
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        let cubes = slice.len().max(2) as u32;
        let view = array(device, 256, LEVELS, cubes, format);
        for (layer, map) in slice.iter().enumerate() {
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
            sources: Some(slice.iter().map(Arc::downgrade).collect()),
            params: [0.; 4],
            ambient_bias: 0.,
            replace_blend: 1.,
            volume_count: 0,
        })
    }
}

impl ModelRenderContext {
    /// Bind the scene's current reflection cube array and local EnvLocation volumes.
    /// Calibration changes only update uniforms.
    pub fn set_environment_probes(&mut self, scene: &crate::scene::Scene) {
        let p = &scene.environment().probe;
        let manual_blend = p.probe_blend.filter(|b| b.is_finite());
        let use_volumes = manual_blend.is_none()
            && !scene.probes.volumes.is_empty()
            && !scene.probes.volume_maps.is_empty();
        let active_maps: Option<&[Arc<ProbeMap>]> = if use_volumes {
            Some(scene.probes.volume_maps.as_slice())
        } else {
            scene.probes.maps.as_ref().map(|pair| pair.as_slice())
        };
        let current = &mut self.targets.maps.probes;
        let changed = match (&current.sources, active_maps) {
            (Some(previous), Some(next)) => {
                previous.len() != next.len()
                    || previous
                        .iter()
                        .zip(next)
                        .any(|(a, b)| a.as_ptr() != Arc::as_ptr(b))
            }
            (None, None) => false,
            _ => true,
        };
        if changed {
            *current = active_maps
                .and_then(|maps| ProbeArray::upload(&self.gpu.device, &self.gpu.queue, maps))
                .unwrap_or_else(|| ProbeArray::empty(&self.gpu.device));
        }
        if current.sources.is_some() {
            let gain = finite_or(p.probe_specular_intensity, 1.).clamp(0., 16.)
                * finite_or(p.probe_exposure_scale, 1.).clamp(0., 16.);
            let blend = manual_blend.unwrap_or(scene.probes.blend);
            current.params = [
                gain,
                finite_or(p.probe_rotation_y, 0.),
                finite_or(p.probe_mip_bias, 0.).clamp(-6., 6.),
                blend.clamp(0., 1.),
            ];
            current.ambient_bias = finite_or(p.probe_ambient_bias, 0.).clamp(-4., 4.);
            current.replace_blend = finite_or(p.probe_replace_blend, 1.).clamp(0., 1.);
            let table = if use_volumes {
                GpuProbeVolumeTable::from_entries(
                    &scene.probes.volumes,
                    scene.probes.volume_maps.len() as u32,
                    0,
                )
            } else {
                GpuProbeVolumeTable::zeroed()
            };
            current.volume_count = table.header[0];
            self.gpu.queue.write_buffer(
                &self.targets.maps.probe_volumes,
                0,
                bytemuck::bytes_of(&table),
            );
        } else {
            current.volume_count = 0;
            let empty = GpuProbeVolumeTable::zeroed();
            self.gpu.queue.write_buffer(
                &self.targets.maps.probe_volumes,
                0,
                bytemuck::bytes_of(&empty),
            );
        }
        if changed {
            visibility::refresh(self);
        }
    }
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
mod tests;
