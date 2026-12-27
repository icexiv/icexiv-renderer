use super::*;
use std::sync::Arc;

mod device;
#[cfg(test)]
pub(super) use device::{auxiliary_layouts, pipeline_entries};
mod frame;
mod frame_plan;
mod ledger;
pub use ledger::{DeviceCapabilities, FramePass, FrameResourceLedger, FrameTargetCost};
mod frame_target;
pub(super) mod star;
mod particles;
mod pipeline_cache;
mod resources;
mod probes;
mod view;

use frame_plan::{FramePlan, Phase};
pub(super) use frame_target::FrameEncoder;
use frame_target::{BindingCache, FrameExecutionStats, FrameTarget};
use resources::*;
use view::SceneView;

#[path = "dissolve.rs"]
mod dissolve;
pub use dissolve::VfxDissolveResource;
use dissolve::DissolveBuffers;

#[path = "deferred_decal.rs"]
mod deferred_decal;
use deferred_decal::{MaterialDecalPass, receives_material_decals};

#[path = "point_shadow.rs"]
mod point_shadow;
#[path = "lens.rs"]
mod lens;
#[path = "visibility.rs"]
mod visibility;
mod motion;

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
#[derive(Debug)]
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
    fn group(self) -> usize {
        match self {
            Self::Quad(r) => r.group,
            Self::Polyline(r) => r.group,
            Self::Mesh(r) => r.group,
            Self::Decal(r, _) => r.group,
        }
    }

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

    fn writes_depth(self) -> bool {
        match self {
            Self::Quad(range) => range.depth_mode == 1,
            Self::Polyline(range) => range.depth_mode == 1,
            Self::Mesh(range) => range.depth_mode == 1,
            Self::Decal(..) => false,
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
            keys.insert(ModelPipelineKey::Outline {
                layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
                sample_count,
            });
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
                        layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
                        debug: false,
                        blend,
                        lightshaft: false,
                        cull_backfaces,
                        sample_count,
                    });
                }
                keys.insert(ModelPipelineKey::Surface {
                    layout: MaterialLayoutKind::CharacterPbr(PbrMap::Multi),
                    debug: false,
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
    capabilities: DeviceCapabilities,
    requested_samples: u32,
    ledger: FrameResourceLedger,
    depth: Option<wgpu::TextureView>,
    pub(crate) gpu: SharedGpu,
    pipelines: PipelineCache,
    targets: RenderTargets,
    frame: FrameState,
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
    has_water_plane: bool,
    water_caustics: Option<wgpu::TextureView>,
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub static_transparent_index_buffer: Option<wgpu::Buffer>,
    pub draw_batches: Vec<DrawBatch>,
    pub transparent_groups: Vec<TransparentGroup>,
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
        self.vertex_buffer.size()
            + self.index_buffer.size()
            + self
                .static_transparent_index_buffer
                .as_ref()
                .map_or(0, wgpu::Buffer::size)
    }
}

/// Per-entity GPU state. Static geometry and materials are shared through
/// `asset`; transform, skinning, visibility and transparent sorting remain
/// instance-local because they change every frame.
pub struct ModelInstance {
    pub optics: InstanceOptics,
    uploaded_optics: std::sync::Mutex<GpuInstanceOptics>,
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
    pub fn update_model_vfx_particles(&self, particles: &mut ModelVfxParticles, time: f32) {
        particles.advance_to(time);
        particles.update(&self.context, &self.instance, time);
    }

