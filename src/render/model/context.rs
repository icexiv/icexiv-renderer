use super::*;
use std::sync::Arc;

#[path = "dissolve.rs"]
mod dissolve;
pub use dissolve::VfxDissolveResource;
use dissolve::DissolveBuffers;
pub(super) use dissolve::supports_hardware_sampling;

#[path = "deferred_decal.rs"]
mod deferred_decal;
use deferred_decal::{MaterialDecalPass, receives_material_decals};

#[path = "point_shadow.rs"]
mod point_shadow;
#[path = "lens.rs"]
mod lens;
#[path = "visibility.rs"]
mod visibility;

#[path = "oit.rs"]
mod oit;

#[path = "vertical_fog.rs"]
mod vertical_fog;
use vertical_fog::VerticalFogPass;

#[path = "environment.rs"]
mod environment;
#[path = "planar_reflection.rs"]
pub(crate) mod planar_reflection;
#[path = "sss.rs"]
mod sss;

#[path = "refraction.rs"]
mod refraction;
use refraction::RefractionPass;

#[path = "water_decal.rs"]
mod water_decal;
use water_decal::{WaterDecalReceiver, receives_water_decals};

#[path = "inspection.rs"]
mod inspection;
pub use inspection::{BatchInspection, FrameAttachments, SurfaceDraw};

/// 实例 joint 表上限（bone storage buffer 预分配 256×64B）。FFXIV 模型骨骼数
/// 远小于此（角色骨架约 200、怪物几十），超出截断并记日志。
pub(crate) const MAX_JOINTS: usize = 256;
/// joint storage buffer 头（u32 joint 数 + 12 字节对齐填充）大小。
pub(crate) const JOINT_STORAGE_HEADER_SIZE: wgpu::BufferAddress = std::mem::size_of::<JointStorageHeader>() as u64;
/// joint storage buffer 总大小：头 + 256 个 mat4。
pub(crate) const JOINT_STORAGE_BUFFER_SIZE: wgpu::BufferAddress = JOINT_STORAGE_HEADER_SIZE + (MAX_JOINTS as u64) * 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum VfxSoftGeometry {
    Quad,
    Line,
    Polyline,
    Mesh { morph: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct VfxSoftPipelineKey {
    geometry: VfxSoftGeometry,
    blend_mode: VfxBlendMode,
    cull_index: usize,
    depth_mode: usize,
}

#[derive(Clone, Copy)]
enum VfxDrawItem {
    Quad(VfxDrawRange),
    Polyline(VfxPolylineDrawRange),
    Mesh(VfxMeshDrawRange),
    Decal(VfxDecalDrawRange, DecalReceiver),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VfxDrawSegment {
    Regular,
    Soft,
    Decal,
}

// Client 3910b0: Context pass and TLS local-key base for each root group.
// These are ordering stages, not SHPK slot indexes or render-target identities.
fn ordinary_vfx_scene_stage(authored_layer: i32) -> Option<(u8, u32)> {
    const STAGES: [(u8, u32); 12] = [
        (13, 0x800000),
        (11, 0x808000),
        (11, 0x804000),
        (11, 0x800000),
        (6, 0xffbfff),
        (7, 0x40001),
        (7, 0x3c000),
        (7, 4),
        (15, 0),
        (8, 3),
        (9, 0xffbfff),
        (10, 0xffbffe),
    ];
    STAGES
        .get(usize::from(crate::assets::avfx_sim::draw_layer_group(
            authored_layer,
        )))
        .copied()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DecalReceiver {
    Material,
    Scene,
    Water,
}

impl VfxDrawItem {
    fn scene_stage(self) -> Option<(u8, u32)> {
        let layer = match self {
            Self::Quad(range) => range.draw_layer,
            Self::Polyline(range) => range.draw_layer,
            Self::Mesh(range) => range.draw_layer,
            Self::Decal(_, receiver) => {
                return Some(match receiver {
                    DecalReceiver::Material => (2, 0xa00000),
                    DecalReceiver::Scene => (6, 0x1fffff),
                    DecalReceiver::Water => (10, 0x1fffff),
                });
            }
        };
        ordinary_vfx_scene_stage(layer)
    }

    fn priority(self) -> i32 {
        match self {
            Self::Quad(range) => range.priority,
            Self::Polyline(range) => range.priority,
            Self::Mesh(range) => range.priority,
            Self::Decal(range, _) => range.priority,
        }
    }

    fn draw_order(self) -> Option<u64> {
        match self {
            Self::Quad(range) => range.draw_order,
            Self::Polyline(range) => range.draw_order,
            Self::Mesh(range) => range.draw_order,
            Self::Decal(range, _) => range.draw_order,
        }
    }

    fn segment(self) -> VfxDrawSegment {
        match self {
            Self::Quad(range) => {
                if range.soft_particle {
                    VfxDrawSegment::Soft
                } else {
                    VfxDrawSegment::Regular
                }
            }
            Self::Polyline(range) => {
                if range.soft_particle {
                    VfxDrawSegment::Soft
                } else {
                    VfxDrawSegment::Regular
                }
            }
            Self::Mesh(range) => {
                if range.soft_particle {
                    VfxDrawSegment::Soft
                } else {
                    VfxDrawSegment::Regular
                }
            }
            Self::Decal(..) => VfxDrawSegment::Decal,
        }
    }
}

fn preview_camera_depth_row(uniform: &CameraUniform) -> [f32; 4] {
    // camera_uniform builds a right-handed look-at view: its Z row is the
    // eye-to-target outward direction and the negative eye-space dot product.
    [
        uniform.view_dir[0],
        uniform.view_dir[1],
        uniform.view_dir[2],
        -(uniform.view_dir[0] * uniform.camera_position[0]
            + uniform.view_dir[1] * uniform.camera_position[1]
            + uniform.view_dir[2] * uniform.camera_position[2]),
    ]
}

fn document_sort_ranks(
    ranges: &[VfxDocumentSortRange],
    camera_depth_row: [f32; 4],
) -> Option<Vec<usize>> {
    let keys = ranges
        .iter()
        .map(|range| {
            crate::assets::avfx_sim::document_sort_key(
                range.position,
                camera_depth_row,
                range.soft_key_offset,
                range.registration_serial,
            )
        })
        .collect::<Vec<_>>();
    // The client's unordered-float tie behavior is not established. Avoid
    // inventing a total order for malformed/nonfinite source values.
    if keys.iter().any(|key| !key.is_finite()) {
        return None;
    }
    let mut indexes = (0..ranges.len()).collect::<Vec<_>>();
    indexes.sort_by(|&a, &b| keys[a].partial_cmp(&keys[b]).unwrap());
    let mut ranks = vec![0; ranges.len()];
    for (rank, index) in indexes.into_iter().enumerate() {
        ranks[index] = rank;
    }
    Some(ranks)
}

fn document_rank_for_order(
    order: Option<u64>,
    ranges: &[VfxDocumentSortRange],
    ranks: &[usize],
) -> Option<usize> {
    let order = order?;
    ranges
        .iter()
        .position(|range| (range.order_start..range.order_end).contains(&order))
        .map(|index| ranks[index])
}

fn vfx_draws(vfx: &VfxParticles, water: bool) -> Vec<VfxDrawItem> {
    let mut draws = Vec::with_capacity(
        vfx.draw_ranges.len()
            + vfx.polyline_draw_ranges.len()
            + vfx.mesh_draw_ranges.len()
            + vfx.decal_draw_ranges.len(),
    );
    draws.extend(vfx.draw_ranges.iter().copied().map(VfxDrawItem::Quad));
    draws.extend(
        vfx.polyline_draw_ranges
            .iter()
            .copied()
            .map(VfxDrawItem::Polyline),
    );
    draws.extend(vfx.mesh_draw_ranges.iter().copied().map(VfxDrawItem::Mesh));
    for &range in &vfx.decal_draw_ranges {
        if matches!(range.depth_type, 0 | 2) {
            draws.push(VfxDrawItem::Decal(range, DecalReceiver::Scene));
        }
        if water && matches!(range.depth_type, 1 | 2) {
            draws.push(VfxDrawItem::Decal(range, DecalReceiver::Water));
        }
    }
    draws
}

fn parallel_mask_cull_indices(range: &VfxDrawRange) -> &'static [usize] {
    if range.double_group.is_some() {
        &[1, 2]
    } else {
        match vfx_cull_index(range.cull_mode) {
            1 => &[1],
            2 => &[2],
            _ => &[0],
        }
    }
}

fn last_parallel_mask(
    batches: &[&VfxParticles],
    selected: Option<(usize, u32)>,
    row: [f32; 4],
) -> Option<(usize, VfxDrawRange)> {
    // Each bMP draw clears the entire target. Only the final writer survives.
    // Stage 12 key 0xfffff5 belongs to the chosen ParallelBlur Document.
    let mut draws: Vec<_> = batches.iter().enumerate().flat_map(|(i, batch)|
        batch.parallel_mask_ranges.iter().map(move |range| (i, VfxDrawItem::Quad(*range)))
    ).collect();
    if draws.is_empty() { return None; }
    let groups: Vec<_> = batches.iter().map(|b| b.document_sort_ranges.as_slice()).collect();
    sort_vfx_batches_by_stage(&mut draws, &groups, row, |i, item| {
        let document = item.draw_order().and_then(|order|
            groups[i].iter().find(|d| (d.order_start..d.order_end).contains(&order))
        );
        let selected_writer = document.is_some_and(|d| Some((i, d.registration_serial)) == selected);
        Some((12, 0xfffff4 + u32::from(selected_writer)))
    });
    match draws.pop() {
        Some((i, VfxDrawItem::Quad(range))) => Some((i, range)),
        _ => None,
    }
}

fn ordered_vfx_batches(batches: &[&VfxParticles], row: [f32; 4], water: bool) -> Vec<(usize, VfxDrawItem)> {
    let mut draws = Vec::new();
    for (i, b) in batches.iter().enumerate() {
        draws.extend(vfx_draws(b, water).into_iter().map(|item| (i, item)));
    }
    let groups: Vec<_> = batches
        .iter()
        .map(|b| b.document_sort_ranges.as_slice())
        .collect();
    sort_vfx_batches(&mut draws, &groups, row);
    draws
}

fn sort_vfx_batches(
    draws: &mut [(usize, VfxDrawItem)],
    groups: &[&[VfxDocumentSortRange]],
    row: [f32; 4],
) {
    sort_vfx_batches_by_stage(draws, groups, row, |_, item| item.scene_stage());
}

fn sort_vfx_batches_by_stage(
    draws: &mut [(usize, VfxDrawItem)],
    groups: &[&[VfxDocumentSortRange]],
    row: [f32; 4],
    scene_stage: impl Fn(usize, VfxDrawItem) -> Option<(u8, u32)>,
) {
    let mut ranges = Vec::new();
    let bases: Vec<_> = groups
        .iter()
        .map(|group| {
            let base = ranges.len();
            ranges.extend_from_slice(group);
            base
        })
        .collect();
    let ranks = document_sort_ranks(&ranges, row);
    let rank = |i: usize, item: VfxDrawItem| {
        document_rank_for_order(item.draw_order(), groups[i], &ranks.as_ref()?[bases[i]..])
    };
    if draws.iter().all(|&(i, item)| scene_stage(i, item).is_some()) {
        let complete = draws.iter().all(|&(i, item)| rank(i, item).is_some());
        draws.sort_by_cached_key(|&(i, item)| {
            (
                scene_stage(i, item),
                if complete { rank(i, item) } else { None },
                if matches!(item, VfxDrawItem::Decal(..)) {
                    0
                } else {
                    item.priority()
                },
                i,
                item.draw_order(),
            )
        });
    } else {
        draws.sort_by_key(|&(i, item)| (item.priority(), i, item.draw_order()));
    }
}

#[cfg(test)]
fn sort_vfx_draw_items(
    draws: &mut [VfxDrawItem],
    document_ranges: &[VfxDocumentSortRange],
    camera_depth_row: [f32; 4],
) {
    let mut indexed: Vec<_> = draws.iter().copied().map(|d| (0, d)).collect();
    sort_vfx_batches(&mut indexed, &[document_ranges], camera_depth_row);
    for (to, (_, from)) in draws.iter_mut().zip(indexed) {
        *to = from;
    }
}

#[cfg(test)]
mod document_sort_tests {
    use super::*;

    fn quad(order: u64, priority: i32) -> VfxDrawItem {
        VfxDrawItem::Quad(VfxDrawRange {
            draw_layer: 2,
            priority,
            draw_order: Some(order),
            last_draw_order: Some(order),
            blend_mode: VfxBlendMode::Blend,
            depth_mode: 0,
            cull_mode: 1,
            double_group: None,
            line_list: false,
            soft_particle: false,
            screen_copy: false,
            vertex_count: 6,
            group: 0,
            start: 0,
            count: 1,
        })
    }

    fn mesh(order: u64, priority: i32) -> VfxDrawItem {
        VfxDrawItem::Mesh(VfxMeshDrawRange {
            draw_layer: 2,
            priority,
            draw_order: Some(order),
            last_draw_order: Some(order),
            mesh: 0,
            morph_mesh: None,
            blend_mode: VfxBlendMode::Blend,
            depth_mode: 0,
            cull_mode: 1,
            soft_particle: false,
            screen_copy: false,
            group: 0,
            start: 0,
            count: 1,
        })
    }

    #[test]
    fn independent_batches_can_reuse_local_tickets_and_interleave_by_camera() {
        let doc = |order, z, serial| VfxDocumentSortRange {
            order_start: order,
            order_end: order + 1,
            position: [0., 0., z],
            soft_key_offset: 0.,
            registration_serial: serial,
        };
        let resident = [doc(0, 0., 1)];
        let action = [doc(0, -2., 2), doc(2, 2., 3)];
        let draw = |row| {
            let mut items = [(0, mesh(0, 9)), (1, quad(0, 2)), (1, quad(2, -5))];
            sort_vfx_batches(&mut items, &[&resident, &action], row);
            items.map(|(i, item)| (i, item.draw_order().unwrap()))
        };
        assert_eq!(draw([0., 0., 1., 0.]), [(1, 0), (0, 0), (1, 2)]);
        assert_eq!(draw([0., 0., -1., 0.]), [(1, 2), (0, 0), (1, 0)]);
    }

    #[test]
    fn camera_and_sko_order_documents_before_intra_document_priority() {
        let mut documents = [
            VfxDocumentSortRange {
                order_start: 0,
                order_end: 2,
                position: [0.0, 0.0, 1.0],
                soft_key_offset: 0.0,
                registration_serial: 1,
            },
            VfxDocumentSortRange {
                order_start: 3,
                order_end: 5,
                position: [0.0, 0.0, -1.0],
                soft_key_offset: 0.0,
                registration_serial: 2,
            },
        ];
        let input = [quad(0, -10), mesh(3, 10), mesh(1, 5), quad(4, -5)];
        let sorted = |row, documents: &[VfxDocumentSortRange]| {
            let mut draws = input;
            sort_vfx_draw_items(&mut draws, documents, row);
            draws.map(|item| item.draw_order().unwrap())
        };
        assert_eq!(sorted([0.0, 0.0, 1.0, 0.0], &documents), [4, 3, 0, 1]);
        assert_eq!(sorted([0.0, 0.0, -1.0, 0.0], &documents), [0, 1, 4, 3]);
        documents[1].soft_key_offset = 3.0;
        assert_eq!(sorted([0.0, 0.0, 1.0, 0.0], &documents), [0, 1, 4, 3]);
    }

    #[test]
    fn preview_camera_depth_row_reverses_document_order_with_yaw() {
        let front = camera_uniform(
            [0.0; 3],
            1.0,
            [128, 128],
            0.0,
            0.0,
            3.0,
            [0.0; 2],
            ModelRenderOptions::default(),
        );
        let back = camera_uniform(
            [0.0; 3],
            1.0,
            [128, 128],
            std::f32::consts::PI,
            0.0,
            3.0,
            [0.0; 2],
            ModelRenderOptions::default(),
        );
        let documents = [
            VfxDocumentSortRange {
                order_start: 0,
                order_end: 1,
                position: [0.0, 0.0, -1.0],
                soft_key_offset: 0.0,
                registration_serial: 1,
            },
            VfxDocumentSortRange {
                order_start: 2,
                order_end: 3,
                position: [0.0, 0.0, 1.0],
                soft_key_offset: 0.0,
                registration_serial: 2,
            },
        ];
        assert_eq!(
            document_sort_ranks(&documents, preview_camera_depth_row(&front)),
            Some(vec![0, 1])
        );
        assert_eq!(
            document_sort_ranks(&documents, preview_camera_depth_row(&back)),
            Some(vec![1, 0])
        );
    }
}

fn vfx_depth_state(depth_mode: usize) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Depth24Plus,
        // DsDt=false suppresses writes even when DsDw=true.
        depth_write_enabled: Some(depth_mode == 1),
        depth_compare: Some(if depth_mode == 2 {
            wgpu::CompareFunction::Always
        } else {
            wgpu::CompareFunction::LessEqual
        }),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

#[cfg(test)]
mod depth_state_tests {
    use super::*;

    #[test]
    fn normal_and_soft_particles_share_all_depth_modes() {
        let tested = vfx_depth_state(0);
        assert_eq!(tested.depth_compare, Some(wgpu::CompareFunction::LessEqual));
        assert_eq!(tested.depth_write_enabled, Some(false));

        let written = vfx_depth_state(1);
        assert_eq!(
            written.depth_compare,
            Some(wgpu::CompareFunction::LessEqual)
        );
        assert_eq!(written.depth_write_enabled, Some(true));

        let disabled = vfx_depth_state(2);
        assert_eq!(disabled.depth_compare, Some(wgpu::CompareFunction::Always));
        assert_eq!(disabled.depth_write_enabled, Some(false));
    }

    #[test]
    fn lazy_pipeline_keys_distinguish_blend_cull_lightshaft_and_samples() {
        use std::collections::HashSet;
        let mut keys = HashSet::new();
        for sample_count in [1u32, 4u32] {
            keys.insert(ModelPipelineKey::Outline { sample_count });
            for cull_backfaces in [false, true] {
                for blend in [
                    ModelPipelineBlend::Opaque,
                    ModelPipelineBlend::DitherDepth,
                    ModelPipelineBlend::Alpha,
                    ModelPipelineBlend::DitherAlpha,
                    ModelPipelineBlend::Multiply,
                    ModelPipelineBlend::Additive,
                ] {
                    keys.insert(ModelPipelineKey::Surface {
                        blend,
                        lightshaft: false,
                        cull_backfaces,
                        sample_count,
                    });
                }
                keys.insert(ModelPipelineKey::Surface {
                    blend: ModelPipelineBlend::Additive,
                    lightshaft: true,
                    cull_backfaces,
                    sample_count,
                });
            }
        }
        // 2 sample counts * (1 outline + 2 cull * 7 blends) = 30 distinct keys.
        assert_eq!(keys.len(), 30);
    }
}

fn vfx_scene_texture_layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn cube_texture_layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::Cube,
            multisampled: false,
        },
        count: None,
    }
}

