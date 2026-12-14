//! Character and object material Dissolve parameters. Group 2 pairs each effect
//! with its owner's joint buffer, independently of the Aura overlay in group 3.
use super::*;
use crate::assets::avfx::{VfxTextureRgba, VfxTextureSourceType};
use std::cell::{Cell, RefCell};

const LEVELS: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Zeroable, bytemuck::Pod)]
struct DissolveUniform {
    rows: [[f32; 4]; 23],
    maps: [[u32; 4]; 2],
    sampling: [i32; 4],
}

pub(super) const TEXTURE_LIMIT: u32 = 17;
pub(super) const SAMPLER_LIMIT: u32 = 7;

pub(in crate::render::model) fn supports_hardware_sampling(limits: &wgpu::Limits) -> bool {
    cfg!(not(target_arch = "wasm32"))
        && limits.max_sampled_textures_per_shader_stage >= TEXTURE_LIMIT
        && limits.max_samplers_per_shader_stage >= SAMPLER_LIMIT
}

pub(super) fn model_shader(device: &wgpu::Device) -> &'static str {
    if supports_hardware_sampling(&device.limits()) {
        include_str!(concat!(env!("OUT_DIR"), "/model_hardware_dissolve.wgsl"))
    } else {
        include_str!(concat!(env!("OUT_DIR"), "/model.wgsl"))
    }
}

pub(super) fn layout_entries(limits: &wgpu::Limits) -> Vec<wgpu::BindGroupLayoutEntry> {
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
    let mut entries = vec![
        entry(0, wgpu::ShaderStages::VERTEX, storage),
        entry(1, fragment, buffer(wgpu::BufferBindingType::Uniform)),
    ];
    if supports_hardware_sampling(limits) {
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        entries.extend([
            entry(2, fragment, texture),
            entry(3, fragment, texture),
            entry(
                4,
                fragment,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ]);
    } else {
        entries.push(entry(2, fragment, storage));
    }
    entries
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

    fn descriptor(&self) -> [u32; 4] {
        [
            self.width,
            self.height,
            self.levels.len() as u32,
            u32::from(self.hdr),
        ]
    }

    fn extent(&self, level: u32, layers: u32) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: (self.width >> level).max(1),
            height: (self.height >> level).max(1),
            depth_or_array_layers: layers,
        }
    }

    fn texture(&self, device: &wgpu::Device, layers: u32) -> wgpu::Texture {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model Dissolve sampled texture"),
            size: self.extent(0, layers),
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
        })
    }

    fn upload_layer(&self, texture: &wgpu::Texture, queue: &wgpu::Queue, layer: u32) {
        for (level, bytes) in self.levels.iter().enumerate() {
            let extent = self.extent(level as u32, 1);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    mip_level: level as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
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
    }

    fn upload(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        let texture = self.texture(device, 1);
        self.upload_layer(&texture, queue, 0);
        texture.create_view(&Default::default())
    }
}

/// Sampled views for the baseline device's material and optional overlay slots.
/// A view may reference the same layer as another view when both inputs name
/// the same source texture.
struct BaselineTextures {
    overlay: wgpu::BindGroup,
    distortion_overlay: Option<wgpu::BindGroup>,
    views: [wgpu::TextureView; 2],
    sampler: wgpu::Sampler,
}