    pub fn create_model_vfx_particles(
        &self,
        data: &crate::assets::ModelVfxAttachments,
    ) -> ModelVfxParticles {
        self.context
            .create_model_vfx_particles(&self.instance, data)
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

    pub fn create_model_vfx_particles_with_camera(
        &self,
        data: &crate::assets::ModelVfxAttachments,
        camera: crate::assets::VfxBinderCameraSnapshot,
    ) -> Result<ModelVfxParticles, String> {
        self.context
            .create_model_vfx_particles_with_camera(&self.instance, data, camera)
    }

    pub fn set_model_vfx_camera(
        &self,
        particles: &mut ModelVfxParticles,
        camera: crate::assets::VfxBinderCameraSnapshot,
    ) -> Result<(), String> {
        particles.set_camera(&self.instance, camera)
    }

    pub fn create_model_vfx_particles_with_camera_view(
        &self,
        data: &crate::assets::ModelVfxAttachments,
        camera: crate::assets::VfxCameraViewSnapshot,
    ) -> Result<ModelVfxParticles, String> {
        self.context
            .create_model_vfx_particles_with_camera_view(&self.instance, data, camera)
    }

    pub fn set_model_vfx_camera_view(
        &self,
        particles: &mut ModelVfxParticles,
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
        auras: &[&ModelVfxAuraResource],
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
        limits.max_storage_buffers_per_shader_stage = 4;
        // Packed refraction depth and the projected material use storage textures.
        limits.max_storage_textures_per_shader_stage = 2;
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
        self.gpu.vfx_reflection_cube_view = cube_view;
        self.gpu.vfx_reflection_sampler = sampler;
    }

    pub(crate) fn vfx_reflection_cube_view(&self) -> &wgpu::TextureView {
        &self.gpu.vfx_reflection_cube_view
    }

    pub fn set_vfx_portrait_provider(
        &mut self,
        portrait_view: wgpu::TextureView,
        sampler: wgpu::Sampler,
    ) {
        self.gpu.vfx_portrait_view = portrait_view;
        self.gpu.vfx_portrait_sampler = sampler;
        self.gpu.vfx_portrait_available = true;
    }

    pub(crate) fn vfx_portrait_available(&self) -> bool {
        self.gpu.vfx_portrait_available
    }

    pub fn new(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self::new_with_msaa(device, queue, format, 1)
    }

    /// Requested sample count. The frame ledger reports the effective count after fallback.
    pub fn msaa_samples(&self) -> u32 {
        self.requested_samples
    }

    pub fn device_capabilities(&self) -> &DeviceCapabilities {
        &self.capabilities
    }

    /// Inform the context whether the backing adapter is a CPU/software fallback
    /// renderer so `QualityTier::Auto` resolves directly to `QualityTier::Low`
    /// with 1x MSAA while preserving explicit manual tier overrides.
    pub fn set_software_fallback(&mut self, software_fallback: bool) {
        self.capabilities.software_fallback = software_fallback;
    }

    pub fn frame_ledger(&self) -> &FrameResourceLedger {
        &self.ledger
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
            .gpu.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("model vertex buffer"),
                contents: bytemuck::cast_slice(&vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let index_buffer = self
            .gpu.device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("model index buffer"),
                contents: bytemuck::cast_slice(&indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        let (transparent_groups, static_transparent_indices) =
            build_transparent_groups(&draw_batches);
        let static_transparent_index_buffer = (!static_transparent_indices.is_empty()).then(|| {
            self.gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("model static transparent index buffer"),
                    contents: bytemuck::cast_slice(&static_transparent_indices),
                    usage: wgpu::BufferUsages::INDEX,
                })
        });
        let (material_bind_groups, surface_overlay_bind_groups, textures, water_caustics) = create_material_bind_groups(
            &self.gpu.device,
            &self.gpu.queue,
            &self.gpu.material_bind_group_layout,
            &self.gpu.surface_overlay_bind_group_layout,
            model,
            &draw_batches,
            &mut self.gpu.material_textures.lock().unwrap(),
            precomputed_texture_ids,
        );
        Arc::new(GpuModelAsset {
            has_water_plane: draw_batches.iter().any(|b| b.water_plane.is_some()),
            water_caustics,
            vertex_buffer,
            index_buffer,
            static_transparent_index_buffer,
            draw_batches,
            transparent_groups,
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
        let joint_buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model joint storage buffer"),
            size: JOINT_STORAGE_BUFFER_SIZE,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC,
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
        self.gpu.queue.write_buffer(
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
                optics: InstanceOptics::default().pack(),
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
            self.gpu.queue.write_buffer(
                &joint_buffer,
                JOINT_STORAGE_HEADER_SIZE,
                bytemuck::cast_slice(&matrices),
            );
            matrices.iter().map(glam::Mat4::from_cols_array).collect()
        } else { Vec::new() };
        let joint_bind_group = self.gpu.neutral_dissolve.bind(self, &joint_buffer);
        (joint_buffer, joint_bind_group, palette)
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
        auras: &[&ModelVfxAuraResource],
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

    /// Supply the two used components of the client cNoiseTables0 constant buffer.
    /// Each row contains a permutation index and a scalar noise sample.
    pub fn set_bg_noise_table(&mut self, entries: &[(u8, f32); 256]) {
        let mut table = CLIENT_BG_NOISE;
        for (row, pair) in table.iter_mut().zip(entries.chunks_exact(2)) {
            for (slot, &(index, value)) in row.chunks_exact_mut(2).zip(pair) {
                slot[0] = u32::from(index);
                slot[1] = if value.is_finite() { value.to_bits() } else { 0 };
            }
        }
        self.gpu.queue.write_buffer(&self.gpu.bg_noise_table, 0, bytemuck::cast_slice(&table));
    }

    pub(crate) fn set_vision_luts(&mut self, luts: [Option<Arc<ColorLut>>; 3]) {
        self.gpu.vision_luts = luts;
    }

    /// Set the explicit cube. Legacy mode falls back to weather grading.
    pub fn set_color_lut(&mut self, lut: Option<Arc<ColorLut>>) {
        self.gpu.custom_lut = lut;
    }

    pub fn reset_temporal_history(&mut self) {
        self.targets.temporal = Default::default();
        self.targets.history_valid=false;
    }

    pub(crate) fn ensure_post_process_targets(
        &mut self,
        viewport: [u32; 2],
        bloom: bool,
        scratch: bool,
    ) {
        let width = viewport[0].max(1);
        let height = viewport[1].max(1);
        let needs_recreate = self
            .targets.post_process
            .as_ref()
            .map(|targets| {
                targets.width != width
                    || targets.height != height
                    || targets.scratch != scratch
                    || targets.blur_groups.is_some() != bloom
            })
            .unwrap_or(true);

        if needs_recreate {
            self.targets.history_valid=false;
            self.targets.post_process = Some(PostProcessState::new(
                &self.gpu.device,
                &self.gpu.post_bind_group_layout,
                &self.gpu.post_sampler,
                &self.frame.compose_uniform_buffer,
                width,
                height,
                self.gpu.msaa_samples,
                bloom,
                scratch,
            ));
        }
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.gpu.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.gpu.queue
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.gpu.format
    }


    pub(crate) fn surface_overlay_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.gpu.surface_overlay_bind_group_layout
    }

    #[cfg(all(feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn hdr_scene_texture(&self) -> Option<&wgpu::Texture> {
        self.targets.post_process.as_ref().map(|post| &post.scene_texture)
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_oit_resources(&self) -> bool {
        self.targets.oit.is_some()
            || self.pipelines.model_pipelines.keys().any(|key| matches!(
                key,
                ModelPipelineKey::Surface { blend: ModelPipelineBlend::Weighted, .. }
            ))
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn unused_environment_resources(&self) -> bool {
        self.frame.wave_field.is_none() && self.gpu.sky_textures.is_none() && self.pipelines.sky_pipelines.capacity() == 0
            && self.targets.mirror.is_none() && self.pipelines.mirror_vfx.capacity() == 0
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn optical_passes(&self) -> (bool, bool) {
        (
            self.targets.scattering.is_some(),
            self.targets.mirror.is_some(),
        )
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn refraction_capture_count(&self) -> u64 {
        self.frame.refraction_captures
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn refraction_viewport(&self) -> Option<[u32; 2]> {
        self.targets.refraction.as_ref().map(|pass| pass.viewport)
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn compiled_material_shaders(&self) -> Vec<(MaterialLayoutKind, bool)> {
        self.pipelines
            .model_shaders
            .iter()
            .flat_map(|(&layout, slots)| {
                slots
                    .iter()
                    .enumerate()
                    .filter_map(move |(i, s)| s.get().map(|_| (layout, i == 1)))
            })
            .collect()
    }
    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn cached_model_pipeline_count(&self) -> usize {
        self.pipelines.model_pipelines.len()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_model_pipeline(&self, key: ModelPipelineKey) -> bool {
        self.pipelines.model_pipelines.contains_key(&key)
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_sky_pipeline(&self) -> bool {
        !self.pipelines.sky_pipelines.is_empty()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_blur_pipeline(&self) -> bool {
        self.pipelines.blur_pipeline.is_some()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_compose_pipeline(&self) -> bool {
        !self.pipelines.compose_pipelines.is_empty()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_scene_effect_pipeline(&self) -> bool {
        self.pipelines.scene_effect_pipeline.is_some()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn cached_refraction_pipeline_count(&self) -> usize {
        self.pipelines.refraction_pipelines.cached_pipeline_count()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn has_grade_targets(&self) -> bool {
        self.targets.grade.is_some()
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn grade_pipeline_ids(&self) -> Vec<String> {
        self.pipelines.grade_pipelines.pipeline_ids()
    }
}

/// One selection per source MDL, shared by every pass of this frame.
#[derive(Hash)]
pub(crate) struct FrameLod {
    levels: Vec<Option<u8>>,
    hidden_parts: u32,
    visor_enabled: bool,
}

impl FrameLod {
    fn includes(&self, batch: &DrawBatch) -> bool {
        self.levels[batch.lod_group] == Some(batch.lod)
            && batch.aura_parts & self.hidden_parts == 0
            // 445805..445847 enables atr_vsr when state bit 6 is clear.
            && !(self.visor_enabled && batch.visor_part)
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
        FrameLod {
            levels,
            hidden_parts: self.appearance.hidden_parts,
            visor_enabled: self.optics.visor_enabled,
        }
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
        let transparent_index_buffer = context.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model transparent index buffer"),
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
            optics: Default::default(),
            uploaded_optics: std::sync::Mutex::new(InstanceOptics::default().pack()),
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
        ctx.gpu.queue.write_buffer(
            &self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, crystal_emission) as u64,
            bytemuck::cast_slice(&values),
        );
    }

    /// UV scale and offset for this face after the character's mirror selection.
    pub fn set_face_paint_uv(&self, ctx: &ModelRenderContext, scale: [f32; 2], offset: [f32; 2]) {
        let transform = [scale[0], scale[1], offset[0], offset[1]];
        if transform.iter().all(|v| v.is_finite()) {
            ctx.gpu.queue.write_buffer(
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
        ctx.gpu.queue.write_buffer(
            &self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, wrinkle_weights) as u64,
            bytemuck::bytes_of(&weights),
        );
    }

    /// Supply the three instance components read by the bg/bgprop waving VS.
    pub fn set_bg_waving(&mut self, ctx: &ModelRenderContext, gain: f32, phase: f32, secondary_gain: f32) {
        let values = [gain, phase, secondary_gain].map(|v| if v.is_finite() { v } else { 0. });
        ctx.gpu.queue.write_buffer(&self.joint_buffer,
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
        ctx.gpu.queue.write_buffer(
            &self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, lightshaft) as u64,
            bytemuck::bytes_of(&words),
        );
    }

    /// Scale this instance's vertical fog layers. Zero skips both mesh submissions.
    pub fn set_vertical_fog_gain(&mut self, ctx: &ModelRenderContext, gain: f32) {
        self.vertical_fog_gain = if gain.is_finite() { gain.clamp(0., 1.) } else { 0. };
        ctx.gpu.queue.write_buffer(&self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, bg_environment) as u64 + 12,
            bytemuck::bytes_of(&self.vertical_fog_gain));
    }

    /// Supply terrain.shpk's g_PlateEadg rows and g_EadgBias for this plate's
    /// active neighboring LODs. Ordinary model instances default to zero.
    pub fn set_terrain_plate_edges(&mut self, ctx: &ModelRenderContext, edges: crate::assets::model::TerrainPlateEdges) {
        ctx.gpu.queue.write_buffer(
            &self.joint_buffer,
            std::mem::offset_of!(JointStorageHeader, plate_edge) as u64,
            bytemuck::bytes_of(&[edges.x, edges.z, [edges.normal_bias, 0., 0., 0.]]),
        );
    }

    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn joint_handle(&self) -> wgpu::Buffer {
        self.joint_buffer.clone()
    }

    fn upload_optics(&self, ctx: &ModelRenderContext) {
        let packed = self.optics.pack();
        let mut uploaded = self.uploaded_optics.lock().unwrap();
        if packed != *uploaded {
            ctx.gpu.queue.write_buffer(
                &self.joint_buffer,
                std::mem::offset_of!(JointStorageHeader, optics) as u64,
                bytemuck::bytes_of(&packed),
            );
            *uploaded = packed;
        }
    }

    pub(crate) fn set_appearance(
        &mut self,
        ctx: &ModelRenderContext,
        state: crate::scene::timeline::visual::Appearance,
    ) {
        if self.appearance.rgba != state.rgba {
            ctx.gpu.queue.write_buffer(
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
        ctx.gpu.queue.write_buffer(&self.joint_buffer,16,bytemuck::bytes_of(world));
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

    /// Update ColorTable and MaterialValues GPU uniform buffers in place for
    /// `material_range`, reusing existing bind groups, textures, and geometry.
    pub(crate) fn update_material_buffers_in_place<M: ModelRenderData + ?Sized>(
        &self,
        context: &ModelRenderContext,
        model: &M,
        material_range: std::ops::Range<usize>,
    ) -> usize {
        let mut updated = 0;
        for binding in &self.asset.material_bind_groups {
            if material_range.contains(&binding.material_slot)
                && let Some(material) = model.materials().get(binding.material_slot)
            {
                binding.write_stain_buffers(&context.gpu.queue, material);
                updated += 1;
            }
        }
        updated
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
            batch.scattering = Scattering::for_material(material, model.textures());
            // Preserve array/resource validation from batch preparation; style changes only affect these flags.
            let prepared = crate::assets::model::prepare_material_for_draw_role(material, batch.draw_role);
            batch.prepared_material.feature_flags.uses_toon = prepared.feature_flags.uses_toon;
            batch.prepared_material.feature_flags.uses_outline = prepared.feature_flags.uses_outline;
            batch.prepared_material.unsupported_inputs.toon_lighting = prepared.unsupported_inputs.toon_lighting;
            batch.prepared_material.unsupported_inputs.outline_composition = prepared.unsupported_inputs.outline_composition;
            batch.prepared_material.unsupported_inputs.decal_or_crest = prepared.unsupported_inputs.decal_or_crest;
            batch.prepared_material.runtime_fallbacks = prepared.runtime_fallbacks;
            batch.dissolve_surface_compatible = model.materials().get(batch.material_slot).is_some_and(material_accepts_dissolve);
            batch.aura_surface_compatible = model
                .materials()
                .get(batch.material_slot)
                .is_some_and(material_accepts_aura);
        }
        assign_material_bind_group_indices(&mut draw_batches);
        let (transparent_groups, static_transparent_indices) =
            build_transparent_groups(&draw_batches);
        let static_transparent_index_buffer = (!static_transparent_indices.is_empty()).then(|| {
            context
                .gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("model static transparent index buffer"),
                    contents: bytemuck::cast_slice(&static_transparent_indices),
                    usage: wgpu::BufferUsages::INDEX,
                })
        });
        let (material_bind_groups, surface_overlay_bind_groups, textures, water_caustics) = create_material_bind_groups(
            &context.gpu.device,
            &context.gpu.queue,
            &context.gpu.material_bind_group_layout,
            &context.gpu.surface_overlay_bind_group_layout,
            model,
            &draw_batches,
            &mut context.gpu.material_textures.lock().unwrap(),
            None,
        );
        self.asset = Arc::new(GpuModelAsset {
            has_water_plane: self.asset.has_water_plane,
            water_caustics,
            vertex_buffer: self.asset.vertex_buffer.clone(),
            index_buffer: self.asset.index_buffer.clone(),
            static_transparent_index_buffer,
            draw_batches,
            transparent_groups,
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
        context.gpu.queue.write_buffer(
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
        &self.gpu.vfx_bind_group_layout
    }

    /// 创建 VFX 粒子批次：固定容量实例缓冲 + 贴图视图表（0 号固定为内置
    /// 径向光点回退，其后按文件 `Tex` 顺序对应贴图序号+1；bind group 按
    /// 粒子实际使用的贴图对/合成模式在 update 时懒创建）。
    pub fn create_vfx_particles(
        &self,
        textures: &[Option<VfxTextureInput>],
        meshes: &[crate::assets::VfxDrawModel],
    ) -> VfxParticles {
        let instance_buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model vfx particle instances"),
            size: (Self::VFX_PARTICLE_CAPACITY * std::mem::size_of::<GpuVfxQuad>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let fallback = fallback_vfx_texture_rgba();
        let texture_views: Vec<wgpu::TextureView> = std::iter::once(&None)
            .chain(textures.iter())
            .map(|texture| {
                create_vfx_texture_view(
                    &self.gpu.device,
                    &self.gpu.queue,
                    texture.as_ref().unwrap_or(&fallback),
                )
            })
            .collect();
        let cube_texture_views = textures
            .iter()
            .map(|texture| {
                texture.as_ref().and_then(|texture| {
                    create_vfx_cube_texture_view(&self.gpu.device, &self.gpu.queue, texture)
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
                    self.gpu.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("model vfx mesh vertices"),
                            contents: bytemuck::cast_slice(&vertices),
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_SRC,
                        });
                let index_buffer =
                    self.gpu.device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("model vfx mesh indices"),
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
        let mesh_instance_buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model vfx mesh instances"),
            size: (Self::VFX_PARTICLE_CAPACITY * std::mem::size_of::<GpuVfxMeshInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let polyline_buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model vfx polyline vertices"),
            size: (Self::VFX_POLYLINE_VERTEX_CAPACITY * std::mem::size_of::<GpuVfxPolylineVertex>())
                as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let decal_instance_buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("model vfx decal instances"),
            size: (Self::VFX_PARTICLE_CAPACITY * std::mem::size_of::<GpuVfxDecalInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        VfxParticles {
            instance_buffer,
            texture_views,
            cube_texture_views,
            group_cache: HashMap::new(),
            scene_inputs: Vec::new(),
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

/// Per-instance linear depth projection along `forward` in world space:
/// `dot(world * (sum_j M_j * moment_j), forward)` reduces to one `Vec4::dot`
/// per contributing joint plus a single per-instance translation offset.
struct InstanceDepthProjector {
    local_forward: glam::Vec3,
    world_offset: f32,
    joint_depth: Vec<glam::Vec4>,
}

impl InstanceDepthProjector {
    fn new(instance: &ModelInstance, forward: glam::Vec3) -> Self {
        let projected = instance.world.transpose() * forward.extend(0.0);
        let local_forward = projected.truncate();
        let world_offset = projected.w;
        let wf4 = local_forward.extend(0.0);
        let joint_depth = instance
            .joint_palette
            .iter()
            .map(|m| m.transpose() * wf4)
            .collect();
        Self {
            local_forward,
            world_offset,
            joint_depth,
        }
    }

    #[inline]
    fn triangle_local_depth(&self, batch: &DrawBatch, ordinal: usize, bind_center: [f32; 3]) -> f32 {
        match &batch.skin_centers {
            Some(skin) if !self.joint_depth.is_empty() => skin.depth(ordinal, &self.joint_depth),
            _ => glam::Vec3::from(bind_center).dot(self.local_forward),
        }
    }

    /// O(1) representative world-space depth for an order-independent group
    /// (up to 16 evenly spaced triangles across the group's batches).
    fn sample_group_world_depth(&self, instance: &ModelInstance, group: &TransparentGroup) -> f32 {
        const MAX_SAMPLES: usize = 16;
        let total = group.triangle_count;
        if total == 0 {
            return self.world_offset;
        }
        let step = (total / MAX_SAMPLES).max(1);
        let mut sum = 0.0_f64;
        let mut count = 0usize;
        let mut seen = 0usize;
        for &batch_index in &group.batch_indices {
            let batch = &instance.asset.draw_batches[batch_index];
            let tris = &batch.transparent_triangles;
            let mut idx = (step - (seen % step)) % step;
            while idx < tris.len() {
                sum += f64::from(self.triangle_local_depth(batch, idx, tris[idx].center));
                count += 1;
                idx += step;
            }
            seen += tris.len();
        }
        (sum / (count.max(1) as f64)) as f32 + self.world_offset
    }
}

/// Build the transparent draw plan for `instances`:
/// - Weighted OIT-eligible groups use the pre-packed static index buffer
///   (`static_indices = true`), doing 0 per-triangle skinning, 0 sorting, and
///   0 bytes of `write_buffer`.
/// - Ordered Alpha Blend groups never interleave across render-state groups on
///   real scenes (`> GLOBAL_INTERLEAVE_TRIANGLE_LIMIT` tris): each merged
///   render-state group emits exactly 1 draw call sorted intra-group with
///   linearized per-joint depth projection and `u64` sort keys, and groups are
///   ordered back-to-front by mean world depth.
pub(crate) fn sorted_scene_transparent_draws(
    instances: &[&ModelInstance],
    lods: &[FrameLod],
    forward: glam::Vec3,
    options: ModelRenderOptions,
) -> SortedSceneTransparentDraws {
    struct VisibleGroup {
        instance_index: usize,
        group_index: usize,
        is_oit: bool,
    }

    let mut visible_groups: Vec<VisibleGroup> = Vec::new();
    let mut ordered_triangles = 0usize;
    let mut oit_group_count = 0usize;
    for (instance_index, (instance, lod)) in instances.iter().zip(lods).enumerate() {
        if !instance.surfaces_visible {
            continue;
        }
        for (group_index, group) in instance.asset.transparent_groups.iter().enumerate() {
            let rep = &instance.asset.draw_batches[group.representative_batch];
            if !lod.includes(rep) {
                continue;
            }
            let is_oit = oit::eligible(rep, options);
            if is_oit {
                oit_group_count += 1;
            } else {
                ordered_triangles += group.triangle_count;
            }
            visible_groups.push(VisibleGroup {
                instance_index,
                group_index,
                is_oit,
            });
        }
    }

    let mut sorted = SortedSceneTransparentDraws {
        indices: vec![Vec::new(); instances.len()],
        draws: Vec::new(),
    };
    if visible_groups.is_empty() {
        return sorted;
    }

    let mut projectors: Vec<Option<InstanceDepthProjector>> =
        (0..instances.len()).map(|_| None).collect();

    // Tiny scenes without OIT preserve exact cross-group triangle interleaving
    // (covers synthetic intersecting quad tests).
    if oit_group_count == 0 && ordered_triangles <= GLOBAL_INTERLEAVE_TRIANGLE_LIMIT {
        let mut triangles: Vec<(f32, usize, usize, [u32; 3])> =
            Vec::with_capacity(ordered_triangles);
        for vg in &visible_groups {
            let instance = instances[vg.instance_index];
            let group = &instance.asset.transparent_groups[vg.group_index];
            let proj = projectors[vg.instance_index]
                .get_or_insert_with(|| InstanceDepthProjector::new(instance, forward));
            for &batch_index in &group.batch_indices {
                let batch = &instance.asset.draw_batches[batch_index];
                for (ordinal, tri) in batch.transparent_triangles.iter().enumerate() {
                    let depth =
                        proj.triangle_local_depth(batch, ordinal, tri.center) + proj.world_offset;
                    triangles.push((depth, vg.instance_index, batch_index, tri.indices));
                }
            }
        }
        triangles.sort_by(|a, b| b.0.total_cmp(&a.0));
        for (_, instance_index, batch_index, tri_indices) in triangles {
            let instance_indices = &mut sorted.indices[instance_index];
            let index_start = instance_indices.len() as u32;
            instance_indices.extend_from_slice(&tri_indices);
            let batches = &instances[instance_index].asset.draw_batches;
            let state_key = batches[batch_index].transparent_state_key();
            let merge_into_last = sorted
                .draws
                .last_mut()
                .filter(|draw| {
                    draw.instance_index == instance_index
                        && !draw.static_indices
                        && batches[draw.batch_index].transparent_state_key() == state_key
                })
                .map(|draw| draw.index_count += 3);
            if merge_into_last.is_none() {
                sorted.draws.push(SceneTransparentDraw {
                    instance_index,
                    batch_index,
                    index_start,
                    index_count: 3,
                    static_indices: false,
                });
            }
        }
        return sorted;
    }

    let mut group_draws: Vec<(f32, usize, SceneTransparentDraw)> =
        Vec::with_capacity(visible_groups.len());
    let mut tri_keys: Vec<(u64, [u32; 3])> = Vec::new();

    for (group_ordinal, vg) in visible_groups.into_iter().enumerate() {
        let instance = instances[vg.instance_index];
        let group = &instance.asset.transparent_groups[vg.group_index];
        let proj = projectors[vg.instance_index]
            .get_or_insert_with(|| InstanceDepthProjector::new(instance, forward));

        if vg.is_oit {
            let mean_depth = proj.sample_group_world_depth(instance, group);
            group_draws.push((
                mean_depth,
                group_ordinal,
                SceneTransparentDraw {
                    instance_index: vg.instance_index,
                    batch_index: group.representative_batch,
                    index_start: group.static_index_start,
                    index_count: group.static_index_count,
                    static_indices: true,
                },
            ));
            continue;
        }

        tri_keys.clear();
        tri_keys.reserve(group.triangle_count);
        let mut depth_sum = 0.0_f64;
        let mut tri_ordinal = 0u32;
        for &batch_index in &group.batch_indices {
            let batch = &instance.asset.draw_batches[batch_index];
            for (ordinal, tri) in batch.transparent_triangles.iter().enumerate() {
                let local_depth = proj.triangle_local_depth(batch, ordinal, tri.center);
                depth_sum += f64::from(local_depth);
                let sort_key = ((depth_sort_key(local_depth) as u64) << 32) | (tri_ordinal as u64);
                tri_keys.push((sort_key, tri.indices));
                tri_ordinal += 1;
            }
        }
        tri_keys.sort_unstable_by_key(|&(k, _)| k);
        let instance_indices = &mut sorted.indices[vg.instance_index];
        let index_start = instance_indices.len() as u32;
        instance_indices.reserve(tri_keys.len() * 3);
        for &(_, indices) in &tri_keys {
            instance_indices.extend_from_slice(&indices);
        }
        let mean_depth = (depth_sum / (tri_keys.len().max(1) as f64)) as f32 + proj.world_offset;
        group_draws.push((
            mean_depth,
            group_ordinal,
            SceneTransparentDraw {
                instance_index: vg.instance_index,
                batch_index: group.representative_batch,
                index_start,
                index_count: (tri_keys.len() * 3) as u32,
                static_indices: false,
            },
        ));
    }

    group_draws.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    sorted.draws = group_draws.into_iter().map(|(_, _, draw)| draw).collect();
    sorted
}

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "pipeline_visual_tests.rs"]
pub(super) mod pipeline_visual_tests;

#[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
#[path = "context/output_cards.rs"]
mod output_cards;