fn vfx_scene_sampler_layout_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

/// 模型无关的 GPU 渲染上下文：device/queue、全部渲染管线、shader module、
/// bind group layout、相机 uniform 与后处理状态。创建代价集中在管线编译，
/// 应在同一渲染目标上跨模型复用；模型相关状态由 [`ModelRenderContext::create_model`]
/// 生成 [`ModelInstance`]，切换模型时只重建 instance。
pub struct ModelRenderContext {
    pub(crate) material_textures: std::sync::Mutex<SharedTextureCache>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    model_shader: Option<wgpu::ShaderModule>,
    model_pipeline_layout: wgpu::PipelineLayout,
    model_pipelines: HashMap<ModelPipelineKey, SurfacePipeline>,
    sky_textures: Option<environment::SkyTextures>,
    sky_pipelines: HashMap<(u32, bool), wgpu::RenderPipeline>,
    post_shader: Option<wgpu::ShaderModule>,
    post_pipeline_layout: wgpu::PipelineLayout,
    blur_pipeline: Option<SurfacePipeline>,
    compose_pipelines: HashMap<wgpu::TextureFormat, SurfacePipeline>,
    scene_effect_pipeline: Option<SurfacePipeline>,
    camera_buffer: wgpu::Buffer,
    bg_noise_table: [[u32; 4]; 128],
    camera_bind_group: wgpu::BindGroup,
    wave_field: Vec<f32>,
    visibility_buffer: wgpu::Buffer,
    visibility: Option<visibility::VisibilityPass>,
    point_shadow_pass: Option<point_shadow::PointShadowPass>,
    camera_layout: wgpu::BindGroupLayout,
    light_cameras: SceneLightCameras,
    material_bind_group_layout: wgpu::BindGroupLayout,
    surface_overlay_bind_group_layout: wgpu::BindGroupLayout,
    joint_bind_group_layout: wgpu::BindGroupLayout,
    neutral_dissolve: DissolveBuffers,
    post_sampler: wgpu::Sampler,
    compose_uniform_buffer: wgpu::Buffer,
    post_bind_group_layout: wgpu::BindGroupLayout,
    vfx_shader: Option<wgpu::ShaderModule>,
    vfx_pipeline_layout: wgpu::PipelineLayout,
    mirror_vfx: HashMap<VfxSoftPipelineKey, wgpu::RenderPipeline>,
    vfx_pipelines: HashMap<VfxSoftPipelineKey, wgpu::RenderPipeline>,
    parallel_mask_pipelines: HashMap<(VfxBlendMode, usize, bool), wgpu::RenderPipeline>,
    vfx_depth_copy_pipeline: Option<wgpu::RenderPipeline>,
    vfx_soft_pipeline_layout: wgpu::PipelineLayout,
    vfx_soft_pipelines: HashMap<VfxSoftPipelineKey, wgpu::RenderPipeline>,
    lens: Option<lens::LensPass>,
    custom_lut: Option<Arc<ColorLut>>,
    grade: Option<grading::GradePass>,
    temporal: lens::TemporalSequence,
    oit: Option<oit::Oit>,
    vertical_fog: Option<VerticalFogPass>,
    diffusion: Option<sss::Diffusion>,
    mirror: Option<planar_reflection::Mirror>,
    refraction: Option<RefractionPass>,
    refraction_captures: u64,
    water_receiver: Option<WaterDecalReceiver>,
    material_decals: Option<MaterialDecalPass>,
    vfx_decal_shader: Option<wgpu::ShaderModule>,
    vfx_decal_pipeline_layout: wgpu::PipelineLayout,
    vfx_decal_pipelines: HashMap<VfxBlendMode, wgpu::RenderPipeline>,
    vfx_bind_group_layout: wgpu::BindGroupLayout,
    vfx_scene_bind_group_layout: wgpu::BindGroupLayout,
    vfx_soft_depth_bind_group_layout: wgpu::BindGroupLayout,
    vfx_decal_bind_group_layout: wgpu::BindGroupLayout,
    vfx_decal_vertex_buffer: wgpu::Buffer,
    vfx_decal_index_buffer: wgpu::Buffer,
    vfx_reflection_cube_view: wgpu::TextureView,
    vfx_reflection_sampler: wgpu::Sampler,
    vfx_portrait_view: wgpu::TextureView,
    vfx_portrait_sampler: wgpu::Sampler,
    vfx_portrait_available: bool,
    post_process: Option<PostProcessState>,
    view_projection: [[f32; 4]; 4],
    surface_draws: Option<Vec<SurfaceDraw>>,
    format: wgpu::TextureFormat,
    msaa_samples: u32,
}

/// Identity of immutable GPU model content. The renderer cache owns these
/// entries; `ModelInstance` only references one and keeps per-entity state.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct ModelCacheKey {
    pub asset: crate::assets::AssetId,
    pub prepared: PreparedModelOptions,
    pub skeleton: Option<crate::assets::AssetId>,
}

/// Static GPU resources shared by every instance of the same prepared model.
pub(crate) struct GpuModelAsset {
    has_skin: bool,
    has_water_plane: bool,
    water_caustics: Option<wgpu::TextureView>,
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub draw_batches: Vec<DrawBatch>,
    lod_groups: Vec<ModelLodGroup>,
    pub material_bind_groups: Vec<MaterialBindings>,
    pub surface_overlay_bind_groups: Vec<wgpu::BindGroup>,
    pub joint_names: Vec<String>,
    pub mdl_preview_offsets: HashMap<String, [f32; 3]>,
    pub bounds_center: [f32; 3],
    pub bounds_radius: f32,
    pub(crate) textures: Vec<Arc<SharedTexture>>,
}

impl GpuModelAsset {
    pub(crate) fn geometry_bytes(&self) -> u64 {
        self.vertex_buffer.size() + self.index_buffer.size()
    }
}

/// Per-entity GPU state. Static geometry and materials are shared through
/// `asset`; transform, skinning, visibility and transparent sorting remain
/// instance-local because they change every frame.
pub struct ModelInstance {
    asset: Arc<GpuModelAsset>,
    world: glam::Mat4,
    surfaces_visible: bool,
    appearance: crate::scene::timeline::visual::Appearance,
    vertical_fog_gain: f32,
    transparent_index_buffer: wgpu::Buffer,
    bounds_center: [f32; 3],
    bounds_radius: f32,
    joint_buffer: wgpu::Buffer,
    joint_bind_group: wgpu::BindGroup,
    joint_palette: Vec<glam::Mat4>,
}

pub struct ModelRenderer {
    context: ModelRenderContext,
    instance: ModelInstance,
}

impl ModelRenderer {
    pub fn set_instance_world(&mut self, m:&[f32;16]) {self.instance.set_world(&self.context,m);}
    pub fn new<M: ModelRenderData + ?Sized>(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        model: &M,
    ) -> Self {
        Self::new_with_prepared_options(
            device,
            queue,
            format,
            model,
            PreparedModelOptions::default(),
        )
    }

    pub fn new_with_prepared_options<M: ModelRenderData + ?Sized>(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        model: &M,
        prepared_options: PreparedModelOptions,
    ) -> Self {
        let context = ModelRenderContext::new(device, queue, format);
        Self::from_context(context, model, prepared_options)
    }

    /// [`new_with_prepared_options`] 的骨架版：实例携带 rest pose 关节矩阵。
    pub fn new_with_skeleton_and_prepared_options<M: ModelRenderData + ?Sized>(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        model: &M,
        prepared_options: PreparedModelOptions,
        skeleton: Option<&crate::assets::ModelSkeleton>,
    ) -> Self {
        Self::new_with_skeleton_and_prepared_options_and_msaa(
            device,
            queue,
            format,
            model,
            prepared_options,
            skeleton,
            1,
        )
    }

    /// 骨架实例的 MSAA 变体。深度目标必须使用相同的采样数。
    pub fn new_with_skeleton_and_prepared_options_and_msaa<M: ModelRenderData + ?Sized>(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        model: &M,
        prepared_options: PreparedModelOptions,
        skeleton: Option<&crate::assets::ModelSkeleton>,
        msaa_samples: u32,
    ) -> Self {
        let context = ModelRenderContext::new_with_msaa(device, queue, format, msaa_samples);
        Self::from_context_with_skeleton(context, model, prepared_options, skeleton)
    }

    /// 在既有 context 上为 `model` 创建实例。复用调用方持有的管线与后处理
    /// 状态，避免跨模型切换时重复初始化设备与编译管线。
    pub fn from_context<M: ModelRenderData + ?Sized>(
        context: ModelRenderContext,
        model: &M,
        prepared_options: PreparedModelOptions,
    ) -> Self {
        let instance = context.create_model(model, prepared_options);
        Self { context, instance }
    }

    /// [`from_context`] 的骨架版。
    pub fn from_context_with_skeleton<M: ModelRenderData + ?Sized>(
        context: ModelRenderContext,
        model: &M,
        prepared_options: PreparedModelOptions,
        skeleton: Option<&crate::assets::ModelSkeleton>,
    ) -> Self {
        let instance = context.create_model_with_skeleton(model, prepared_options, skeleton);
        Self { context, instance }
    }

    pub fn context(&self) -> &ModelRenderContext {
        &self.context
    }

    /// 宿主创建共享深度附件时使用的采样数。
    pub fn msaa_samples(&self) -> u32 {
        self.context.msaa_samples()
    }

    /// Borrow a renderer's instance for a shared scene pass without rebuilding it.
    pub fn scene_parts(&mut self) -> (&mut ModelRenderContext, &ModelInstance) {
        (&mut self.context, &self.instance)
    }

    /// Set the reflection fallback for TR draws without a valid file cube.
    /// The view must be a filterable cube texture.
    pub fn set_vfx_reflection_provider(
        &mut self,
        cube_view: wgpu::TextureView,
        sampler: wgpu::Sampler,
    ) {
        self.context.set_vfx_reflection_provider(cube_view, sampler);
    }

    /// Provide the character portrait selected by TC1 `bUOS` (`-5`). Set this
    /// before creating the VFX particle batch so its group flags can enable
    /// the source.
    pub fn set_vfx_portrait_provider(
        &mut self,
        portrait_view: wgpu::TextureView,
        sampler: wgpu::Sampler,
    ) {
        self.context
            .set_vfx_portrait_provider(portrait_view, sampler);
    }

    /// 复用 context 同步替换当前模型实例：重建顶点/索引缓冲、绘制批次与
    /// 材质 bind group，不触碰设备、管线与后处理状态。
    pub fn set_model<M: ModelRenderData + ?Sized>(
        &mut self,
        model: &M,
        prepared_options: PreparedModelOptions,
    ) {
        self.instance = self.context.create_model(model, prepared_options);
    }

    /// [`set_model`] 的骨架版：joint 表与 storage buffer 随实例重建。
    pub fn set_model_with_skeleton<M: ModelRenderData + ?Sized>(
        &mut self,
        model: &M,
        prepared_options: PreparedModelOptions,
        skeleton: Option<&crate::assets::ModelSkeleton>,
    ) {
        self.instance = self
            .context
            .create_model_with_skeleton(model, prepared_options, skeleton);
    }

    pub fn update_materials<M: ModelRenderData + ?Sized>(&mut self, model: &M) {
        self.instance.update_materials(&self.context, model);
    }

    /// 实例 joint 名表（顶点 joints 槽位对应顺序；无骨架为空）。
    pub fn joint_names(&self) -> &[String] {
        self.instance.joint_names()
    }

    /// 覆盖实例 joint 矩阵（世界 × inverse(bind world)，数据层
    /// `joint_matrices`/`SkeletonInverseBindCache` 计算），立即生效于后续渲染。
    pub fn update_joint_matrices(&mut self, matrices: &[[f32; 16]]) {
        self.instance.update_joint_matrices(&self.context, matrices);
    }

    /// Advance and sample all VFX mounts against the preview offsets of this
    /// renderer's current model instance.
    pub fn update_weapon_vfx_particles(&self, particles: &mut WeaponVfxParticles, time: f32) {
        particles.advance_to(time);
        particles.update(&self.context, &self.instance, time);
    }

    pub fn create_weapon_vfx_particles(
        &self,
        data: &crate::assets::WeaponVfxAttachments,
    ) -> WeaponVfxParticles {
        self.context
            .create_weapon_vfx_particles(&self.instance, data)
    }

    pub fn binder_camera_snapshot(
        &self,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
    ) -> crate::assets::VfxBinderCameraSnapshot {
        self.context.binder_camera_snapshot(
            &self.instance,
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
        )
    }

    pub fn vfx_camera_view_snapshot(
        &self,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
    ) -> crate::assets::VfxCameraViewSnapshot {
        self.context.vfx_camera_view_snapshot(
            &self.instance,
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
        )
    }

    pub fn create_weapon_vfx_particles_with_camera(
        &self,
        data: &crate::assets::WeaponVfxAttachments,
        camera: crate::assets::VfxBinderCameraSnapshot,
    ) -> Result<WeaponVfxParticles, String> {
        self.context
            .create_weapon_vfx_particles_with_camera(&self.instance, data, camera)
    }

    pub fn set_weapon_vfx_camera(
        &self,
        particles: &mut WeaponVfxParticles,
        camera: crate::assets::VfxBinderCameraSnapshot,
    ) -> Result<(), String> {
        particles.set_camera(&self.instance, camera)
    }

    pub fn create_weapon_vfx_particles_with_camera_view(
        &self,
        data: &crate::assets::WeaponVfxAttachments,
        camera: crate::assets::VfxCameraViewSnapshot,
    ) -> Result<WeaponVfxParticles, String> {
        self.context
            .create_weapon_vfx_particles_with_camera_view(&self.instance, data, camera)
    }

    pub fn set_weapon_vfx_camera_view(
        &self,
        particles: &mut WeaponVfxParticles,
        camera: crate::assets::VfxCameraViewSnapshot,
    ) -> Result<(), String> {
        particles.set_camera_view(&self.instance, camera)
    }

    pub fn render_to(
        &mut self,
        target_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
        vfx: Option<&VfxParticles>,
    ) {
        self.render_to_with_overlays(target_view, depth_view, viewport, yaw, pitch, zoom, pan, options, vfx, &[], &[]);
    }