fn baseline_textures(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    maps: &[Map<'_>; 2],
    textures: [Option<&VfxTextureRgba>; 2],
    sampler: &wgpu::SamplerDescriptor<'_>,
) -> Option<BaselineTextures> {
    let first = textures.iter().position(Option::is_some)?;
    let other = 1 - first;
    let base = &maps[first];
    let shared_source = textures[other].is_some_and(|t| std::ptr::eq(t, textures[first].unwrap()));
    let second_layer = textures[other].is_some()
        && !shared_source
        && base.descriptor() == maps[other].descriptor();
    let texture = base.texture(device, if second_layer { 2 } else { 1 });
    base.upload_layer(&texture, queue, 0);
    if second_layer {
        maps[other].upload_layer(&texture, queue, 1);
    }
    let sampler = device.create_sampler(sampler);
    let mut layers = [0.; 2];
    layers[first] = 2.;
    layers[other] = if second_layer {
        3.
    } else if shared_source {
        2.
    } else {
        0.
    };
    let overlay = overlay_group(device, layout, &texture, &sampler, layers);
    // Separate extents, formats, or mip counts require separate textures.
    // If the material already samples TC1, its free overlay can bind TD instead.
    let other_texture = (textures[other].is_some() && !shared_source && !second_layer).then(|| {
        let other_texture = maps[other].texture(device, 1);
        maps[other].upload_layer(&other_texture, queue, 0);
        other_texture
    });
    let distortion_overlay = other_texture
        .as_ref()
        .map(|texture| overlay_group(device, layout, texture, &sampler, [0., 2.]));
    let views = std::array::from_fn(|index| {
        if index == other
            && let Some(other) = &other_texture
        {
            return other.create_view(&Default::default());
        }
        texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: u32::from(index == other && second_layer),
            array_layer_count: Some(1),
            ..Default::default()
        })
    });
    Some(BaselineTextures {
        overlay,
        distortion_overlay,
        views,
        sampler,
    })
}

fn overlay_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    texture: &wgpu::Texture,
    sampler: &wgpu::Sampler,
    layers: [f32; 2],
) -> wgpu::BindGroup {
    let array = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    // A negative mode disables Aura. A zero entry uses storage, and 2 + N samples layer N.
    let mut overlay = SurfaceOverlayUniform {
        aura_params: [[0.; 4]; 16],
    };
    overlay.aura_params[15][3] = -1.;
    overlay.aura_params[0][..2].copy_from_slice(&layers);
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("model Dissolve surface overlay parameters"),
        contents: bytemuck::bytes_of(&overlay),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("model Dissolve surface overlay"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&array),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry { binding: 3, resource: uniform.as_entire_binding() },
        ],
    })
}

/// Baseline WebGPU devices may expose exactly sixteen material texture slots.
/// The packed representation uses the same authored levels, one RG word per texel.
fn pack_maps(maps: &[Map<'_>; 2], byte_limit: u64) -> Result<Vec<u32>, String> {
    let count = LEVELS as u64 * 2
        + maps
            .iter()
            .map(|map| {
                map.levels
                    .iter()
                    .map(|bytes| bytes.len() as u64 / if map.hdr { 8 } else { 4 })
                    .sum::<u64>()
            })
            .sum::<u64>();
    if count > byte_limit / 4 || count > u64::from(u32::MAX) {
        return Err(format!(
            "Dissolve textures exceed the {byte_limit}-byte storage binding limit"
        ));
    }
    let mut words = Vec::new();
    words
        .try_reserve_exact(usize::try_from(count).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    words.resize(LEVELS * 2, 0);
    for (slot, map) in maps.iter().enumerate() {
        for (level, bytes) in map.levels.iter().enumerate() {
            words[slot * LEVELS + level] = words.len() as u32;
            words.extend(
                bytes
                    .chunks_exact(if map.hdr { 8 } else { 4 })
                    .map(|pixel| u32::from_le_bytes([pixel[0], pixel[1], pixel[2], pixel[3]])),
            );
        }
    }
    Ok(words)
}

enum DissolveMaps {
    Sampled([wgpu::TextureView; 2], wgpu::Sampler),
    Packed(wgpu::Buffer),
}

pub(super) struct DissolveBuffers {
    uniform: wgpu::Buffer,
    maps: DissolveMaps,
    baseline: Option<BaselineTextures>,
}

impl DissolveBuffers {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        textures: [Option<&VfxTextureRgba>; 2],
        borders: [i32; 2],
        filter: i32,
        overlay_layout: Option<&wgpu::BindGroupLayout>,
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
            maps: maps.each_ref().map(Map::descriptor),
            sampling: [
                borders[0],
                borders[1],
                filter,
                i32::from(textures[0].is_some()) | (i32::from(textures[1].is_some()) << 1),
            ],
        };
        let sampler = super::super::vfx::vfx_sampler_descriptor(borders, filter);
        let mut overlay = None;
        let maps = if supports_hardware_sampling(&limits) {
            DissolveMaps::Sampled(
                maps.each_ref().map(|map| map.upload(device, queue)),
                device.create_sampler(&sampler),
            )
        } else {
            let words = pack_maps(&maps, limits.max_storage_buffer_binding_size)?;
            overlay = overlay_layout.and_then(|layout| {
                baseline_textures(device, queue, layout, &maps, textures, &sampler)
            });
            DissolveMaps::Packed(
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("model Dissolve texture mip chains"),
                    contents: bytemuck::cast_slice(&words),
                    usage: wgpu::BufferUsages::STORAGE,
                }),
            )
        };
        Ok(Self {
            uniform: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("model Dissolve parameters"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            }),
            maps,
            baseline: overlay,
        })
    }

    pub(super) fn bind(
        &self,
        context: &ModelRenderContext,
        joints: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let mut entries = vec![
            entry(0, joints.as_entire_binding()),
            entry(1, self.uniform.as_entire_binding()),
        ];
        match &self.maps {
            DissolveMaps::Packed(buffer) => entries.push(entry(2, buffer.as_entire_binding())),
            DissolveMaps::Sampled([noise, distortion], sampler) => entries.extend([
                entry(2, wgpu::BindingResource::TextureView(noise)),
                entry(3, wgpu::BindingResource::TextureView(distortion)),
                entry(4, wgpu::BindingResource::Sampler(sampler)),
            ]),
        }
        context
            .gpu.device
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
    baseline: Option<BaselineDissolve>,
    uniform: wgpu::Buffer,
}

