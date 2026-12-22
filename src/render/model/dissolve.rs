//! Character and object material Dissolve parameters. Group 2 pairs each effect
//! with its owner's joint buffer, independently of the Aura overlay in group 3.
use super::*;
use crate::assets::avfx::{VfxTextureRgba, VfxTextureSourceType};
use std::cell::Cell;

const LEVELS: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Zeroable, bytemuck::Pod)]
struct DissolveUniform {
    rows: [[f32; 4]; 23],
    sampling: [i32; 4],
}

pub(super) fn layout_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    };
    let buffer = |ty| wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let storage = buffer(wgpu::BufferBindingType::Storage { read_only: true });
    let fragment = wgpu::ShaderStages::FRAGMENT;

    let texture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: true },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    vec![
        entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT, storage),
        entry(1, fragment, buffer(wgpu::BufferBindingType::Uniform)),
        entry(2, fragment, texture),
        entry(3, fragment, texture),
        entry(
            4,
            fragment,
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        ),
    ]
}

/// Borrow validated RGBA bytes so that hardware uploads do not allocate a second
/// copy of the source TEX. Each map keeps its own dimensions and authored mip count.
struct Map<'a> {
    width: u32,
    height: u32,
    hdr: bool,
    levels: Vec<&'a [u8]>,
}

impl<'a> Map<'a> {
    fn read(texture: Option<&'a VfxTextureRgba>, max_dimension: u32) -> Result<Self, String> {
        let Some(t) = texture else {
            return Ok(Self {
                width: 1,
                height: 1,
                hdr: false,
                levels: vec![&[0; 4]],
            });
        };
        if t.source_type != VfxTextureSourceType::D2 || t.is_cube {
            return Err("expected a 2D TEX".into());
        }
        let dimension = t.width.max(t.height);
        if t.width == 0 || t.height == 0 || dimension > max_dimension {
            return Err(format!(
                "invalid dimensions {}x{} (device limit {max_dimension})",
                t.width, t.height
            ));
        }
        let hdr = !t.rgba16f_mips.is_empty();
        let count = if hdr {
            t.rgba16f_mips.len()
        } else {
            1 + t.mips.len()
        };
        if count > LEVELS.min((u32::BITS - dimension.leading_zeros()) as usize) {
            return Err(format!("invalid mip count {count}"));
        }
        let mut levels = Vec::with_capacity(count);
        for level in 0..count {
            let (width, height, bytes) = if hdr {
                let mip = &t.rgba16f_mips[level];
                (mip.width, mip.height, mip.rgba16f.as_slice())
            } else if level == 0 {
                (t.width, t.height, t.rgba.as_slice())
            } else {
                let mip = &t.mips[level - 1];
                (mip.width, mip.height, mip.rgba.as_slice())
            };
            let stride = if hdr { 8 } else { 4 };
            if width != (t.width >> level).max(1)
                || height != (t.height >> level).max(1)
                || u64::from(width) * u64::from(height) * stride != bytes.len() as u64
            {
                return Err(format!("invalid pixel data in mip {level}"));
            }
            levels.push(bytes);
        }
        Ok(Self {
            width: t.width,
            height: t.height,
            hdr,
            levels,
        })
    }

    fn extent(&self, level: u32) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: (self.width >> level).max(1),
            height: (self.height >> level).max(1),
            depth_or_array_layers: 1,
        }
    }

    fn upload(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model Dissolve sampled texture"),
            size: self.extent(0),
            mip_level_count: self.levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if self.hdr {
                wgpu::TextureFormat::Rgba16Float
            } else {
                wgpu::TextureFormat::Rgba8Unorm
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, bytes) in self.levels.iter().enumerate() {
            let extent = self.extent(level as u32);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    mip_level: level as u32,
                    ..texture.as_image_copy()
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(extent.width * if self.hdr { 8 } else { 4 }),
                    rows_per_image: None,
                },
                extent,
            );
        }
        texture.create_view(&Default::default())
    }
}

pub(super) struct DissolveBuffers {
    uniform: wgpu::Buffer,
    maps: [wgpu::TextureView; 2],
    sampler: wgpu::Sampler,
}

impl DissolveBuffers {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        textures: [Option<&VfxTextureRgba>; 2],
        borders: [i32; 2],
        filter: i32,
    ) -> Result<Self, String> {
        let limits = device.limits();
        let [noise, distortion] =
            textures.map(|texture| Map::read(texture, limits.max_texture_dimension_2d));
        let maps = [
            noise.map_err(|e| format!("Dissolve TC1: {e}"))?,
            distortion.map_err(|e| format!("Dissolve TD: {e}"))?,
        ];
        let uniform = DissolveUniform {
            rows: [[0.; 4]; 23],
            sampling: [filter, 0, 0, 0],
        };
        let sampler = super::super::vfx::vfx_sampler_descriptor(borders, filter);
        Ok(Self {
            uniform: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("model Dissolve parameters"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
            maps: maps.each_ref().map(|map| map.upload(device, queue)),
            sampler: device.create_sampler(&sampler),
        })
    }

    pub(super) fn bind(
        &self,
        context: &ModelRenderContext,
        joints: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let entries = [
            entry(0, joints.as_entire_binding()),
            entry(1, self.uniform.as_entire_binding()),
            entry(2, wgpu::BindingResource::TextureView(&self.maps[0])),
            entry(3, wgpu::BindingResource::TextureView(&self.maps[1])),
            entry(4, wgpu::BindingResource::Sampler(&self.sampler)),
        ];
        context
            .gpu
            .device
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("model joints and Dissolve"),
                layout: &context.gpu.joint_bind_group_layout,
                entries: &entries,
            })
    }
}

/// A single live Dissolve particle's material resources for one model component.
pub struct VfxDissolveResource {
    pub(crate) owner_palette: wgpu::BindGroup,
    pub(crate) target_model_path: String,
    pub(crate) body_filter: u32,
    pub(crate) priority: Cell<u8>,
    pub(crate) creation_order: Cell<u64>,
    pub(crate) bind_group: wgpu::BindGroup,

    uniform: wgpu::Buffer,
}

impl VfxDissolveResource {
    pub fn update(
        &self,
        queue: &wgpu::Queue,
        parameters: &[[f32; 4]; 23],
        priority: u8,
        creation_order: u64,
    ) {
        self.priority.set(priority);
        self.creation_order.set(creation_order);
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(parameters));
    }
}

impl ModelRenderContext {
    pub fn create_dissolve_resource(
        &self,
        owner: &ModelInstance,
        target_model_path: &str,
        body_filter: u32,
        textures: [Option<&VfxTextureRgba>; 2],
        borders: [i32; 2],
        filter: i32,
    ) -> Result<VfxDissolveResource, String> {
        let buffers =
            DissolveBuffers::new(&self.gpu.device, &self.gpu.queue, textures, borders, filter)?;
        Ok(VfxDissolveResource {
            owner_palette: owner.joint_bind_group.clone(),
            target_model_path: target_model_path.to_owned(),
            body_filter,
            priority: Cell::new(0),
            creation_order: Cell::new(0),
            bind_group: buffers.bind(self, &owner.joint_buffer),
            uniform: buffers.uniform,
        })
    }
}