    pub fn render_to_with_overlays(
        &mut self,
        target_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
        vfx: Option<&VfxParticles>,
        auras: &[&WeaponVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) {
        self.context.render_scene(
            &[&self.instance],
            target_view,
            depth_view,
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
            vfx,
            auras,
            dissolves,
        );
    }

    pub fn device(&self) -> &wgpu::Device {
        self.context.device()
    }

    pub fn queue(&self) -> &wgpu::Queue {
        self.context.queue()
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.context.format()
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn hdr_scene_texture(&self) -> Option<&wgpu::Texture> {
        self.context.hdr_scene_texture()
    }
}

impl ModelRenderContext {
    /// Derive camera-binder inputs from exactly the spheres fitted by render_scene.
    pub fn scene_camera_snapshot(
        &self,
        instances: &[&ModelInstance],
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
    ) -> crate::assets::VfxCameraViewSnapshot {
        let (center, radius) = scene_bounds(instances);
        super::camera_uniform_and_vfx_view(center, radius, viewport, yaw, pitch, zoom, pan, options)
            .1
    }
    /// Minimum device limits for all model and VFX pipelines and their fixed
    /// capacity buffers. WebGPU devices expose requested limits, rather than
    /// every limit supported by the adapter.
    pub fn required_limits(adapter_limits: wgpu::Limits) -> wgpu::Limits {
        let texture_storage_limit = adapter_limits.max_storage_buffer_binding_size.min(wgpu::Limits::default().max_storage_buffer_binding_size);
        let mut limits = wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter_limits);
        // The decal layout also includes the mesh and Polyline bindings:
        // two storage bindings in VFX group 1, plus decal instances in group 2.
        // Model fallback additionally combines colorset, sphere, shadow and dissolve storage.
        limits.max_storage_buffers_per_shader_stage = 4;
        // The model tile matrix plus the two read-only screen-refraction snapshot textures
        // (HDR color + depth) use textureLoad without consuming sampled-texture slots.
        limits.max_storage_textures_per_shader_stage = 3;
        let largest_binding = JOINT_STORAGE_BUFFER_SIZE
            .max((Self::VFX_PARTICLE_CAPACITY * std::mem::size_of::<GpuVfxMeshInstance>()) as u64)
            .max(
                (Self::VFX_POLYLINE_VERTEX_CAPACITY * std::mem::size_of::<GpuVfxPolylineVertex>())
                    as u64,
            )
            .max((Self::VFX_PARTICLE_CAPACITY * std::mem::size_of::<GpuVfxDecalInstance>()) as u64);
        limits.max_storage_buffer_binding_size = largest_binding.max(texture_storage_limit);
        limits.max_sampled_textures_per_shader_stage = 16;
        limits.max_samplers_per_shader_stage = 16;
        limits.max_vertex_buffer_array_stride = 2_048;
        limits
    }

    /// Replace the fallback reflection cube used when TR has no file cube.
    pub fn set_vfx_reflection_provider(
        &mut self,
        cube_view: wgpu::TextureView,
        sampler: wgpu::Sampler,
    ) {
        self.vfx_reflection_cube_view = cube_view;
        self.vfx_reflection_sampler = sampler;
    }

    pub(crate) fn vfx_reflection_cube_view(&self) -> &wgpu::TextureView {
        &self.vfx_reflection_cube_view
    }

    pub fn set_vfx_portrait_provider(
        &mut self,
        portrait_view: wgpu::TextureView,
        sampler: wgpu::Sampler,
    ) {
        self.vfx_portrait_view = portrait_view;
        self.vfx_portrait_sampler = sampler;
        self.vfx_portrait_available = true;
    }

    pub(crate) fn vfx_portrait_available(&self) -> bool {
        self.vfx_portrait_available
    }

    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self::new_with_msaa(device, queue, format, 1)
    }

    /// 当前场景管线与 HDR 附件的采样数；宿主深度附件必须与之匹配。
    pub fn msaa_samples(&self) -> u32 {
        self.msaa_samples
    }