struct BaselineDissolve {
    textures: BaselineTextures,
    device: wgpu::Device,
    layout: wgpu::BindGroupLayout,
    // Keep at most one variant per batch. Dye and material edits replace its
    // original group and cause a rebuild on the next draw.
    materials: RefCell<HashMap<usize, (wgpu::BindGroup, Option<wgpu::TextureView>, wgpu::BindGroup)>>,
}

impl VfxDissolveResource {
    pub(crate) fn sampled_overlay(&self, material: &MaterialBindings) -> Option<&wgpu::BindGroup> {
        let textures = &self.baseline.as_ref()?.textures;
        if material.samples_noise()
            && let Some(td) = &textures.distortion_overlay
        {
            return Some(td);
        }
        Some(&textures.overlay)
    }

    pub(crate) fn material_group(
        &self,
        batch: usize,
        material: &MaterialBindings,
        aura: Option<&wgpu::TextureView>,
    ) -> Option<wgpu::BindGroup> {
        let baseline = self.baseline.as_ref()?;
        if !material.can_bind_dissolve() {
            return None;
        }
        let mut materials = baseline.materials.borrow_mut();
        if let Some((original, old_aura, active)) = materials.get(&batch)
            && original == &material.group && old_aura.as_ref() == aura
        {
            return Some(active.clone());
        }
        let group = material.bind_effects(
            &baseline.device,
            &baseline.layout,
            Some((&baseline.textures.views, &baseline.textures.sampler)), aura,
        );
        materials.insert(batch, (material.group.clone(), aura.cloned(), group.clone()));
        Some(group)
    }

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
        let buffers = DissolveBuffers::new(
            &self.gpu.device,
            &self.gpu.queue,
            textures,
            borders,
            filter,
            Some(self.surface_overlay_bind_group_layout()),
        )?;
        Ok(VfxDissolveResource {
            owner_palette: owner.joint_bind_group.clone(),
            target_model_path: target_model_path.to_owned(),
            body_filter,
            priority: Cell::new(0),
            creation_order: Cell::new(0),
            bind_group: buffers.bind(self, &owner.joint_buffer),
            baseline: buffers.baseline.map(|textures| BaselineDissolve {
                textures,
                device: self.gpu.device.clone(),
                layout: self.gpu.material_bind_group_layout.clone(),
                materials: RefCell::new(HashMap::new()),
            }),
            uniform: buffers.uniform,
        })
    }
}