    /// MSAA 变体：`msaa_samples` 为场景 HDR 目标与全部场景管线的采样数
    /// （1 = 关闭，4 = 4x 多重采样，bloom/compose 前 resolve 到单采样纹理）。
    pub fn new_with_msaa(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        msaa_samples: u32,
    ) -> Self {
        let msaa_samples = if msaa_samples >= 3 { 4 } else { 1 };

        let camera_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weapon camera uniform"),
            size: std::mem::size_of::<CameraUniform>() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let visibility_buffer = visibility::buffer(&device, point_shadow::BUFFER_BYTES);
        let camera_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon camera bind group layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }, visibility::layout_entry()],
            });

        let camera_bind_group = visibility::camera_group(
            &device, &camera_bind_group_layout, &camera_buffer, &visibility_buffer,
        );

        let material_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon material bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 8,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 9,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 10,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 11,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 12,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::ReadOnly,
                            format: wgpu::TextureFormat::Rgba32Float,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 13,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 14,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 15,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 16,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 17,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 18,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 19,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 20,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 21,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 22,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 23,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 24,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 25,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 26,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 27,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 28,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 29,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 30,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 31, visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                        count: None,
                    },
                    cube_texture_layout_entry(32),
                    wgpu::BindGroupLayoutEntry {
                        binding: 33,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

        let neutral_dissolve = DissolveBuffers::new(&device, &queue, [None; 2], [0; 2], 0, None)
            .expect("neutral 1x1 Dissolve maps");
        let joint_bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model joint and Dissolve bind group layout"),
            entries: &dissolve::layout_entries(&device.limits()),
        });

        let surface_overlay_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model surface overlay bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2Array,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3, visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                        count: None,
                    },
                ],
            });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("weapon pipeline layout"),
            bind_group_layouts: &[
                Some(&camera_bind_group_layout),
                Some(&material_bind_group_layout),
                Some(&joint_bind_group_layout),
                Some(&surface_overlay_bind_group_layout),
            ],
            immediate_size: 0,
        });

        let post_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("HDR postprocess bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let post_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("weapon-bloom-pass pipeline layout"),
            bind_group_layouts: &[Some(&post_bind_group_layout)],
            immediate_size: 0,
        });

        // Model, sky, postprocess, and VFX shader modules and RenderPipelines
        // are compiled lazily on first draw of each variant to avoid stalling
        // the browser GPU process with dozens of unused pipelines at startup.
        // 每组粒子一个 bind group：0..4 TC1..TC4/TD，5 参数，6..10 sampler，
        // 11 网格实例 storage，12/13 TP，14 Polyline storage，15/16 TN。
        let vfx_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon vfx particle bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 6,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 7,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 8,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 9,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 10,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 11,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 12,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 13,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 14,
                        visibility: wgpu::ShaderStages::VERTEX,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 15,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 16,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    cube_texture_layout_entry(17),
                    vfx_scene_sampler_layout_entry(18),
                ],
            });
        let vfx_scene_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon vfx scene-copy bind group layout"),
                entries: &[
                    vfx_scene_texture_layout_entry(2),
                    vfx_scene_texture_layout_entry(3),
                    cube_texture_layout_entry(4),
                    vfx_scene_sampler_layout_entry(5),
                    vfx_scene_texture_layout_entry(6),
                    vfx_scene_sampler_layout_entry(7),
                ],
            });
        let vfx_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("weapon vfx particle pipeline layout"),
            bind_group_layouts: &[
                Some(&camera_bind_group_layout),
                Some(&vfx_bind_group_layout),
                Some(&vfx_scene_bind_group_layout),
            ],
            immediate_size: 0,
        });
        let vfx_soft_depth_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon vfx soft-particle depth bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: if msaa_samples > 1 { 1 } else { 0 },
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: msaa_samples > 1,
                        },
                        count: None,
                    },
                    vfx_scene_texture_layout_entry(2),
                    vfx_scene_texture_layout_entry(3),
                    cube_texture_layout_entry(4),
                    vfx_scene_sampler_layout_entry(5),
                    vfx_scene_texture_layout_entry(6),
                    vfx_scene_sampler_layout_entry(7),
                ],
            });
        let vfx_soft_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("weapon vfx soft-particle pipeline layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&vfx_bind_group_layout),
                    Some(&vfx_soft_depth_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let vfx_decal_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("weapon vfx decal projection bind group layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: msaa_samples > 1,
                        },
                        count: None,
                    },
                    vfx_scene_texture_layout_entry(2),
                    vfx_scene_texture_layout_entry(3),
                    cube_texture_layout_entry(4),
                    vfx_scene_sampler_layout_entry(5),
                    vfx_scene_texture_layout_entry(6),
                    vfx_scene_sampler_layout_entry(7),
                    wgpu::BindGroupLayoutEntry {
                        binding: 8, visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Depth,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: msaa_samples > 1,
                        },
                        count: None,
                    },
                ],
            });
        let vfx_decal_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("weapon vfx decal pipeline layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&vfx_bind_group_layout),
                    Some(&vfx_decal_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let vfx_decal_vertex_buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("weapon vfx decal cube vertices"),
                contents: bytemuck::cast_slice(&VFX_DECAL_CUBE_VERTICES),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let vfx_decal_index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("weapon vfx decal cube indices"),
            contents: bytemuck::cast_slice(&VFX_DECAL_CUBE_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });
        // Keep a deterministic cube for TR draws without a valid file cube or
        // an application-supplied scene reflection provider.
        let reflection_cube_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("weapon vfx preview reflection cube"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let reflection_faces: [[u8; 4]; 6] = [
            [180, 120, 96, 255],
            [72, 104, 160, 255],
            [112, 156, 208, 255],
            [28, 36, 56, 255],
            [128, 144, 176, 255],
            [52, 68, 92, 255],
        ];
        for (layer, face) in reflection_faces.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &reflection_cube_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                face,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: None,
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
        }
        let vfx_reflection_cube_view =
            reflection_cube_texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some("weapon vfx preview reflection cube view"),
                dimension: Some(wgpu::TextureViewDimension::Cube),
                ..Default::default()
            });
        let vfx_reflection_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("weapon vfx reflection cube sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let portrait_fallback = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("weapon vfx portrait fallback"),
            size: wgpu::Extent3d {
                width: 1,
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
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &portrait_fallback,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &[255, 255, 255, 255],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: None,
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let vfx_portrait_view = portrait_fallback.create_view(&Default::default());
        let vfx_portrait_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("weapon vfx portrait sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let post_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("weapon postprocess sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });
        let compose_uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("weapon compose uniform"),
            contents: bytemuck::bytes_of(&PostUniform {
                params: compose_post_params(DEFAULT_BLOOM_STRENGTH, format),
                mask: [0.; 4],
                filter: [0.; 4],
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        Self {
            device,
            queue,
            model_shader: None,
            model_pipeline_layout: pipeline_layout,
            model_pipelines: HashMap::new(),
            sky_textures: None,
            sky_pipelines: HashMap::new(),
            post_shader: None,
            post_pipeline_layout,
            blur_pipeline: None,
            compose_pipelines: HashMap::new(),
            scene_effect_pipeline: None,
            camera_buffer,
            bg_noise_table: CLIENT_BG_NOISE,
            camera_bind_group,
            wave_field: Vec::new(),
            visibility_buffer,
            visibility: None,
            point_shadow_pass: None,
            camera_layout: camera_bind_group_layout,
            light_cameras: SceneLightCameras::default(),
            material_textures: Default::default(),
            material_bind_group_layout,
            surface_overlay_bind_group_layout,
            joint_bind_group_layout,
            neutral_dissolve,
            post_sampler,
            compose_uniform_buffer,
            post_bind_group_layout,
            vfx_shader: None,
            vfx_pipeline_layout,
            mirror_vfx: HashMap::new(),
            vfx_pipelines: HashMap::new(),
            parallel_mask_pipelines: HashMap::new(),
            vfx_depth_copy_pipeline: None,
            vfx_soft_pipeline_layout,
            vfx_soft_pipelines: HashMap::new(),
            lens: None,
            grade: None,
            custom_lut: None,
            temporal: Default::default(),
            vertical_fog: None,
            diffusion: None,
            mirror: None,
            oit: None,
            refraction: None,
            refraction_captures: 0,
            water_receiver: None,
            material_decals: None,
            vfx_decal_shader: None,
            vfx_decal_pipeline_layout,
            vfx_decal_pipelines: HashMap::new(),
            vfx_bind_group_layout,
            vfx_scene_bind_group_layout,
            vfx_soft_depth_bind_group_layout,
            vfx_decal_bind_group_layout,
            vfx_decal_vertex_buffer,
            vfx_decal_index_buffer,
            vfx_reflection_cube_view,
            vfx_reflection_sampler,
            vfx_portrait_view,
            vfx_portrait_sampler,
            vfx_portrait_available: false,
            post_process: None,
            view_projection: glam::Mat4::IDENTITY.to_cols_array_2d(),
            surface_draws: None,
            format,
            msaa_samples,
        }
    }

    /// 为 `model` 同步创建 GPU 实例：展平几何、上传顶点/索引缓冲并构建全部
    /// 材质 bind group（批次间共享去重纹理，缓存随实例生命周期）。只使用
    /// context 中的 device/queue 与 bind group layout，不编译任何管线，
    /// 可重复调用来切换模型。
    pub fn create_model<M: ModelRenderData + ?Sized>(
        &self,
        model: &M,
        prepared_options: PreparedModelOptions,
    ) -> ModelInstance {
        self.create_model_with_skeleton(model, prepared_options, None)
    }

    /// [`ModelRenderContext::create_model`] 的骨架版：`skeleton` 为 Some 时
    /// 构建实例 joint 表（全部渲染 mesh bone_table 名并集，按名→骨骼索引），
    /// 顶点 blend 索引重映射为实例 joint 下标，预分配 joint storage buffer 并
    /// 上传展示 rest pose 关节矩阵（world × inverse(bind world)，含角色体型缩放）。
    /// 无骨架时 joint 数 0，shader 走原路径。bone storage 上限 256 个 mat4，
    /// 超出截断并记日志。材质更新（`ModelInstance::update_materials`）只重建
    /// group(1)，joint 绑定在 group(2) 不受影响。
    pub fn create_model_with_skeleton<M: ModelRenderData + ?Sized>(
        &self,
        model: &M,
        prepared_options: PreparedModelOptions,
        skeleton: Option<&crate::assets::ModelSkeleton>,
    ) -> ModelInstance {
        let asset = self.create_model_asset(model, prepared_options, skeleton);
        ModelInstance::from_asset(self, asset, skeleton)
    }

    /// Create only the immutable GPU model content. Renderer asset caches keep
    /// the returned handle and create cheap per-entity instances from it.
    pub(crate) fn create_model_asset<M: ModelRenderData + ?Sized>(
        &self,
        model: &M,
        prepared_options: PreparedModelOptions,
        skeleton: Option<&crate::assets::ModelSkeleton>,
    ) -> Arc<GpuModelAsset> {
        self.create_model_asset_with_texture_ids(model, prepared_options, skeleton, None)
    }

    pub(crate) fn create_model_asset_with_texture_ids<M: ModelRenderData + ?Sized>(
        &self,
        model: &M,
        prepared_options: PreparedModelOptions,
        skeleton: Option<&crate::assets::ModelSkeleton>,
        precomputed_texture_ids: Option<&[crate::assets::AssetId]>,
    ) -> Arc<GpuModelAsset> {
        let FlattenedModel {
            vertices,
            indices,
            draw_batches,
            lod_groups,
            joint_names,
            mdl_preview_offsets,
        } = flatten_model_with_options_and_skeleton(model, prepared_options, skeleton);
        let (bounds_center, bounds_radius) = gpu_vertices_bounds(&vertices)
            .unwrap_or((model.bounds().center, model.bounds().radius));
        let vertex_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("weapon vertex buffer"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let index_buffer = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("weapon index buffer"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        let (material_bind_groups, surface_overlay_bind_groups, textures, water_caustics) = create_material_bind_groups(
            &self.device,
            &self.queue,
            &self.material_bind_group_layout,
            &self.surface_overlay_bind_group_layout,
            model,
            &draw_batches,
            &mut self.material_textures.lock().unwrap(),
            precomputed_texture_ids,
        );
        Arc::new(GpuModelAsset {
            has_skin: draw_batches.iter().any(sss::skin),
            has_water_plane: draw_batches.iter().any(|b| b.water_plane.is_some()),
            water_caustics,
            vertex_buffer,
            index_buffer,
            draw_batches,
            lod_groups,
            material_bind_groups,
            surface_overlay_bind_groups,
            joint_names,
            mdl_preview_offsets,
            bounds_center,
            bounds_radius,
            textures,
        })
    }

    /// 预分配 joint storage buffer（STORAGE|COPY_DST，头 + 256×64B）并构建
    /// group(2) bind group。有骨架时上传 rest pose 关节矩阵；无骨架 joint 数 0。
    pub(crate) fn create_joint_binding(
        &self,
        skeleton: Option<&crate::assets::ModelSkeleton>,
        joint_names: &[String],
    ) -> (wgpu::Buffer, wgpu::BindGroup, Vec<glam::Mat4>) {
        let joint_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model joint storage buffer"),
            size: JOINT_STORAGE_BUFFER_SIZE,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let joint_count = match skeleton {
            Some(_) => joint_names.len().min(MAX_JOINTS),
            None => 0,
        };
        if joint_names.len() > MAX_JOINTS {
            eprintln!(
                "model skinning: joint table truncated from {} to {MAX_JOINTS}",
                joint_names.len()
            );
        }
        self.queue.write_buffer(
            &joint_buffer,
            0,
            bytemuck::bytes_of(&JointStorageHeader {
                count: joint_count as u32,
                lightshaft: [0xffffff, 1f32.to_bits(), 0],
                world: crate::assets::IDENTITY_MAT4,
                plate_edge: [[0.; 4]; 3],
                modulation: [1.; 4],
                bg_environment: [1., 0., 1., 1.],
                crystal_emission: [0.; 4],
                crystal_gain: [1., 0., 0., 0.],
                face_paint_uv: [1., 1., 0., 0.],
                wrinkle_weights: [[0.; 4]; 3],
            }),
        );
        let palette = if let Some(skeleton) = skeleton.filter(|_| joint_count > 0) {
            // 展示用 rest pose（含 RGSP 体型缩放）；inverse bind 仍按原始 rest
            // （SkeletonInverseBindCache 内部用 SkeletonPose::rest_pose）。
            let rest_pose = skeleton.scaled_rest_pose();
            let matrices = crate::assets::joint_matrices(
                skeleton,
                &rest_pose,
                &joint_names[..joint_count],
            );
            self.queue.write_buffer(
                &joint_buffer,
                JOINT_STORAGE_HEADER_SIZE,
                bytemuck::cast_slice(&matrices),
            );
            matrices.iter().map(glam::Mat4::from_cols_array).collect()
        } else { Vec::new() };
        let joint_bind_group = self.neutral_dissolve.bind(self, &joint_buffer);
        (joint_buffer, joint_bind_group, palette)
    }

    pub(super) fn ensure_model_shader(&mut self) {
        if self.model_shader.is_none() {
            self.model_shader = Some(self.device.create_shader_module(
                wgpu::ShaderModuleDescriptor {
                    label: Some("model shader"),
                    source: wgpu::ShaderSource::Wgsl(dissolve::model_shader(&self.device).into()),
                },
            ));
        }
    }

    pub(super) fn ensure_post_shader(&mut self) {
        if self.post_shader.is_none() {
            self.post_shader = Some(self.device.create_shader_module(
                wgpu::ShaderModuleDescriptor {
                    label: Some("model postprocess shader"),
                    source: wgpu::ShaderSource::Wgsl(
                        include_str!(concat!(env!("OUT_DIR"), "/postprocess.wgsl")).into(),
                    ),
                },
            ));
        }
    }

    fn ensure_model_pipeline(&mut self, key: ModelPipelineKey) {
        if self.model_pipelines.contains_key(&key) {
            return;
        }
        self.ensure_model_shader();
        let shader = self.model_shader.as_ref().expect("model shader initialized");
        let pipeline = match key {
            ModelPipelineKey::Surface {
                blend,
                lightshaft,
                cull_backfaces,
                sample_count,
            } => {
                if lightshaft {
                    create_model_pipeline_with_fragment_entry(
                        &self.device,
                        shader,
                        &self.model_pipeline_layout,
                        key.label(),
                        blend,
                        "fs_lightshaft",
                        cull_backfaces,
                        sample_count,
                    )
                } else {
                    create_model_pipeline(
                        &self.device,
                        shader,
                        &self.model_pipeline_layout,
                        key.label(),
                        blend,
                        cull_backfaces,
                        sample_count,
                    )
                }
            }
            ModelPipelineKey::Outline { sample_count } => create_outline_pipeline(
                &self.device,
                shader,
                &self.model_pipeline_layout,
                key.label(),
                sample_count,
            ),
        };
        self.model_pipelines.insert(key, pipeline);
    }

    fn ensure_sky_pipeline(&mut self, options: ModelRenderOptions) {
        let textured = self.sky_layers(options).is_some();
        let samples = self.msaa_samples;
        if self.sky_pipelines.contains_key(&(samples, textured)) {
            return;
        }
        self.ensure_model_shader();
        let shader = self.model_shader.as_ref().expect("model shader initialized");
        let pipeline = create_sky_pipeline(&self.device, shader, &self.camera_layout, self.sky_layers(options).map(|s| &s.layout), samples);
        self.sky_pipelines.insert((samples, textured), pipeline);
    }

    fn ensure_blur_pipeline(&mut self) {
        if self.blur_pipeline.is_some() {
            return;
        }
        self.ensure_post_shader();
        let post_shader = self.post_shader.as_ref().expect("post shader initialized");
        self.blur_pipeline = Some(create_post_pipeline(
            &self.device,
            post_shader,
            &self.post_pipeline_layout,
            "weapon-bloom-pass pipeline",
            "blur_fs",
            POST_FORMAT,
        ));
    }

    fn ensure_compose_pipeline(&mut self) {
        let format = self.format;
        if self.compose_pipelines.contains_key(&format) {
            return;
        }
        self.ensure_post_shader();
        let post_shader = self.post_shader.as_ref().expect("post shader initialized");
        let pipeline = create_post_pipeline(
            &self.device,
            post_shader,
            &self.post_pipeline_layout,
            "weapon compose pipeline",
            "compose_fs",
            format,
        );
        self.compose_pipelines.insert(format, pipeline);
    }

    fn ensure_scene_effect_pipeline(&mut self) {
        if self.scene_effect_pipeline.is_some() {
            return;
        }
        self.ensure_post_shader();
        let post_shader = self.post_shader.as_ref().expect("post shader initialized");
        self.scene_effect_pipeline = Some(create_post_pipeline(
            &self.device,
            post_shader,
            &self.post_pipeline_layout,
            "AVFX screen effect",
            "scene_effect_fs",
            POST_FORMAT,
        ));
    }

    fn transparent_pipeline_key(
        batch: &DrawBatch,
        options: ModelRenderOptions,
        dithered: bool,
        sample_count: u32,
    ) -> ModelPipelineKey {
        let cull_backfaces = !batch.render_backfaces();
        let blend = if oit::eligible(batch, options) {
            ModelPipelineBlend::Weighted
        } else if batch.pass() == PreparedRenderPass::Glass {
            if batch.uses_additive_glass_pipeline(options.glass_blend_mode) {
                ModelPipelineBlend::Additive
            } else if dithered {
                ModelPipelineBlend::DitherAlpha
            } else {
                ModelPipelineBlend::Alpha
            }
        } else if batch.prepared_material.shader_family
            == MaterialShaderFamily::CharacterOcclusion
        {
            ModelPipelineBlend::Multiply
        } else if dithered {
            ModelPipelineBlend::DitherAlpha
        } else {
            ModelPipelineBlend::Alpha
        };
        ModelPipelineKey::Surface {
            blend,
            lightshaft: false,
            cull_backfaces,
            sample_count,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_scene_pipelines(
        &mut self,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        sorted_transparent: &SortedSceneTransparentDraws,
        options: ModelRenderOptions,
        has_material_decals: bool,
        has_refraction: bool,
        has_filters: bool,
        grade_enabled: bool,
    ) {
        let sample_count = self.msaa_samples;
        if options.weather.is_some() && options.background_color.is_none() {
            self.ensure_sky_pipeline(options);
        }
        let dedicated_lightshaft = lightshaft_uses_dedicated_pipeline(options.debug_mode);
        for (index, &instance) in instances.iter().enumerate() {
            if !instance.surfaces_visible
                || instance.asset.index_buffer.size() == 0
                || instance.asset.vertex_buffer.size() == 0
            {
                continue;
            }
            for batch in instance.batches_for_lod(&lods[index]) {
                let cull_backfaces = !batch.render_backfaces();
                if options.debug_mode == ModelDebugMode::Final && batch.uses_outline_pass() {
                    self.ensure_model_pipeline(ModelPipelineKey::Outline { sample_count });
                }
                match batch.pass() {
                    PreparedRenderPass::Opaque | PreparedRenderPass::Cutout => {
                        if !(has_material_decals && receives_material_decals(batch)) {
                            self.ensure_model_pipeline(ModelPipelineKey::Surface {
                                blend: ModelPipelineBlend::Opaque,
                                lightshaft: false,
                                cull_backfaces,
                                sample_count,
                            });
                        }
                    }
                    pass if pass.uses_additive_pipeline() => {
                        self.ensure_model_pipeline(ModelPipelineKey::Surface {
                            blend: ModelPipelineBlend::Additive,
                            lightshaft: dedicated_lightshaft,
                            cull_backfaces,
                            sample_count,
                        });
                    }
                    _ => {}
                }
                if options.dither_depth_prepass && batch.uses_dither_depth_prepass() {
                    self.ensure_model_pipeline(ModelPipelineKey::Surface {
                        blend: ModelPipelineBlend::DitherDepth,
                        lightshaft: false,
                        cull_backfaces,
                        sample_count,
                    });
                }
            }
        }
        for draw in &sorted_transparent.draws {
            let Some(instance) = instances.get(draw.instance_index) else {
                continue;
            };
            if !instance.surfaces_visible {
                continue;
            }
            let Some(batch) = instance.asset.draw_batches.get(draw.batch_index) else {
                continue;
            };
            let dithered = options.dither_depth_prepass && batch.uses_dither_depth_prepass();
            if has_refraction && refraction::uses_screen_refraction(batch, options) {
                self.ensure_model_shader();
                let shader = self.model_shader.as_ref().expect("model shader initialized");
                self.refraction
                    .as_mut()
                    .expect("refraction pass initialized")
                    .ensure_pipeline(&self.device, shader, batch, dithered, sample_count);
            } else {
                let key = Self::transparent_pipeline_key(batch, options, dithered, sample_count);
                self.ensure_model_pipeline(key);
            }
        }
        if has_filters {
            self.ensure_scene_effect_pipeline();
        }
        self.ensure_blur_pipeline();
        if !grade_enabled {
            self.ensure_compose_pipeline();
        }
    }

    fn ensure_vfx_shader(&mut self) {
        if self.vfx_shader.is_none() {
            self.vfx_shader = Some(self.device.create_shader_module(
                wgpu::ShaderModuleDescriptor {
                    label: Some("weapon vfx particle shader"),
                    source: wgpu::ShaderSource::Wgsl(
                        include_str!(concat!(env!("OUT_DIR"), "/vfx.wgsl")).into(),
                    ),
                },
            ));
        }
    }

    fn ensure_vfx_depth_copy_pipeline(&mut self) {
        if self.vfx_depth_copy_pipeline.is_some() {
            return;
        }
        self.ensure_vfx_shader();
        let vfx_shader = self.vfx_shader.as_ref().unwrap();
        self.vfx_depth_copy_pipeline = Some(self.device.create_render_pipeline(
            &wgpu::RenderPipelineDescriptor {
                label: Some("weapon VFX soft depth snapshot pipeline"),
                layout: Some(&self.vfx_soft_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: vfx_shader,
                    entry_point: Some("vs_depth_copy"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: vfx_shader,
                    entry_point: Some(if self.msaa_samples > 1 {
                        "fs_depth_copy_4x"
                    } else {
                        "fs_depth_copy_1x"
                    }),
                    targets: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth24Plus,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: self.msaa_samples,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            },
        ));
    }

    fn prepare_vfx_pipelines(&mut self, vfx: &VfxParticles, mirror: bool) {
        let mut standard = Vec::new();
        let mut soft = Vec::new();
        let mut decals = Vec::new();

        for range in &vfx.draw_ranges {
            let geometry = if range.line_list {
                VfxSoftGeometry::Line
            } else {
                VfxSoftGeometry::Quad
            };
            let single_cull = if range.line_list {
                0
            } else {
                vfx_cull_index(range.cull_mode)
            };
            let culls: &[usize] = if !range.line_list && range.double_group.is_some() {
                &[1, 2]
            } else {
                std::slice::from_ref(&single_cull)
            };
            let target = if range.soft_particle { &mut soft } else { &mut standard };
            for &cull_index in culls {
                target.push(VfxSoftPipelineKey {
                    geometry,
                    blend_mode: range.blend_mode,
                    cull_index,
                    depth_mode: range.depth_mode,
                });
            }
        }
        for range in &vfx.polyline_draw_ranges {
            let target = if range.soft_particle { &mut soft } else { &mut standard };
            target.push(VfxSoftPipelineKey {
                geometry: VfxSoftGeometry::Polyline,
                blend_mode: range.blend_mode,
                cull_index: vfx_cull_index(range.cull_mode),
                depth_mode: range.depth_mode,
            });
        }
        for range in &vfx.mesh_draw_ranges {
            let single_cull = vfx_cull_index(range.cull_mode);
            let culls: &[usize] = if range.cull_mode == 3 {
                &[1, 2]
            } else {
                std::slice::from_ref(&single_cull)
            };
            let target = if range.soft_particle { &mut soft } else { &mut standard };
            for &cull_index in culls {
                target.push(VfxSoftPipelineKey {
                    geometry: VfxSoftGeometry::Mesh { morph: range.morph_mesh.is_some() },
                    blend_mode: range.blend_mode,
                    cull_index,
                    depth_mode: range.depth_mode,
                });
            }
        }
        for range in &vfx.decal_draw_ranges {
            decals.push(range.blend_mode);
        }

        if !standard.is_empty() || !soft.is_empty() {
            self.ensure_vfx_shader();
        }
        if mirror {
            for &key in standard.iter().chain(&soft) {
                if !self.mirror_vfx.contains_key(&key) {
                    let pipeline = self.create_vfx_pipeline_for_key(key, false, true);
                    self.mirror_vfx.insert(key, pipeline);
                }
            }
        }
        for key in standard {
            if !self.vfx_pipelines.contains_key(&key) {
                let pipeline = self.create_vfx_pipeline_for_key(key, false, false);
                self.vfx_pipelines.insert(key, pipeline);
            }
        }
        for key in soft {
            if !self.vfx_soft_pipelines.contains_key(&key) {
                let pipeline = self.create_vfx_pipeline_for_key(key, true, false);
                self.vfx_soft_pipelines.insert(key, pipeline);
            }
        }
        if !decals.is_empty() {
            if self.vfx_decal_shader.is_none() {
                let src = if self.msaa_samples > 1 {
                    include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_4x.wgsl"))
                } else {
                    include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_1x.wgsl"))
                };
                self.vfx_decal_shader = Some(self.device.create_shader_module(
                    wgpu::ShaderModuleDescriptor {
                        label: Some("weapon vfx decal shader"),
                        source: wgpu::ShaderSource::Wgsl(src.into()),
                    },
                ));
            }
            for blend_mode in decals {
                if !self.vfx_decal_pipelines.contains_key(&blend_mode) {
                    let shader = self.vfx_decal_shader.as_ref().unwrap();
                    let pipeline = self.device.create_render_pipeline(
                        &wgpu::RenderPipelineDescriptor {
                            label: Some(&format!("weapon vfx decal pipeline ({blend_mode:?})")),
                            layout: Some(&self.vfx_decal_pipeline_layout),
                            vertex: wgpu::VertexState {
                                module: shader,
                                entry_point: Some("vs_decal"),
                                buffers: &[GpuVfxDecalVertex::LAYOUT],
                                compilation_options: wgpu::PipelineCompilationOptions::default(),
                            },
                            fragment: Some(wgpu::FragmentState {
                                module: shader,
                                entry_point: Some(blend_mode.decal_fragment_entry()),
                                targets: &[Some(wgpu::ColorTargetState {
                                    format: POST_FORMAT,
                                    blend: blend_mode.blend_state(),
                                    write_mask: wgpu::ColorWrites::ALL,
                                })],
                                compilation_options: wgpu::PipelineCompilationOptions::default(),
                            }),
                            primitive: wgpu::PrimitiveState {
                                topology: wgpu::PrimitiveTopology::TriangleList,
                                cull_mode: Some(wgpu::Face::Back),
                                ..Default::default()
                            },
                            depth_stencil: None,
                            multisample: wgpu::MultisampleState {
                                count: self.msaa_samples,
                                ..Default::default()
                            },
                            multiview_mask: None,
                            cache: None,
                        },
                    );
                    self.vfx_decal_pipelines.insert(blend_mode, pipeline);
                }
            }
        }
    }

    fn prepare_parallel_mask_pipeline(&mut self, mode: VfxBlendMode, cull: usize, screen_copy: bool) {
        if self.parallel_mask_pipelines.contains_key(&(mode, cull, screen_copy)) {
            return;
        }
        self.ensure_vfx_shader();
        let shader = self.vfx_shader.as_ref().unwrap();
        let mut blend = mode.blend_state();
        if let Some(blend) = &mut blend {
            // 0x1403881bf: stage > 8 accumulates source alpha. Add and
            // Screen preserve the existing alpha (0x140388138/162).
            blend.alpha = if screen_copy || matches!(mode, VfxBlendMode::Add | VfxBlendMode::Screen) {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent::OVER
            };
        }
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("AVFX parallel blur mask Quad"),
            layout: Some(&self.vfx_pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_parallel_mask"),
                buffers: &[GpuVfxQuad::LAYOUT],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(mode.fragment_entry()),
                targets: &[Some(wgpu::ColorTargetState {
                    format: POST_FORMAT,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: match cull {
                    1 => Some(wgpu::Face::Front),
                    2 => Some(wgpu::Face::Back),
                    _ => None,
                },
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        self.parallel_mask_pipelines.insert((mode, cull, screen_copy), pipeline);
    }

    fn draw_parallel_mask(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scene_textures: &wgpu::BindGroup,
        batch: &VfxParticles,
        range: VfxDrawRange,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("AVFX parallel blur mask"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.camera_bind_group, &[]);
        pass.set_bind_group(1, &batch.bind_groups[range.group], &[]);
        pass.set_bind_group(2, scene_textures, &[]);
        pass.set_vertex_buffer(0, batch.instance_slice());
        for &cull in parallel_mask_cull_indices(&range) {
            pass.set_pipeline(&self.parallel_mask_pipelines[&(range.blend_mode, cull, range.screen_copy)]);
            pass.draw(0..6, range.start..range.start + 1);
        }
    }

    fn create_vfx_pipeline_for_key(
        &self,
        key: VfxSoftPipelineKey,
        soft: bool,
        mirror: bool,
    ) -> wgpu::RenderPipeline {
        let quad_buffers = [GpuVfxQuad::LAYOUT];
        let mesh_buffers = [GpuVfxMeshVertex::LAYOUT, GpuVfxMeshVertex::MORPH_LAYOUT];
        let (vertex_entry, buffers, topology) = match key.geometry {
            VfxSoftGeometry::Quad => (
                "vs_main",
                &quad_buffers[..],
                wgpu::PrimitiveTopology::TriangleList,
            ),
            VfxSoftGeometry::Line => (
                "vs_main",
                &quad_buffers[..],
                wgpu::PrimitiveTopology::LineList,
            ),
            VfxSoftGeometry::Polyline => (
                "vs_polyline",
                &[][..],
                wgpu::PrimitiveTopology::TriangleList,
            ),
            VfxSoftGeometry::Mesh { morph } => (
                if morph { "vs_morph_mesh" } else { "vs_mesh" },
                &mesh_buffers[..if morph { 2 } else { 1 }],
                wgpu::PrimitiveTopology::TriangleList,
            ),
        };
        let cull_mode = match key.cull_index {
            1 => Some(wgpu::Face::Front),
            2 => Some(wgpu::Face::Back),
            _ => None,
        };
        let vfx_shader = self.vfx_shader.as_ref().expect("vfx shader initialized");
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(&format!(
                    "weapon VFX {}pipeline {key:?}",
                    if soft { "soft " } else { "" }
                )),
                layout: Some(if soft {
                    &self.vfx_soft_pipeline_layout
                } else {
                    &self.vfx_pipeline_layout
                }),
                vertex: wgpu::VertexState {
                    module: vfx_shader,
                    entry_point: Some(vertex_entry),
                    buffers,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: vfx_shader,
                    entry_point: Some(if soft {
                        key.blend_mode.soft_fragment_entry(self.msaa_samples > 1)
                    } else {
                        key.blend_mode.fragment_entry()
                    }),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: POST_FORMAT,
                        blend: key.blend_mode.blend_state(),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    front_face: if mirror { wgpu::FrontFace::Cw } else { wgpu::FrontFace::Ccw },
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(vfx_depth_state(key.depth_mode)),
                multisample: wgpu::MultisampleState {
                    count: if mirror { 1 } else { self.msaa_samples },
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
    }

    fn vfx_pipeline(&self, key: VfxSoftPipelineKey, soft: bool, mirror: bool) -> &wgpu::RenderPipeline {
        let map = if mirror { &self.mirror_vfx } else if soft {
            &self.vfx_soft_pipelines
        } else {
            &self.vfx_pipelines
        };
        map.get(&key)
            .expect("VFX pipelines are prepared before rendering")
    }

    fn draw_vfx_item<'pass>(
        &'pass self,
        render_pass: &mut wgpu::RenderPass<'pass>,
        index: usize,
        vfx: &'pass VfxParticles,
        item: VfxDrawItem,
        mirror_camera: Option<&wgpu::BindGroup>,
    ) {
        let camera = mirror_camera.or_else(|| self.light_cameras.group(index, vfx, item.draw_order())).unwrap_or(&self.camera_bind_group);
        render_pass.set_bind_group(0, camera, &[]);
        match item {
            VfxDrawItem::Quad(range) => {
                render_pass.set_vertex_buffer(0, vfx.instance_slice());
                render_pass.set_bind_group(1, &vfx.bind_groups[range.group], &[]);
                if range.line_list {
                    let pipeline = self.vfx_pipeline(
                        VfxSoftPipelineKey {
                            geometry: VfxSoftGeometry::Line,
                            blend_mode: range.blend_mode,
                            cull_index: 0,
                            depth_mode: range.depth_mode,
                        },
                        range.soft_particle, mirror_camera.is_some(),
                    );
                    render_pass.set_pipeline(pipeline);
                    render_pass.draw(
                        0..range.vertex_count,
                        range.start..range.start + range.count,
                    );
                } else {
                    let pipeline = |cull_index| {
                        self.vfx_pipeline(
                            VfxSoftPipelineKey {
                                geometry: VfxSoftGeometry::Quad,
                                blend_mode: range.blend_mode,
                                cull_index,
                                depth_mode: range.depth_mode,
                            },
                            range.soft_particle, mirror_camera.is_some(),
                        )
                    };
                    if range.double_group.is_some() {
                        for cull_index in [1, 2] {
                            render_pass.set_pipeline(pipeline(cull_index));
                            render_pass.draw(
                                0..range.vertex_count,
                                range.start..range.start + range.count,
                            );
                        }
                    } else {
                        render_pass.set_pipeline(pipeline(vfx_cull_index(range.cull_mode)));
                        render_pass.draw(
                            0..range.vertex_count,
                            range.start..range.start + range.count,
                        );
                    }
                }
            }
            VfxDrawItem::Polyline(range) => {
                let pipeline = self.vfx_pipeline(
                    VfxSoftPipelineKey {
                        geometry: VfxSoftGeometry::Polyline,
                        blend_mode: range.blend_mode,
                        cull_index: vfx_cull_index(range.cull_mode),
                        depth_mode: range.depth_mode,
                    },
                    range.soft_particle, mirror_camera.is_some(),
                );
                render_pass.set_pipeline(pipeline);
                render_pass.set_bind_group(1, &vfx.bind_groups[range.group], &[]);
                render_pass.draw(range.start..range.start + range.count, 0..1);
            }
            VfxDrawItem::Mesh(range) => {
                let Some(gpu_mesh) = vfx.meshes.get(range.mesh) else {
                    return;
                };
                if gpu_mesh.index_count == 0 {
                    return;
                }
                if let Some(target) = range.morph_mesh {
                    let Some(second) = vfx.meshes.get(target) else { return };
                    render_pass.set_vertex_buffer(1, second.vertex_buffer.slice(..));
                }
                render_pass.set_vertex_buffer(0, gpu_mesh.vertex_buffer.slice(..));
                render_pass
                    .set_index_buffer(gpu_mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.set_bind_group(1, &vfx.bind_groups[range.group], &[]);
                let pipeline = |cull_index| {
                    self.vfx_pipeline(
                        VfxSoftPipelineKey {
                            geometry: VfxSoftGeometry::Mesh { morph: range.morph_mesh.is_some() },
                            blend_mode: range.blend_mode,
                            cull_index,
                            depth_mode: range.depth_mode,
                        },
                        range.soft_particle, mirror_camera.is_some(),
                    )
                };
                if range.cull_mode == 3 {
                    for instance in range.start..range.start + range.count {
                        for cull_index in [1, 2] {
                            render_pass.set_pipeline(pipeline(cull_index));
                            render_pass.draw_indexed(
                                0..gpu_mesh.index_count,
                                0,
                                instance..instance + 1,
                            );
                        }
                    }
                } else {
                    render_pass.set_pipeline(pipeline(vfx_cull_index(range.cull_mode)));
                    render_pass.draw_indexed(
                        0..gpu_mesh.index_count,
                        0,
                        range.start..range.start + range.count,
                    );
                }
            }
            VfxDrawItem::Decal(..) => unreachable!("decal requires a depth-sampling pass"),
        }
    }

    fn draw_nonsoft_vfx<'pass>(
        &'pass self,
        render_pass: &mut wgpu::RenderPass<'pass>,
        batches: &[&'pass VfxParticles],
        draws: &[(usize, VfxDrawItem)],
    ) {
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        for &(i, item) in draws {
            if item.segment() == VfxDrawSegment::Regular {
                self.draw_vfx_item(render_pass, i, batches[i], item, None);
            }
        }
    }

    /// 多实例场景渲染：一个 render pass 内画全部实例（共享相机/深度/光照/
    /// 后处理），相机取场景包围球（各实例包围球并）。蒙皮实例各自的 joint
    /// 表经 `update_joint_matrices` 逐实例上传；透明三角形跨实例全局
    /// back-to-front 排序（各实例索引流写自己的 transparent index buffer，
    /// 按全局绘制序列切换实例缓冲绘制）。不透明/切割/描边/加色各趟按
    /// "趟外层 × 实例外层"顺序绘制，趟内语义与单实例一致。
    pub fn render_scene(
        &mut self,
        instances: &[&ModelInstance],
        target_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
        vfx: Option<&VfxParticles>,
        auras: &[&WeaponVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) {
        self.render_scene_with_vfx_batches(
            instances,
            target_view,
            depth_view,
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
            vfx.as_slice(),
            auras,
            dissolves,
        );
    }

    /// Merge document draw ranges from independently uploaded resource tables.
    /// Screen copies and soft/decal pass boundaries follow global draw order.
    pub fn render_scene_with_vfx_batches(
        &mut self,
        instances: &[&ModelInstance],
        target_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
        batches: &[&VfxParticles],
        auras: &[&WeaponVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) {
        let options = options.normalized();
        let (bounds_center, bounds_radius) = scene_bounds(instances);
        let mut uniform = camera_uniform(
            bounds_center,
            bounds_radius,
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
        );
        uniform.bg_noise_table = self.bg_noise_table;
        let effects = || batches.iter().flat_map(|batch| batch.scene_effects.iter().map(|(_, _, effect)| effect));
        apply_quake(&mut uniform, effects());
        let focus = bounds_radius.max(0.1) * zoom.max(1.15);
        let stable_inverse_vp = uniform.inverse_view_proj;
        let previous = self.temporal.advance(&mut uniform, options.taa_enabled, viewport, focus);
        let (filters, selected_parallel_document) = screen_filters(batches, &uniform);
        visibility::prepare(self, &mut uniform, viewport, bounds_center, bounds_radius, options);
        let shadows = self.light_cameras.prepare(&self.device, &self.queue, &self.camera_layout, &self.visibility_buffer, &mut uniform, batches);
        if shadows.iter().any(Option::is_some) {
            if self.point_shadow_pass.is_none() {
                self.point_shadow_pass = Some(point_shadow::PointShadowPass::new(self));
            }
            self.point_shadow_pass.as_ref().unwrap().prepare(&self.queue, &mut uniform, &shadows);
        }
        let camera_depth_row = preview_camera_depth_row(&uniform);
        self.view_projection = uniform.view_proj;
        if let Some(draws) = &mut self.surface_draws {
            draws.clear();
        }
        let eye = glam::Vec3::from_slice(&uniform.camera_position);
        let lods: Vec<_> = instances.iter()
            .map(|instance| instance.select_lods(eye, options.lod_override))
            .collect();
        let plane = planar_reflection::dominant(instances, &lods, options);
        if let Some(p) = plane {
            uniform.water_plane = p.to_array();
        }
        let mut skin_culls = [false; 2];
        if options.debug_mode == ModelDebugMode::Final
            && options.skin_screen_diffusion
            && options.skin_diffusion_strength > 0.
        {
            for (m, lod) in instances
                .iter()
                .zip(&lods)
                .filter(|(m, _)| m.surfaces_visible && m.asset.has_skin)
            {
                for b in m.batches_for_lod(lod).filter(|b| sss::skin(b)) {
                    skin_culls[usize::from(!b.render_backfaces())] = true;
                }
            }
        }
        let diffuse = skin_culls.contains(&true);
        let has_water_decals = batches.iter().any(|b| b.decal_draw_ranges.iter().any(|r| matches!(r.depth_type, 1 | 2)))
            && instances.iter().zip(&lods).any(|(m, lod)| m.surfaces_visible && m.batches_for_lod(lod).any(receives_water_decals));
        let draws = ordered_vfx_batches(batches, camera_depth_row, has_water_decals);
        self.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&uniform));
        for aura in auras {
            if let Some(aura_uniform) = aura.uniform_with_camera_up(
                [
                    uniform.camera_position[0],
                    uniform.camera_position[1],
                    uniform.camera_position[2],
                ],
                [
                    uniform.view_dir[0],
                    uniform.view_dir[1],
                    uniform.view_dir[2],
                ],
                Some(uniform.up()),
            ) {
                self.queue
                    .write_buffer(&aura.uniform_buffer, 0, bytemuck::bytes_of(&aura_uniform));
            }
        }
        let mut compose_params = compose_post_params(options.bloom_strength(), self.format);
        let compose_bg = if let Some(bg) = options.background_color {
            compose_params[3] = 1.0;
            bg
        } else {
            [0.; 4]
        };
        self.queue.write_buffer(
            &self.compose_uniform_buffer,
            0,
            bytemuck::bytes_of(&PostUniform {
                params: compose_params,
                mask: compose_bg,
                filter: [options.color_grade_strength, 0., 0., 0.],
            }),
        );
        let sorted_transparent = sorted_scene_transparent_triangles(instances, &lods, -glam::Vec3::from_slice(&uniform.view_dir));
        let weighted = |draw: &SceneTransparentDraw| {
            let instance = instances[draw.instance_index];
            instance.surfaces_visible && oit::eligible(&instance.asset.draw_batches[draw.batch_index], options)
        };
        let has_oit = options.weighted_oit && sorted_transparent.draws.iter().any(weighted);
        if has_oit {
            oit::Oit::prepare(&mut self.oit, &self.device, viewport, self.msaa_samples);
        }
        let has_fog = options.vertical_fog_opacity.iter().any(|&v| v > 0.) && instances.iter().zip(&lods).any(|(instance, lod)| {
            instance.surfaces_visible && instance.vertical_fog_gain > 0. && instance.batches_for_lod(lod)
                .any(|batch| batch.pass() == PreparedRenderPass::VerticalFog)
        });
        if has_fog && self.vertical_fog.is_none() {
            self.vertical_fog = Some(VerticalFogPass::new(self));
        }
        let fog_depth = self.vertical_fog.as_ref().filter(|_| has_fog)
            .map(|fog| fog.bind_depth(&self.device, depth_view));
        for (instance, indices) in instances.iter().zip(&sorted_transparent.indices) {
            if !indices.is_empty() {
                self.queue.write_buffer(
                    &instance.transparent_index_buffer,
                    0,
                    bytemuck::cast_slice(indices),
                );
            }
        }
        let viewport = [viewport[0].max(1), viewport[1].max(1)];
        self.ensure_post_process_targets(viewport);
        let has_refraction = options.debug_mode == ModelDebugMode::Final
            && sorted_transparent.draws.iter().any(|draw| {
                instances
                    .get(draw.instance_index)
                    .filter(|instance| instance.surfaces_visible)
                    .and_then(|instance| instance.asset.draw_batches.get(draw.batch_index))
                    .is_some_and(|batch| refraction::uses_screen_refraction(batch, options))
            });
        if has_refraction {
            if let Some(refraction) = &mut self.refraction {
                refraction.resize(
                    &self.device,
                    &self.camera_buffer,
                    &self.visibility_buffer,
                    viewport,
                    plane.is_some(),
                );
            } else {
                self.refraction = Some(RefractionPass::new(self, viewport, plane.is_some()));
            }
            self.refraction_captures += 1;
        }
        if has_water_decals {
            if let Some(receiver) = &mut self.water_receiver {
                receiver.resize(&self.device, viewport, self.msaa_samples);
            } else {
                self.water_receiver = Some(WaterDecalReceiver::new(self, viewport));
            }
        }
        for b in batches {
            self.prepare_vfx_pipelines(b, plane.is_some() && has_refraction);
        }
        let mut material_draws = Vec::new();
        if batches.iter().any(|b| b.decal_draw_ranges.iter().any(VfxDecalDrawRange::draws_into_main_gbuffer))
            && instances.iter().zip(&lods).any(|(m, lod)| m.surfaces_visible && m.batches_for_lod(lod).any(receives_material_decals)) {
            for (i, b) in batches.iter().enumerate() {
                material_draws.extend(b.decal_draw_ranges.iter()
                    .filter(|r| r.draws_into_main_gbuffer())
                    .map(|&r| (i, VfxDrawItem::Decal(r, DecalReceiver::Material))));
            }
        }
        if !material_draws.is_empty() {
            let ranges: Vec<_> = batches.iter().map(|b| b.document_sort_ranges.as_slice()).collect();
            sort_vfx_batches(&mut material_draws, &ranges, camera_depth_row);
            if self.material_decals.as_ref().is_none_or(|p| p.viewport != viewport) {
                self.material_decals = Some(MaterialDecalPass::new(self, viewport));
            }
            let pass = self.material_decals.as_mut().unwrap();
            for (_, item) in &material_draws {
                if let VfxDrawItem::Decal(range, _) = item {
                    pass.prepare(&self.device, self.vfx_decal_shader.as_ref().unwrap(),
                        &self.vfx_decal_pipeline_layout, range.blend_mode, self.msaa_samples);
                }
            }
        }
        let parallel_writer = last_parallel_mask(batches, selected_parallel_document, camera_depth_row);
        let mask_target = parallel_writer.map(|(_, range)| {
            for &cull in parallel_mask_cull_indices(&range) {
                self.prepare_parallel_mask_pipeline(range.blend_mode, cull, range.screen_copy);
            }
            self.post_process.as_mut().unwrap().parallel_mask(&self.device).clone()
        });
        let has_soft_vfx = batches.iter().any(|vfx| {
            vfx.draw_ranges.iter().any(|range| range.soft_particle)
                || vfx
                    .polyline_draw_ranges
                    .iter()
                    .any(|range| range.soft_particle)
                || vfx.mesh_draw_ranges.iter().any(|range| range.soft_particle)
        });
        if has_soft_vfx {
            self.ensure_vfx_depth_copy_pipeline();
            self.post_process
                .as_mut()
                .expect("post process targets are initialized")
                .ensure_soft_depth_target(&self.device, self.msaa_samples);
        }
        if !filters.is_empty() {
            self.post_process.as_mut().unwrap().prepare_effects(
                &self.device, &self.queue, &self.post_bind_group_layout, &self.post_sampler, &filters,
            );
        }
        let lens_enabled = options.taa_enabled || options.depth_of_field.is_some();
        if lens_enabled && self.lens.is_none() {
            self.lens = Some(lens::LensPass::new(&self.device, self.msaa_samples));
        }
        let grade_enabled = options.color_grade_strength > 0. && (self.custom_lut.is_some() || options.weather.is_some());
        if grade_enabled {
            if self.grade.is_none() {
                self.ensure_post_shader();
                let post_shader = self.post_shader.as_ref().expect("post shader initialized");
                self.grade = Some(grading::GradePass::new(
                    &self.device,
                    post_shader,
                    &self.post_bind_group_layout,
                    self.format,
                ));
            }
            self.grade
                .as_mut()
                .unwrap()
                .prepare(&self.device, &self.queue, self.custom_lut.as_ref(), options.weather);
        }
        self.prepare_scene_pipelines(
            instances,
            &lods,
            &sorted_transparent,
            options,
            !material_draws.is_empty(),
            has_refraction,
            !filters.is_empty(),
            grade_enabled,
        );
        if diffuse {
            let old = self.diffusion.take();
            self.diffusion = Some(sss::Diffusion::prepare(self, old, viewport, skin_culls));
        }
        if plane.is_some() && has_refraction {
            let old = self.mirror.take();
            self.mirror = Some(planar_reflection::Mirror::prepare(
                self, old, viewport, &uniform, instances, &lods,
            ));
        }
        let post = self
            .post_process
            .as_ref()
            .expect("post process targets are initialized");
        let has_screen_copy = batches.iter().any(|b| b.uses_screen_copy());
        let scene_copy_bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("weapon vfx scene-copy bind group"),
            layout: &self.vfx_scene_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&post.screen_copy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&post.previous_scene_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.vfx_reflection_cube_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.vfx_reflection_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&self.vfx_portrait_view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: wgpu::BindingResource::Sampler(&self.vfx_portrait_sampler),
                },
            ],
        });
        let batch_has_decals = |particles: &VfxParticles| {
            particles
                .decal_draw_ranges
                .iter()
                .any(|range| matches!(range.depth_type, 0 | 2) || has_water_decals && range.depth_type == 1)
        };
        let has_decals = batches.iter().any(|b| batch_has_decals(b));
        let has_segmented_vfx = has_soft_vfx || has_decals;
        let decal_group = |particles: &VfxParticles, receiver_depth: &wgpu::TextureView, scene_depth: &wgpu::TextureView| {
                    self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("weapon vfx decal projection bind group"),
                        layout: &self.vfx_decal_bind_group_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: particles.decal_instance_buffer.as_entire_binding(),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(receiver_depth),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::TextureView(
                                    &post.screen_copy_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::TextureView(
                                    &post.previous_scene_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::TextureView(
                                    &self.vfx_reflection_cube_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 5,
                                resource: wgpu::BindingResource::Sampler(
                                    &self.vfx_reflection_sampler,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 6,
                                resource: wgpu::BindingResource::TextureView(
                                    &self.vfx_portrait_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 7,
                                resource: wgpu::BindingResource::Sampler(
                                    &self.vfx_portrait_sampler,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 8,
                                resource: wgpu::BindingResource::TextureView(scene_depth),
                            },
                        ],
                    })
        };
        let decal_groups: Vec<_> = batches.iter().map(|b| {
            let scene = b.decal_draw_ranges.iter().any(|r| matches!(r.depth_type, 0 | 2))
                .then(|| decal_group(b, depth_view, depth_view));
            let water = (has_water_decals && b.decal_draw_ranges.iter().any(|r| matches!(r.depth_type, 1 | 2)))
                .then(|| decal_group(b, &self.water_receiver.as_ref().unwrap().depth, depth_view));
            (scene, water)
        }).collect();

        let material_pass = self.material_decals.as_ref().filter(|_| !material_draws.is_empty());
        let material_groups: Vec<_> = batches.iter().map(|b| {
            material_pass.filter(|_| b.decal_draw_ranges.iter().any(VfxDecalDrawRange::draws_into_main_gbuffer))
                .map(|pass| decal_group(b, &pass.depth, &pass.depth))
        }).collect();

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("weapon render encoder"),
            });
        if let Some(pass) = &self.point_shadow_pass {
            pass.draw(&mut encoder, &self.visibility_buffer, instances, &lods, &shadows);
        }
        if options.shadows_enabled || options.ssao_enabled {
            self.visibility.as_ref().unwrap().draw(
                &mut encoder,
                &self.camera_bind_group,
                &self.visibility_buffer,
                visibility::Casters { models: instances, lods: &lods, auras, dissolves },
            );
        }
        if let Some(pass) = material_pass {
            pass.draw(&mut encoder, self, instances, &lods, auras, dissolves, batches, &material_draws, &material_groups);
        }
        if has_water_decals {
            self.water_receiver.as_ref().unwrap().draw(&mut encoder, &self.camera_bind_group, instances, &lods);
        }

        let refraction_pass = self.refraction.as_ref().filter(|_| has_refraction);
        if let Some(snapshot) = refraction_pass.filter(|_| plane.is_some()) {
            self.mirror.as_ref().unwrap().draw(
                &mut encoder,
                &snapshot.mirror_view(),
                self, batches, &scene_copy_bind_group,
                instances,
                &lods,
                auras,
                dissolves,
            );
        }
        {
            let (scene_target, scene_resolve_target) = post.scene_color_target();
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("weapon scene render pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_target,
                    resolve_target: if diffuse {
                        scene_resolve_target
                    } else if has_fog {
                        None
                    } else if has_refraction {
                        scene_resolve_target
                    } else if has_segmented_vfx && !has_screen_copy {
                        None
                    } else {
                        scene_resolve_target
                    },
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(if options.background_color.is_some() {
                            wgpu::Color::TRANSPARENT
                        } else {
                            wgpu::Color {
                                r: 0.055,
                                g: 0.061,
                                b: 0.067,
                                a: 1.0,
                            }
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                }), Some(post.glare_attachment(wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)))],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });

            render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            if options.weather.is_some() && options.background_color.is_none() {
                let layers = self.sky_layers(options);
                if let Some(sky) = layers { render_pass.set_bind_group(1, &sky.group, &[]); }
                render_pass.set_pipeline(
                    self.sky_pipelines
                        .get(&(self.msaa_samples, layers.is_some()))
                        .expect("sky pipeline prepared"),
                );
                render_pass.draw(0..3, 0..1);
            }
            let sample_count = self.msaa_samples;
            for (index, &instance) in instances.iter().enumerate() {
                if !instance.surfaces_visible || instance.asset.index_buffer.size() == 0 || instance.asset.vertex_buffer.size() == 0 {
                    continue;
                }
                render_pass.set_vertex_buffer(0, instance.asset.vertex_buffer.slice(..));
                render_pass
                    .set_index_buffer(instance.asset.index_buffer.slice(..), wgpu::IndexFormat::Uint32);

                // Fill the inflated back faces first so the visible surface always
                // covers its own hull, including thin or double-sided geometry.
                render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                for batch in instance.batches_for_lod(&lods[index])
                    .filter(|batch| options.debug_mode == ModelDebugMode::Final && batch.uses_outline_pass())
                {
                    self.model_pipelines[&ModelPipelineKey::Outline { sample_count }].draw(
                        &mut render_pass,
                        (index, instance),
                        batch,
                        None,
                        auras,
                        dissolves,
                        &mut self.surface_draws,
                    );
                }

                for batch in instance.batches_for_lod(&lods[index])
                    .filter(|batch| batch.pass() == PreparedRenderPass::Opaque)
                {
                    let pass = material_pass.filter(|_| receives_material_decals(batch));
                    render_pass.set_bind_group(0, pass.map_or(&self.camera_bind_group, |p| &p.camera), &[]);
                    let pipeline = if let Some(p) = pass {
                        &p.lighting[usize::from(!batch.render_backfaces())]
                    } else {
                        &self.model_pipelines[&ModelPipelineKey::Surface {
                            blend: ModelPipelineBlend::Opaque,
                            lightshaft: false,
                            cull_backfaces: !batch.render_backfaces(),
                            sample_count,
                        }]
                    };
                    pipeline.draw(
                        &mut render_pass,
                        (index, instance),
                        batch,
                        None,
                        auras,
                        dissolves,
                        &mut self.surface_draws,
                    );
                }

                for batch in instance.batches_for_lod(&lods[index])
                    .filter(|batch| batch.pass() == PreparedRenderPass::Cutout)
                {
                    let pass = material_pass.filter(|_| receives_material_decals(batch));
                    render_pass.set_bind_group(0, pass.map_or(&self.camera_bind_group, |p| &p.camera), &[]);
                    let pipeline = if let Some(p) = pass {
                        &p.lighting[usize::from(!batch.render_backfaces())]
                    } else {
                        &self.model_pipelines[&ModelPipelineKey::Surface {
                            blend: ModelPipelineBlend::Opaque,
                            lightshaft: false,
                            cull_backfaces: !batch.render_backfaces(),
                            sample_count,
                        }]
                    };
                    pipeline.draw(
                        &mut render_pass,
                        (index, instance),
                        batch,
                        None,
                        auras,
                        dissolves,
                        &mut self.surface_draws,
                    );
                }

                if !has_refraction {
                    render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                    for batch in instance.batches_for_lod(&lods[index])
                        .filter(|batch| {
                            options.dither_depth_prepass && batch.uses_dither_depth_prepass()
                        })
                    {
                        let pipeline = &self.model_pipelines[&ModelPipelineKey::Surface {
                            blend: ModelPipelineBlend::DitherDepth,
                            lightshaft: false,
                            cull_backfaces: !batch.render_backfaces(),
                            sample_count,
                        }];
                        pipeline.draw(
                            &mut render_pass,
                            (index, instance),
                            batch,
                            None,
                            auras,
                            dissolves,
                            &mut self.surface_draws,
                        );
                    }
                }
            }

            if diffuse {
                drop(render_pass);
                self.diffusion.as_ref().unwrap().draw(
                    &mut encoder,
                    self,
                    depth_view,
                    instances,
                    &lods,
                    auras,
                    dissolves,
                );
                render_pass = postprocess::load_scene_pass(
                    &mut encoder,
                    scene_target,
                    scene_resolve_target,
                    depth_view,
                    false,
                    Some(post.glare_attachment(wgpu::LoadOp::Load)),
                );
                render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
            }
            if let (Some(fog), Some(depth)) = (&self.vertical_fog, &fog_depth) {
                drop(render_pass);
                let mut fog_pass = postprocess::load_scene_pass(
                    &mut encoder,
                    scene_target,
                    None,
                    depth_view,
                    true,
                    Some(post.glare_attachment(wgpu::LoadOp::Load)),
                );
                fog_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                fog.draw_meshes(&mut fog_pass, Some(depth), instances, &lods, &mut self.surface_draws);
                drop(fog_pass);
                let resolve = if has_refraction {
                    scene_resolve_target
                } else if has_segmented_vfx && !has_screen_copy {
                    None
                } else {
                    scene_resolve_target
                };
                render_pass = postprocess::load_scene_pass(
                    &mut encoder,
                    scene_target,
                    resolve,
                    depth_view,
                    false,
                    Some(post.glare_attachment(wgpu::LoadOp::Load)),
                );
                render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                fog.draw_meshes(&mut render_pass, None, instances, &lods, &mut self.surface_draws);
            }

            if let Some(refraction) = refraction_pass {
                drop(render_pass);
                let caustics = sorted_transparent.draws.iter().find_map(|draw| {
                    let instance = instances[draw.instance_index];
                    let batch = &instance.asset.draw_batches[draw.batch_index];
                    (instance.surfaces_visible
                        && batch.prepared_material.shader_family == MaterialShaderFamily::Water)
                        .then_some(instance.asset.water_caustics.as_ref())
                        .flatten()
                });
                refraction.capture(
                    self,
                    caustics,
                    &mut encoder,
                    &post.scene_texture,
                    depth_view,
                );
                let translucent_resolve = if has_segmented_vfx && !has_screen_copy {
                    None
                } else {
                    scene_resolve_target
                };
                render_pass = postprocess::load_scene_pass(
                    &mut encoder,
                    scene_target,
                    translucent_resolve,
                    depth_view,
                    false,
                    Some(post.glare_attachment(wgpu::LoadOp::Load)),
                );
                render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                if options.dither_depth_prepass {
                    for (index, &instance) in instances.iter().enumerate() {
                        if !instance.surfaces_visible
                            || instance.asset.index_buffer.size() == 0
                            || instance.asset.vertex_buffer.size() == 0
                        {
                            continue;
                        }
                        render_pass.set_vertex_buffer(0, instance.asset.vertex_buffer.slice(..));
                        render_pass.set_index_buffer(
                            instance.asset.index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        for batch in instance.batches_for_lod(&lods[index]).filter(|batch| {
                            batch.uses_dither_depth_prepass()
                        }) {
                            let pipeline = &self.model_pipelines[&ModelPipelineKey::Surface {
                                blend: ModelPipelineBlend::DitherDepth,
                                lightshaft: false,
                                cull_backfaces: !batch.render_backfaces(),
                                sample_count,
                            }];
                            pipeline.draw(
                                &mut render_pass,
                                (index, instance),
                                batch,
                                None,
                                auras,
                                dissolves,
                                &mut self.surface_draws,
                            );
                        }
                    }
                }
            }

            // 跨实例透明段：按全局深度序绘制，实例切换时换绑顶点/索引/joint。
            // Flush weighted runs at each ordered surface, before additive and AVFX.
            let mut remaining = sorted_transparent.draws.as_slice();
            while let Some(first) = remaining.first() {
                let is_weighted = has_oit && weighted(first);
                let end = if has_oit {
                    remaining.iter().position(|draw| weighted(draw) != is_weighted)
                        .unwrap_or(remaining.len())
                } else {
                    remaining.len()
                };
                let run;
                (run, remaining) = remaining.split_at(end);
                let oit = self.oit.as_ref().filter(|_| is_weighted);
                if let Some(oit) = oit {
                    drop(render_pass);
                    render_pass = oit.begin(&mut encoder, depth_view);
                    render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                }
                let mut bound_instance: Option<usize> = None;
                let mut bound_refraction_group = false;
                for draw in run {
                    let Some(instance) = instances.get(draw.instance_index) else {
                        continue;
                    };
                    if !instance.surfaces_visible { continue; }
                    let Some(batch) = instance.asset.draw_batches.get(draw.batch_index) else {
                        continue;
                    };
                    if bound_instance != Some(draw.instance_index) {
                        render_pass.set_vertex_buffer(0, instance.asset.vertex_buffer.slice(..));
                        render_pass.set_index_buffer(
                            instance.transparent_index_buffer.slice(..),
                            wgpu::IndexFormat::Uint32,
                        );
                        bound_instance = Some(draw.instance_index);
                    }
                    let dithered = options.dither_depth_prepass && batch.uses_dither_depth_prepass();
                    let refract = refraction_pass
                        .filter(|_| refraction::uses_screen_refraction(batch, options));
                    if refract.is_some() != bound_refraction_group {
                        render_pass.set_bind_group(
                            0,
                            refract.map_or(&self.camera_bind_group, |r| &r.camera_bind_group),
                            &[],
                        );
                        bound_refraction_group = refract.is_some();
                    }
                    let pipeline = if let Some(refraction) = refract {
                        refraction.pipeline_for(batch, dithered, sample_count)
                    } else {
                        let key = Self::transparent_pipeline_key(batch, options, dithered, sample_count);
                        &self.model_pipelines[&key]
                    };
                    let sorted_indices = draw.index_start..draw.index_start + draw.index_count;
                    pipeline.draw(
                        &mut render_pass,
                        (draw.instance_index, instance),
                        batch,
                        Some(sorted_indices),
                        auras,
                        dissolves,
                        &mut self.surface_draws,
                    );
                }
                if let Some(oit) = oit {
                    drop(render_pass);
                    let resolve = if has_segmented_vfx && !has_screen_copy { None } else { scene_resolve_target };
                    render_pass = postprocess::load_scene_pass(
                        &mut encoder, scene_target, resolve, depth_view, false,
                        Some(post.glare_attachment(wgpu::LoadOp::Load)),
                    );
                    oit.composite(&mut render_pass);
                }
                if oit.is_some() || bound_refraction_group {
                    render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                }
            }

            for (index, &instance) in instances.iter().enumerate() {
                if !instance.surfaces_visible || instance.asset.index_buffer.size() == 0 || instance.asset.vertex_buffer.size() == 0 {
                    continue;
                }
                render_pass.set_vertex_buffer(0, instance.asset.vertex_buffer.slice(..));
                render_pass
                    .set_index_buffer(instance.asset.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                for batch in instance.batches_for_lod(&lods[index])
                    .filter(|batch| batch.pass().uses_additive_pipeline())
                {
                    let dedicated = lightshaft_uses_dedicated_pipeline(options.debug_mode);
                    let pipeline = &self.model_pipelines[&ModelPipelineKey::Surface {
                        blend: ModelPipelineBlend::Additive,
                        lightshaft: dedicated,
                        cull_backfaces: !batch.render_backfaces(),
                        sample_count,
                    }];
                    pipeline.draw(
                        &mut render_pass,
                        (index, instance),
                        batch,
                        None,
                        auras,
                        dissolves,
                        &mut self.surface_draws,
                    );
                }
            }

            if !draws.is_empty() && !has_screen_copy && !has_segmented_vfx {
                drop(render_pass);
                let mut render_pass = postprocess::load_scene_pass(
                    &mut encoder,
                    scene_target,
                    scene_resolve_target,
                    depth_view,
                    false,
                    None,
                );
                render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                render_pass.set_bind_group(2, &scene_copy_bind_group, &[]);
                self.draw_nonsoft_vfx(&mut render_pass, batches, &draws);
            }
        }

        if has_screen_copy {
            encoder.copy_texture_to_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &post.scene_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &post.screen_copy_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d {
                    width: post.width,
                    height: post.height,
                    depth_or_array_layers: 1,
                },
            );
        }
        if has_screen_copy && !has_segmented_vfx {
            let (scene_target, scene_resolve_target) = post.scene_color_target();
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("weapon VFX screen-copy scene pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: scene_target,
                    resolve_target: if has_decals {
                        None
                    } else {
                        scene_resolve_target
                    },
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            render_pass.set_bind_group(2, &scene_copy_bind_group, &[]);
            self.draw_nonsoft_vfx(&mut render_pass, batches, &draws);
        }

        // Decal samples the scene depth without attaching it; regular and soft
        // segments attach it for DsDt/DsDw. Soft needs a fresh snapshot before
        // each segment because the original depth may have changed.
        if !draws.is_empty() {
            if has_segmented_vfx {
                let create_depth_bind_group = |sampled_depth: &wgpu::TextureView, label| {
                    self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some(label),
                        layout: &self.vfx_soft_depth_bind_group_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: if self.msaa_samples > 1 { 1 } else { 0 },
                                resource: wgpu::BindingResource::TextureView(sampled_depth),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::TextureView(
                                    &post.screen_copy_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::TextureView(
                                    &post.previous_scene_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::TextureView(
                                    &self.vfx_reflection_cube_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 5,
                                resource: wgpu::BindingResource::Sampler(
                                    &self.vfx_reflection_sampler,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 6,
                                resource: wgpu::BindingResource::TextureView(
                                    &self.vfx_portrait_view,
                                ),
                            },
                            wgpu::BindGroupEntry {
                                binding: 7,
                                resource: wgpu::BindingResource::Sampler(
                                    &self.vfx_portrait_sampler,
                                ),
                            },
                        ],
                    })
                };
                let soft_depth_view = has_soft_vfx.then(|| {
                    post.soft_depth_view
                        .as_ref()
                        .expect("soft depth target is initialized")
                });
                let source_depth_bind_group = soft_depth_view.map(|_| {
                    create_depth_bind_group(depth_view, "weapon VFX source depth bind group")
                });
                let soft_depth_bind_group = soft_depth_view.map(|view| {
                    create_depth_bind_group(view, "weapon VFX soft-particle depth bind group")
                });
                let mut start = 0;
                while start < draws.len() {
                    let segment = draws[start].1.segment();
                    let mut end = start + 1;
                    while end < draws.len() && draws[end].1.segment() == segment {
                        end += 1;
                    }
                    if segment == VfxDrawSegment::Soft {
                        let mut depth_pass =
                            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some("weapon VFX soft depth snapshot pass"),
                                color_attachments: &[],
                                depth_stencil_attachment: Some(
                                    wgpu::RenderPassDepthStencilAttachment {
                                        view: soft_depth_view
                                            .expect("soft segment requires a depth snapshot"),
                                        depth_ops: Some(wgpu::Operations {
                                            load: wgpu::LoadOp::Clear(1.0),
                                            store: wgpu::StoreOp::Store,
                                        }),
                                        stencil_ops: None,
                                    },
                                ),
                                occlusion_query_set: None,
                                timestamp_writes: None,
                                multiview_mask: None,
                            });
                        depth_pass.set_pipeline(
                            self.vfx_depth_copy_pipeline
                                .as_ref()
                                .expect("vfx depth copy pipeline prepared"),
                        );
                        depth_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                        depth_pass.set_bind_group(1, &batches[draws[start].0].bind_groups[0], &[]);
                        depth_pass.set_bind_group(
                            2,
                            source_depth_bind_group
                                .as_ref()
                                .expect("soft segment requires source depth binding"),
                            &[],
                        );
                        depth_pass.draw(0..3, 0..1);
                    }
                    let (scene_target, scene_resolve_target) = post.scene_color_target();
                    let scene_resolve_target = if end == draws.len() {
                        scene_resolve_target
                    } else {
                        None
                    };
                    if segment == VfxDrawSegment::Decal {
                        let mut render_pass =
                            encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                                label: Some("weapon VFX decal scene-stage pass"),
                                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                                    view: scene_target,
                                    resolve_target: scene_resolve_target,
                                    depth_slice: None,
                                    ops: wgpu::Operations {
                                        load: wgpu::LoadOp::Load,
                                        store: wgpu::StoreOp::Store,
                                    },
                                })],
                                depth_stencil_attachment: None,
                                occlusion_query_set: None,
                                timestamp_writes: None,
                                multiview_mask: None,
                            });
                        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                        render_pass.set_vertex_buffer(0, self.vfx_decal_vertex_buffer.slice(..));
                        render_pass.set_index_buffer(
                            self.vfx_decal_index_buffer.slice(..),
                            wgpu::IndexFormat::Uint16,
                        );
                        for &(i, item) in &draws[start..end] {
                            let vfx = batches[i];
                            let camera = self.light_cameras.group(i, vfx, item.draw_order()).unwrap_or(&self.camera_bind_group);
                            render_pass.set_bind_group(0, camera, &[]);
                            let VfxDrawItem::Decal(range, receiver) = item else {
                                unreachable!("decal segment contains ordinary geometry");
                            };
                            let group = match receiver {
                                DecalReceiver::Material => unreachable!("material decals precede lighting"),
                                DecalReceiver::Scene => &decal_groups[i].0,
                                DecalReceiver::Water => &decal_groups[i].1,
                            };
                            render_pass.set_bind_group(2, group.as_ref().expect("decal receiver prepared"), &[]);
                            render_pass.set_pipeline(
                                self.vfx_decal_pipelines
                                    .get(&range.blend_mode)
                                    .expect("vfx decal pipeline prepared"),
                            );
                            render_pass.set_bind_group(1, &vfx.bind_groups[range.group], &[]);
                            render_pass.draw_indexed(
                                0..VFX_DECAL_CUBE_INDICES.len() as u32,
                                0,
                                range.start..range.start + range.count,
                            );
                        }
                        start = end;
                        continue;
                    }
                    let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("weapon VFX priority segment pass"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: scene_target,
                            resolve_target: scene_resolve_target,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: depth_view,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Load,
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        occlusion_query_set: None,
                        timestamp_writes: None,
                        multiview_mask: None,
                    });
                    render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
                    render_pass.set_bind_group(
                        2,
                        if segment == VfxDrawSegment::Soft {
                            soft_depth_bind_group
                                .as_ref()
                                .expect("soft segment requires a depth-sampling binding")
                        } else {
                            &scene_copy_bind_group
                        },
                        &[],
                    );
                    for &(i, item) in &draws[start..end] {
                        self.draw_vfx_item(&mut render_pass, i, batches[i], item, None);
                    }
                    start = end;
                }
            }
        }

        if let (Some((i, range)), Some(target)) = (parallel_writer, &mask_target) {
            self.draw_parallel_mask(&mut encoder, target, &scene_copy_bind_group, batches[i], range);
        }

        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &post.scene_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: &post.previous_scene_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: post.width,
                height: post.height,
                depth_or_array_layers: 1,
            },
        );

        if !filters.is_empty() {
            post.draw_effects(
                &mut encoder,
                &self
                    .scene_effect_pipeline
                    .as_ref()
                    .expect("scene effect pipeline prepared")
                    .gpu,
            );
        }

        if lens_enabled {
            self.lens.as_mut().unwrap().draw(&self.device, &self.queue, &mut encoder, post, depth_view,
                &self.post_sampler, stable_inverse_vp, previous, options, focus);
        }

        let blur_pipeline = &self
            .blur_pipeline
            .as_ref()
            .expect("blur pipeline prepared")
            .gpu;
        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("weapon bloom horizontal pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &post.blur_a_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            render_pass.set_pipeline(blur_pipeline);
            render_pass.set_bind_group(0, &post.blur_scene_bind_group, &[]);
            render_pass.draw(0..3, 0..1);
        }

        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("weapon bloom vertical pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &post.blur_b_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            render_pass.set_pipeline(blur_pipeline);
            render_pass.set_bind_group(0, &post.blur_a_bind_group, &[]);
            render_pass.draw(0..3, 0..1);
        }

        {
            let mut render_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("weapon compose pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });
            if grade_enabled {
                self.grade.as_ref().unwrap().bind(&mut render_pass);
            } else {
                render_pass.set_pipeline(
                    &self
                        .compose_pipelines
                        .get(&self.format)
                        .expect("compose pipeline prepared")
                        .gpu,
                );
            }
            render_pass.set_bind_group(0, &post.compose_bind_group, &[]);
            render_pass.draw(0..3, 0..1);
        }

        self.queue.submit(std::iter::once(encoder.finish()));
    }

    /// Supply the two used components of the client cNoiseTables0 constant buffer.
    /// Each row contains a permutation index and a scalar noise sample.
    pub fn set_bg_noise_table(&mut self, entries: &[(u8, f32); 256]) {
        for (row, pair) in self.bg_noise_table.iter_mut().zip(entries.chunks_exact(2)) {
            for (slot, &(index, value)) in row.chunks_exact_mut(2).zip(pair) {
                slot[0] = u32::from(index);
                slot[1] = if value.is_finite() { value.to_bits() } else { 0 };
            }
        }
    }

    /// Replace the host look. None restores weather-driven grading.
    pub fn set_color_lut(&mut self, lut: Option<Arc<ColorLut>>) {
        self.custom_lut = lut;
    }

    pub fn reset_temporal_history(&mut self) {
        self.temporal = Default::default();
    }

    pub(crate) fn ensure_post_process_targets(&mut self, viewport: [u32; 2]) {
        let width = viewport[0].max(1);
        let height = viewport[1].max(1);
        let needs_recreate = self
            .post_process
            .as_ref()
            .map(|targets| targets.width != width || targets.height != height)
            .unwrap_or(true);

        if needs_recreate {
            self.post_process = Some(PostProcessState::new(
                &self.device,
                &self.post_bind_group_layout,
                &self.post_sampler,
                &self.compose_uniform_buffer,
                width,
                height,
                self.msaa_samples,
            ));
        }
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub(crate) fn material_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.material_bind_group_layout
    }

    pub(crate) fn surface_overlay_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.surface_overlay_bind_group_layout
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn hdr_scene_texture(&self) -> Option<&wgpu::Texture> {
        self.post_process.as_ref().map(|post| &post.scene_texture)
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_oit_resources(&self) -> bool {
        self.oit.is_some()
            || self.model_pipelines.keys().any(|key| matches!(
                key,
                ModelPipelineKey::Surface { blend: ModelPipelineBlend::Weighted, .. }
            ))
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn unused_environment_resources(&self) -> bool {
        self.wave_field.capacity() == 0 && self.sky_textures.is_none() && self.sky_pipelines.capacity() == 0
            && self.mirror.is_none() && self.mirror_vfx.capacity() == 0
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn optical_passes(&self) -> (bool, bool) {
        (self.diffusion.is_some(), self.mirror.is_some())
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn refraction_capture_count(&self) -> u64 {
        self.refraction_captures
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn refraction_viewport(&self) -> Option<[u32; 2]> {
        self.refraction.as_ref().map(|pass| pass.viewport)
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn cached_model_pipeline_count(&self) -> usize {
        self.model_pipelines.len()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_model_pipeline(&self, key: ModelPipelineKey) -> bool {
        self.model_pipelines.contains_key(&key)
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_sky_pipeline(&self) -> bool {
        !self.sky_pipelines.is_empty()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_blur_pipeline(&self) -> bool {
        self.blur_pipeline.is_some()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_compose_pipeline(&self) -> bool {
        !self.compose_pipelines.is_empty()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_scene_effect_pipeline(&self) -> bool {
        self.scene_effect_pipeline.is_some()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn cached_refraction_pipeline_count(&self) -> usize {
        self.refraction
            .as_ref()
            .map_or(0, RefractionPass::cached_pipeline_count)
    }
}

/// One selection per source MDL, shared by every pass of this frame.
pub(crate) struct FrameLod {
    levels: Vec<Option<u8>>,
    hidden_parts: u32,
}

impl FrameLod {
    fn includes(&self, batch: &DrawBatch) -> bool {
        self.levels[batch.lod_group] == Some(batch.lod) && batch.aura_parts & self.hidden_parts == 0
    }
}

impl ModelInstance {
    fn select_lods(&self, eye: glam::Vec3, forced: Option<u8>) -> FrameLod {
        let world = self.world;
        let scale = world.x_axis.length().max(world.y_axis.length())
            .max(world.z_axis.length()).max(f32::EPSILON);
        let levels = self.asset.lod_groups.iter().map(|group| {
            let center = world.transform_point3((group.min + group.max) * 0.5);
            group.lod.selected_level(eye.distance_squared(center) / (scale * scale), forced)
        }).collect();
        FrameLod { levels, hidden_parts: self.appearance.hidden_parts }
    }

    fn batches_for_lod(&self, lod: &FrameLod) -> impl Iterator<Item = &DrawBatch> {
        self.asset.draw_batches.iter().filter(move |batch| lod.includes(batch))
    }

    pub(crate) fn shared_asset(&self) -> &Arc<GpuModelAsset> {
        &self.asset
    }

    pub(crate) fn from_asset(
        context: &ModelRenderContext,
        asset: Arc<GpuModelAsset>,
        skeleton: Option<&crate::assets::ModelSkeleton>,
    ) -> Self {
        let transparent_index_count = asset
            .draw_batches
            .iter()
            .map(|batch| batch.transparent_triangles.len() * 3)
            .sum::<usize>();
        let transparent_index_buffer = context.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weapon transparent index buffer"),
            size: (transparent_index_count.max(1) * std::mem::size_of::<u32>())
                as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let (joint_buffer, joint_bind_group, joint_palette) =
            context.create_joint_binding(skeleton, &asset.joint_names);
        let bounds_center = asset.bounds_center;
        let bounds_radius = asset.bounds_radius;
        Self {
            asset,
            world: glam::Mat4::IDENTITY,
            surfaces_visible: true,
            vertical_fog_gain: 1.,
            appearance: Default::default(),
            transparent_index_buffer,
            bounds_center,
            bounds_radius,
            joint_buffer,
            joint_bind_group,
            joint_palette,
        }
    }

    /// Crystal PS3 instance emission RGB, override weight and emission gain.
    pub fn set_crystal_emission(
        &self,
        ctx: &ModelRenderContext,
        color: [f32; 3],
        blend: f32,
        gain: f32,
    ) {
        let values = [color[0], color[1], color[2], blend.clamp(0., 1.), gain]
            .map(|v| if v.is_finite() { v.max(0.) } else { 0. });
        ctx.queue.write_buffer(
            &self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, crystal_emission) as u64,
            bytemuck::cast_slice(&values),
        );
    }

    /// UV scale and offset for this face after the character's mirror selection.
    pub fn set_face_paint_uv(&self, ctx: &ModelRenderContext, scale: [f32; 2], offset: [f32; 2]) {
        let transform = [scale[0], scale[1], offset[0], offset[1]];
        if transform.iter().all(|v| v.is_finite()) {
            ctx.queue.write_buffer(
                &self.joint_buffer,
                std::mem::offset_of!(JointStorageHeader, face_paint_uv) as u64,
                bytemuck::bytes_of(&transform),
            );
        }
    }

    /// Six right/left (negative/positive bitangent) weight pairs for the skin normal2 permutation.
    pub fn set_wrinkle_weights(&self, ctx: &ModelRenderContext, weights: [[f32; 2]; 6]) {
        let weights =
            weights.map(|pair| pair.map(|v| if v.is_finite() { v } else { 0. }));
        ctx.queue.write_buffer(
            &self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, wrinkle_weights) as u64,
            bytemuck::bytes_of(&weights),
        );
    }

    /// Supply the three instance components read by the bg/bgprop waving VS.
    pub fn set_bg_waving(&mut self, ctx: &ModelRenderContext, gain: f32, phase: f32, secondary_gain: f32) {
        let values = [gain, phase, secondary_gain].map(|v| if v.is_finite() { v } else { 0. });
        ctx.queue.write_buffer(&self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, bg_environment) as u64, bytemuck::bytes_of(&values));
    }

    /// Supply the RGB bytes and intensity of a lightshaft instance. The far
    /// distance controls the eighth-power fade. None keeps unbounded previews.
    pub fn set_lightshaft_instance(
        &self,
        ctx: &ModelRenderContext,
        rgb: [u8; 3],
        intensity: f32,
        far_distance: Option<f32>,
    ) {
        let [r, g, b] = rgb;
        let gain = if intensity.is_finite() { intensity.max(0.) } else { 1. };
        let far = far_distance.filter(|v| v.is_finite() && *v > 0.).unwrap_or(0.);
        let words = [u32::from_le_bytes([r, g, b, 0]), gain.to_bits(), far.to_bits()];
        ctx.queue.write_buffer(
            &self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, lightshaft) as u64,
            bytemuck::bytes_of(&words),
        );
    }

    /// Scale this instance's vertical fog layers. Zero skips both mesh submissions.
    pub fn set_vertical_fog_gain(&mut self, ctx: &ModelRenderContext, gain: f32) {
        self.vertical_fog_gain = if gain.is_finite() { gain.clamp(0., 1.) } else { 0. };
        ctx.queue.write_buffer(&self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, bg_environment) as u64 + 12,
            bytemuck::bytes_of(&self.vertical_fog_gain));
    }

    /// Supply terrain.shpk's g_PlateEadg rows and g_EadgBias for this plate's
    /// active neighboring LODs. Ordinary model instances default to zero.
    pub fn set_terrain_plate_edges(&mut self, ctx: &ModelRenderContext, edges: crate::assets::model::TerrainPlateEdges) {
        ctx.queue.write_buffer(
            &self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, plate_edge) as u64,
            bytemuck::bytes_of(&[edges.x, edges.z, [edges.normal_bias, 0., 0., 0.]]),
        );
    }

    pub(crate) fn set_appearance(
        &mut self,
        ctx: &ModelRenderContext,
        state: crate::scene::timeline::visual::Appearance,
    ) {
        if self.appearance.rgba != state.rgba {
            ctx.queue.write_buffer(
                &self.joint_buffer,
                std::mem::offset_of!(JointStorageHeader, modulation) as u64,
                bytemuck::bytes_of(&state.rgba),
            );
        }
        self.appearance = state;
    }

    /// Object-to-scene transform, independent of the local skin palette.
    pub fn set_world(&mut self, ctx:&ModelRenderContext, world:&[f32;16]) {
        self.world=glam::Mat4::from_cols_array(world);
        ctx.queue.write_buffer(&self.joint_buffer,16,bytemuck::bytes_of(world));
    }
    pub(crate) fn set_scene_world(&mut self, ctx: &ModelRenderContext, world: glam::Mat4, center_on_ring: bool, action_offset: glam::Vec3) {
        self.set_world(ctx, &world.to_cols_array());
        let (center, radius) = self.world_bounds(world, center_on_ring, action_offset);
        self.set_bounds_sphere(center, radius);
    }

    pub(crate) fn world_bounds(&self, world: glam::Mat4, center_on_ring: bool, action_offset: glam::Vec3) -> ([f32; 3], f32) {
        let scale = world.x_axis.length().max(world.y_axis.length()).max(world.z_axis.length());
        let mut center = self.asset.bounds_center;
        if center_on_ring {
            center = [0., center[1], 0.];
        }
        ((world.transform_point3(center.into()) - action_offset).into(), self.asset.bounds_radius * scale)
    }

    /// Hide surface draws while keeping camera framing and pose resources.
    pub fn set_surfaces_visible(&mut self, visible: bool) { self.surfaces_visible = visible; }
    pub(super) fn palette_identity(&self) -> &wgpu::BindGroup {
        &self.joint_bind_group
    }
    pub fn bounds_sphere(&self) -> ([f32; 3], f32) {
        (self.bounds_center, self.bounds_radius)
    }
    /// World-space sphere used by both scene camera fitting and VFX projection.
    pub fn set_bounds_sphere(&mut self, center: [f32; 3], radius: f32) {
        self.bounds_center = center;
        self.bounds_radius = radius;
    }
    /// The exact layout translation applied to this MDL's preview vertices.
    /// Missing paths identify attachments belonging to a different model.
    pub fn mdl_preview_offset(&self, path: &str) -> Option<[f32; 3]> {
        self.asset.mdl_preview_offsets.get(path).copied()
    }

    /// All logical MDL paths and their preview layout translations. A unified
    /// effect batch can merge these from every draw instance in the scene.
    pub fn mdl_preview_offsets(&self) -> impl Iterator<Item = (&str, [f32; 3])> {
        self.asset
            .mdl_preview_offsets
            .iter()
            .map(|(path, offset)| (path.as_str(), *offset))
    }

    pub(crate) fn accepts_dissolve_target(&self, path: &str) -> bool {
        self.asset
            .draw_batches
            .iter()
            .any(|batch| batch.accepts_dissolve_target(path))
    }

    pub(crate) fn accepts_separate_aura(&self, path: &str, parts: u32) -> bool {
        self.asset.draw_batches.iter().any(|batch| {
            batch.accepts_aura_target(path)
                && batch.matches_aura_parts(parts)
                && self
                    .asset
                    .material_bind_groups
                    .get(batch.material_bind_group_index)
                    .is_some_and(|m| m.separate_aura)
        })
    }

    pub(crate) fn accepts_aura_target(&self, path: &str) -> bool {
        self.asset
            .draw_batches
            .iter()
            .any(|batch| batch.accepts_aura_target(path))
    }

    /// Rebuild material bindings for a changed appearance while retaining the
    /// shared geometry buffers. Other instances of the old asset are unaffected.
    pub fn update_materials<M: ModelRenderData + ?Sized>(
        &mut self,
        context: &ModelRenderContext,
        model: &M,
    ) {
        let mut draw_batches = self.asset.draw_batches.clone();
        for batch in &mut draw_batches {
            let material = model.materials().get(batch.material_slot);
            // Preserve atlas/resource validation from batch preparation; style changes only affect these flags.
            let prepared = crate::assets::model::prepare_material_for_draw_role(material, batch.draw_role);
            batch.prepared_material.feature_flags.uses_toon = prepared.feature_flags.uses_toon;
            batch.prepared_material.feature_flags.uses_outline = prepared.feature_flags.uses_outline;
            batch.prepared_material.unsupported_inputs.toon_lighting = prepared.unsupported_inputs.toon_lighting;
            batch.prepared_material.unsupported_inputs.outline_composition = prepared.unsupported_inputs.outline_composition;
            batch.prepared_material.unsupported_inputs.decal_or_crest = prepared.unsupported_inputs.decal_or_crest;
            batch.prepared_material.runtime_fallbacks = prepared.runtime_fallbacks;
            batch.dissolve_surface_compatible = model.materials().get(batch.material_slot).is_some_and(material_accepts_dissolve);
            batch.face_decal_overlay = model.materials().get(batch.material_slot).is_some_and(material_uses_face_decal_overlay);
            batch.aura_surface_compatible = model
                .materials()
                .get(batch.material_slot)
                .is_some_and(material_accepts_aura);
        }
        let (material_bind_groups, surface_overlay_bind_groups, textures, water_caustics) = create_material_bind_groups(
            &context.device,
            &context.queue,
            &context.material_bind_group_layout,
            &context.surface_overlay_bind_group_layout,
            model,
            &draw_batches,
            &mut context.material_textures.lock().unwrap(),
            None,
        );
        self.asset = Arc::new(GpuModelAsset {
            has_skin: self.asset.has_skin,
            has_water_plane: self.asset.has_water_plane,
            water_caustics,
            vertex_buffer: self.asset.vertex_buffer.clone(),
            index_buffer: self.asset.index_buffer.clone(),
            draw_batches,
            material_bind_groups,
            surface_overlay_bind_groups,
            lod_groups: self.asset.lod_groups.clone(),
            joint_names: self.asset.joint_names.clone(),
            mdl_preview_offsets: self.asset.mdl_preview_offsets.clone(),
            bounds_center: self.asset.bounds_center,
            bounds_radius: self.asset.bounds_radius,
            textures,
        });
    }

    /// 蒙皮实例的 joint 名表（与顶点 joints 槽位一一对应）；无骨架实例为空。
    pub fn joint_names(&self) -> &[String] {
        &self.asset.joint_names
    }

    /// 当前生效的 joint 数（≤256；无骨架为 0）。
    pub fn joint_count(&self) -> usize {
        self.joint_palette.len()
    }

    /// 覆盖 joint 矩阵（世界 × inverse(bind world)，由数据层
    /// `joint_matrices`/`SkeletonInverseBindCache` 计算）。长度按实例 joint
    /// 数截断，经 queue.write_buffer 写进 storage buffer。
    pub fn update_joint_matrices(&mut self, context: &ModelRenderContext, matrices: &[[f32; 16]]) {
        let count = matrices.len().min(self.joint_palette.len());
        if count == 0 {
            return;
        }
        for (joint, matrix) in self.joint_palette.iter_mut().zip(matrices) {
            *joint = glam::Mat4::from_cols_array(matrix);
        }
        context.queue.write_buffer(
            &self.joint_buffer,
            JOINT_STORAGE_HEADER_SIZE,
            bytemuck::cast_slice(&matrices[..count]),
        );
    }
}

/// VFX 粒子批次创建（独立 impl 块，vfx 模块协作）。
impl ModelRenderContext {
    /// 粒子批次容量上限（超过由采样器截断）。
    pub const VFX_PARTICLE_CAPACITY: usize = 4096;
    pub const VFX_POLYLINE_VERTEX_CAPACITY: usize = Self::VFX_PARTICLE_CAPACITY * 12;

    pub(crate) fn vfx_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.vfx_bind_group_layout
    }

    /// 创建 VFX 粒子批次：固定容量实例缓冲 + 贴图视图表（0 号固定为内置
    /// 径向光点回退，其后按文件 `Tex` 顺序对应贴图序号+1；bind group 按
    /// 粒子实际使用的贴图对/合成模式在 update 时懒创建）。
    pub fn create_vfx_particles(
        &self,
        textures: &[Option<VfxTextureInput>],
        meshes: &[crate::assets::VfxDrawModel],
    ) -> VfxParticles {
        let instance_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weapon vfx particle instances"),
            size: (Self::VFX_PARTICLE_CAPACITY * std::mem::size_of::<GpuVfxQuad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let fallback = fallback_vfx_texture_rgba();
        let texture_views: Vec<wgpu::TextureView> = std::iter::once(&None)
            .chain(textures.iter())
            .map(|texture| {
                create_vfx_texture_view(
                    &self.device,
                    &self.queue,
                    texture.as_ref().unwrap_or(&fallback),
                )
            })
            .collect();
        let cube_texture_views = textures
            .iter()
            .map(|texture| {
                texture.as_ref().and_then(|texture| {
                    create_vfx_cube_texture_view(&self.device, &self.queue, texture)
                })
            })
            .collect();
        // 保留文件序号对齐（无绘制数据的模型给空缓冲，实例不会引用）。
        let meshes: Vec<GpuVfxMesh> = meshes
            .iter()
            .map(|mesh| {
                let vertices: Vec<GpuVfxMeshVertex> = mesh
                    .vertices
                    .iter()
                    .map(|vertex| GpuVfxMeshVertex {
                        position: [
                            vertex.position[0],
                            vertex.position[1],
                            vertex.position[2],
                            vertex.position_w,
                        ],
                        normal: vertex.normal.map(|value| value as f32 / 255.0 - 0.5),
                        tangent: vertex.tangent.map(|value| value as f32 / 255.0 - 0.5),
                        // VDrw stores UVs around zero; MoveUV uses [0,1] coordinates.
                        uvs: vertex.uvs.map(|uv| uv.map(|value| value + 0.5)),
                        // 顶点色：rgb 染色 + alpha 作为羽化遮罩（火舌翼缘
                        // 等 alpha=0 区域消隐；实心壳体模型 alpha 恒 255）。
                        color: [
                            vertex.color[0] as f32 / 255.0,
                            vertex.color[1] as f32 / 255.0,
                            vertex.color[2] as f32 / 255.0,
                            vertex.color[3] as f32 / 255.0,
                        ],
                    })
                    .collect();
                let vertex_buffer =
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("weapon vfx mesh vertices"),
                            contents: bytemuck::cast_slice(&vertices),
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_SRC,
                        });
                let index_buffer =
                    self.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("weapon vfx mesh indices"),
                            contents: bytemuck::cast_slice(&mesh.indices),
                            usage: wgpu::BufferUsages::INDEX,
                        });
                GpuVfxMesh {
                    vertex_buffer,
                    index_buffer,
                    index_count: mesh.indices.len() as u32,
                    indexed_vertex_count: mesh.indices.iter().max()
                        .map_or(0, |&index| (index as usize).saturating_add(1).min(vertices.len())),
                }
            })
            .collect();
        let mesh_instance_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weapon vfx mesh instances"),
            size: (Self::VFX_PARTICLE_CAPACITY * std::mem::size_of::<GpuVfxMeshInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let polyline_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weapon vfx polyline vertices"),
            size: (Self::VFX_POLYLINE_VERTEX_CAPACITY * std::mem::size_of::<GpuVfxPolylineVertex>())
                as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let decal_instance_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weapon vfx decal instances"),
            size: (Self::VFX_PARTICLE_CAPACITY * std::mem::size_of::<GpuVfxDecalInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        VfxParticles {
            instance_buffer,
            texture_views,
            cube_texture_views,
            group_cache: HashMap::new(),
            bind_groups: Vec::new(),
            draw_ranges: Vec::new(),
            parallel_mask_ranges: Vec::new(),
            capacity: Self::VFX_PARTICLE_CAPACITY,
            count: 0,
            meshes,
            mesh_instance_buffer,
            mesh_instance_count: 0,
            mesh_draw_ranges: Vec::new(),
            polyline_buffer,
            polyline_draw_ranges: Vec::new(),
            polyline_vertex_count: 0,
            decal_instance_buffer,
            decal_instance_count: 0,
            decal_draw_ranges: Vec::new(),
            document_sort_ranges: Vec::new(),
            scene_effects: Vec::new(),
        }
    }
}

impl ModelRenderContext {
    /// Derive Binder inputs from the same orbit view used by the GPU camera.
    pub fn binder_camera_snapshot(
        &self,
        model: &ModelInstance,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: super::ModelRenderOptions,
    ) -> crate::assets::VfxBinderCameraSnapshot {
        super::camera_uniform_and_binder(
            model.bounds_center,
            model.bounds_radius,
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
        )
        .1
    }

    /// Derive Binder inputs from the same orbit view used by the GPU camera.
    pub fn vfx_camera_view_snapshot(
        &self,
        model: &ModelInstance,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: super::ModelRenderOptions,
    ) -> crate::assets::VfxCameraViewSnapshot {
        super::camera_uniform_and_vfx_view(
            model.bounds_center,
            model.bounds_radius,
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
        )
        .1
    }
}

/// 场景包围球：全部实例包围球的并（模型空间）。空场景返回单位球。
pub(crate) fn scene_bounds(instances: &[&ModelInstance]) -> ([f32; 3], f32) {
    scene_bounds_from_spheres(
        &instances
            .iter()
            .map(|instance| (instance.bounds_center, instance.bounds_radius))
            .collect::<Vec<_>>(),
    )
}

/// [`sorted_scene_transparent_batches`] 的实例版：按各实例 draw_batches 分组
/// 传入核心排序。
pub(crate) fn sorted_scene_transparent_triangles(
    instances: &[&ModelInstance],
    lods: &[FrameLod],
    forward: glam::Vec3,
) -> SortedSceneTransparentDraws {
    let batches = instances
        .iter()
        .map(|instance| &instance.asset.draw_batches[..])
        .collect::<Vec<_>>();
    sorted_scene_transformed_batches(
        &batches, forward,
        |i, batch| instances[i].surfaces_visible && lods[i].includes(batch),
        |i, batch, ordinal, bind_center| {
            let instance = instances[i];
            let center = match &batch.skin_centers {
                Some(skin) if !instance.joint_palette.is_empty() => skin.center(ordinal, &instance.joint_palette),
                _ => bind_center,
            };
            instance.world.transform_point3(center)
        },
    )
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "pipeline_visual_tests.rs"]
mod pipeline_visual_tests;
