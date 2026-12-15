//! avfx 常驻特效的确定性 CPU 模拟：scheduler → timeline → emitter → 粒子批次。
//!
//! 实现参考 VFXEditor 字段定义与 AVFXTools 运行时的子集，已知缺口见
//! `docs/vfx-audit.md`。当前行为：
//! - 帧率 30fps（avfx 时间轴单位为帧，见 `AVFX_FPS`）；
//! - 常驻路径只消费 scheduler `items` 指向的 timeline（12 个 trigger 的
//!   拔刀/收刀切换不在此列）；
//! - timeline 仅在 `LpSt < LpEd` 时循环，否则一次性播放（item 的 EdTm=-1
//!   表示持续到时间轴结束，不重复触发）；
//! - 根实例寿命取 Timeline 条目；子发射器和粒子用名义/所选寿命之比缩放
//!   时钟。局部循环先于 Life 终止，不重新创建实例或重掷随机状态；
//! - 创建数量：CrTm=0 向零截断 CrC，CrTm=1/2 使用 CrCn，非正数不创建；
//!   初始化先触发 1 再触发 0，终止触发 2，后代可继续存活。StFr 区分预推进
//!   和仅设置年龄；两者都不推迟创建，外部父级不随预推进前进；
//!   同一发射器内按事件时间合并创建项，同一事件先 ItPr 后 ItEm；周期项
//!   不使用 GenD。BIAX/Y/Z 按每项 signed short 累计序号加到局部 Euler；
//!   延迟队列、跨发射器时序及客户端随机序列仍待对应；
//! - 出生点 = 发射器基座（子发射器为父链变换，根为 Item Binder 或继承的
//!   Timeline Binder 绑点）∘ emitter
//!   Pos/Rot/Scl（含实例随机轴）∘ 形状偏移（Point/Cone/ConeModel/
//!   CylinderModel/SphereModel/Model 发射顶点）；
//! - PICd 2/3 选择当前/出生父矩阵；PICd 1 按 ICbS/R 沿父链累乘缩放、
//!   累加 Euler，关闭则停止继承。Point/Cone 的 ICbP 可选当前中心，Model
//!   可跟随当前中心或形状旋转后的绑定顶点；其他形状、Binder 和地面查询待补全；
//! - ItPr / ItEm 的 PICo 选择不继承、出生快照或持续继承父级 RGBA；
//!   完整颜色求值后相乘，Powder / Windmill 在继承后量化；
//! - 连续路径由出生时间重建状态，随机数按 scheduler/timeline/父发射器实例用
//!   splitmix64 播种。标量随机曲线先插值幅度，First 共用实例整数百分比；
//!   除 Cone 按创建调用重掷外，Always 仍按整数帧近似，缺少完整更新缓存；
//!   简单 Timeline 循环中有限直接粒子的旧轮尾部可按寿命上界重放，复杂子树
//!   和无界历史仍只采样当前轮；
//! - 连续运动：形状初速度来自注入方向与速度，发射器 VR 不叠加到子粒子。
//!   重力与 ARs/ARsR 位移倍率按历史积分，保留实例循环和随机幅度；子发射器
//!   使用自己的 ARs。IPbV 在形状的 PICd 转换后加入发射器的世界平移差，
//!   随后处理子实例 LoDr。连续采样采用名义一帧间隔，分阶段播放使用实际更新；
//!   实例寿命含构造期 `Life.ValR` 与条目 `OvrR` 随机；
//! - Powder 未启用 `bSCt` 时绘制单四边形，使用固定 ZXY 旋转、父级 Z 旋转
//!   与逐轴缩放、千分之一颜色量化；GPU 使用相机基底和固定 UV。
//!   启用时按固定 Smpl 槽位生成子粒子，寿命或正 UV 循环终点触发 bCrN
//!   重建并复用随机状态；负 UV 循环停格，bRUV 随机翻转 U。
//!   颜色帧簿使用槽位整数寿命偏移，尺寸指数使用名义寿命；随机尺寸按 byte
//!   量化，三轴旋转按 short 量化并应用 ZXY。SBDT=0 使用相机基底，1..4
//!   使用当前发射器矩阵；绑定基准缩放取 1。CAX/Y/Z 按 0.1 帧先乘速再
//!   位移的递推累计，子步间线性插值；绑定与移动触发仍不完整，未复现客户端
//!   增量更新时钟。
//! - Line 未启用 `bSCt` 时按 RBDT 轴输出单条两顶点 LineList；启用时，已覆盖
//!   模型顶点发射、法线方向、顶点跟随及父级绑定。每个 Smpl 槽按提交时的位置差
//!   与 LLin/LLax 生成端点并乘槽位颜色；连续采样采用前一子步，随机输入尚为近似。
//! - Polyline 的单中心带状几何支持两列及三列顶点。分步和连续播放均按实际绘制
//!   保存 `LnCT=1` 的历史；普通读取和零步长不移位。无目标连接的 spline
//!   按可见弧长 Hermite 重采样并保留全长 UV；SphereModel
//!   的径向 CF 使用当前父发射器世界原点。默认预览已保存六组颜色、七条
//!   标量的 First，按原回调顺序求几何、纹理及条件中心宽度；属性和预热
//!   使用各自颜色缓存。完整原轨迹、LOD、绑定来源与 GPU 画面仍未验收。

use crate::parser::{
    AvfxBinder, AvfxCurve, AvfxEmitter, AvfxEmitterData, AvfxEmitterItem, AvfxFile, AvfxParticle,
    AvfxParticleData, AvfxTimeline, AvfxTimelineItemTarget, ParticleType, signed_byte_index,
};

mod binder;
mod binder_curves;
pub use binder_curves::{VfxClientBinderCurveDefaults, VfxClientDualBinderCurveState};
mod camera_binder;
mod client_random;
mod color_curves;
mod emitter_shape;
mod emitter_motion;
use emitter_shape::{EmitterShapeFirst, ShapeBirthDraws};
mod model_skin_curves;
mod model_skin_numeric;
mod model_skin_target;
mod parameter_link;
mod particle_curves;
mod unstick;
mod uv_curves;
pub use color_curves::{VfxClientColorCurveDefaults, VfxClientColorCurveState};
pub use model_skin_curves::VfxClientModelSkinCurveDefaults;
pub use model_skin_target::{
    VfxModelSkinCharacterTargets, VfxModelSkinCreationOrder, VfxModelSkinRegistration,
    VfxModelSkinSurface, VfxModelSkinTargetInput, VfxModelSkinTargetList, VfxModelSkinTargetQuery,
    VfxModelSkinTargetSnapshot, VfxModelSkinTargetState, VfxModelSkinTargetStatus,
};
mod client_trig;
pub use client_random::{VfxClientRandomState, VfxSharedRandomStream};
mod clock;
pub use client_trig::VfxClientTrigMode;
mod common_fade;
mod cone;
mod cone_model;
mod cylinder_model;
mod decal;
mod depth_offset;
mod effector;
pub use effector::{VfxPointShadow, VfxSceneEffect, VfxSceneEffectKind, VfxScreenMask};
mod disc;
mod document;
mod draw_order;
pub use draw_order::{depth_sort_camera_row, depth_sort_key, document_sort_key, draw_layer_group};
mod damage_circle;
pub use damage_circle::{VfxDamageCircleBox, VfxDamageCircleGeometry, VfxDamageCircleModel, VfxDamageCircleSource};
mod binder_listener;
pub use binder_listener::{VfxBinderListener, VfxGroundHit, VfxGroundRaycast};
mod inheritance;
mod integration;
mod laser;
mod line;
mod motion;
mod ownership;
mod playback;
mod point_factory;
mod polygon;
#[allow(dead_code)]
mod polyline;
mod powder;
mod simple_slot_capture;
pub use simple_slot_capture::VfxSimpleSlotCaptures;
mod scalar_random;
pub use scalar_random::{VfxClientScalarCurveState, VfxClientScalarPairState};
mod scheduler_input;
mod scheduler_ordinary;
mod scheduling;
mod sphere_model;
mod spline_binder;
mod timeline;
mod trace;
mod vector_curves;
pub use vector_curves::VfxClientVectorCurveState;

pub use camera_binder::{
    VfxCameraBinderConstruction, VfxCameraBinderFrame, VfxCameraBinderInstance,
    VfxCameraBinderOwner, VfxCameraBinderSample, VfxCameraBinderScaleNode, VfxCameraBinderSnapshot,
    VfxCameraBinderState, VfxCameraBinderTimelineSnapshot, VfxCameraViewSnapshot,
};
pub use common_fade::{VfxCommonFadeState, VfxCommonFadeStep, VfxCommonNumericState};
pub use scheduler_input::VfxSchedulerTrigger;
pub use spline_binder::{
    VfxSplineBinderAdvance, VfxSplineBinderConstruction, VfxSplineBinderControl,
    VfxSplineBinderInstance, VfxSplineBinderKnot, VfxSplineBinderPath, VfxSplineBinderState,
};
pub use timeline::{VfxTimelineBirth, VfxTimelineLifecycle};

pub use binder::{
    VfxBinderBirthClock, VfxBinderCameraSnapshot, VfxBinderLifecycle, VfxBinderMatrix,
    VfxBinderObjectSnapshot, VfxBinderQueryScale, VfxBinderQueryStatus, VfxBinderStep,
    VfxBinderTarget, VfxBinderTargetObjectSnapshot, VfxBinderTargetSnapshot,
    VfxLinearBinderAdvance, VfxLinearBinderConstruction, VfxLinearBinderCurves,
    VfxLinearBinderFrame, VfxLinearBinderInitialization, VfxLinearBinderInstance,
    VfxLinearBinderState, VfxPointBinderAdvance, VfxPointBinderConstruction, VfxPointBinderCurves,
    VfxPointBinderFrame, VfxPointBinderInitialization, VfxPointBinderInstance, VfxPointBinderState,
};
pub use decal::VfxDecal;
pub use depth_offset::VfxDepthOffsetParameters;
pub use disc::VfxDisc;
pub use document::VfxDocumentTransform;
pub use laser::VfxLaser;
pub use line::VfxLine;
pub use playback::{VfxFrameInputs, VfxDissolveInstance, VfxModelSkinCameraFacing, VfxModelSkinInstance, VfxPlayback};
pub use polygon::VfxPolygon;
pub use polyline::VfxPolyline;
/// Main-hand and off-hand trail cross-sections in Document coordinates.
/// Each available hand supplies the animated ElementId 3, 4 and 5 positions.
pub type VfxWeaponTrailPoints = [Option<[[f32; 3]; 3]>; 2];

pub use trace::{
    VfxCreationEvent, VfxCreationTrace, VfxTraceAction, VfxTracePhase, VfxTraceTarget,
};

/// Common +88 is idempotent per object; callers recurse only on its first call.
pub(super) fn unlock_loop_flags(flags: &mut u32) -> bool {
    if *flags & 0x0080_0000 != 0 {
        return false;
    }
    *flags = (*flags & 0x7f3f_ffff) | 0x0080_0000;
    true
}

use clock::{CurveAges, InstanceClock};
use inheritance::{EmitterComponents, ParentComponents, coordinate_mode};
use scheduling::{CreationSchedule, CreationTarget, InjectionCounter};

/// 客户端把秒乘 30 后量化到 0.1 帧；此处只对应单位换算，尚无增量量化。
/// 时间推进和创建阶段的证据见 `docs/vfx-client-shaders.md`。
pub const AVFX_FPS: f32 = 30.0;

/// Column-major identity for particle parent transforms.
pub const VFX_IDENTITY_BASIS: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// 单个粒子四边形（渲染端实例数据，世界单位）。
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VfxQuad {
    /// 来源 Ptcl 类型；特殊几何的四边形回退保留原类型。
    pub particle_type: Option<ParticleType>,
    /// 来源 Ptcl 序号；合并多个 AVFX 时须重映射，供 Double 绘制分批。
    pub particle_index: usize,
    /// `DsSp`: this instance uses the scene-depth soft-particle variant.
    pub soft_particle: bool,
    /// `AvfxMain.SPFR`, carried with the instance for the depth-fade pass.
    pub soft_particle_fade_range: f32,
    /// `DOTy/DpOf`: Legacy (0) or FixedIntervalNDC (1) depth offset.
    pub depth_offset_type: i32,
    pub depth_offset: f32,
    /// Quad Data.bMP writes this particle's local SRT to the half-resolution screen mask.
    pub parallel_blur_mask: Option<VfxParallelMaskQuad>,
    /// Powder with bSCt disabled: client single-quad geometry, camera basis and UVs.
    pub powder_single: bool,
    /// Windmill quadrant UV arrangement: 0 Default, 1 Mirror.
    pub windmill_uv_type: u8,
    /// Disc's evaluated ring grid; one particle still occupies one output slot.
    pub disc: Option<VfxDisc>,
    /// Polygon's evaluated closed triangle fan.
    pub polygon: Option<VfxPolygon>,
    /// Evaluated Laser dimensions; `Some` selects the dedicated 18-vertex strip.
    pub laser: Option<VfxLaser>,
    /// Evaluated Line; `Some` selects the two-vertex line-list path.
    pub line: Option<VfxLine>,
    /// Evaluated two- or three-column Polyline geometry at the last submitted draw.
    pub polyline: Option<Box<VfxPolyline>>,
    /// Evaluated Decal / DecalRing projection parameters.
    pub decal: Option<VfxDecal>,
    pub position: [f32; 3],
    /// 带符号的局部半宽/半高；旋转后缩放存于 parent_basis，此处取 0.5。
    pub size: [f32; 2],
    /// 粒子局部旋转，四元数 xyzw。
    pub orientation: [f32; 4],
    /// 前乘线性基底（列向量），包含父级、LoDr 及旋转后缩放，保留剪切。
    pub parent_basis: [[f32; 3]; 3],
    /// RBDT 3/7 使用的世界空间注入方向（客户端实例 +0x174）。
    pub movement_direction: [f32; 3],
    /// RBDT 3/7 构造方向基底时使用的、尚未应用粒子局部旋转的父基底。
    pub facing_parent_basis: [[f32; 3]; 3],
    /// 普通粒子的 RBDT；Smpl 的 SBDT=0 映射为 5，非 Smpl 忽略此字段。
    pub rotation_direction_base: i32,
    /// HDR 颜色，含 Col 的随机偏移、通道缩放及亮度；Powder 已量化。
    pub color: [f32; 4],
    /// Source root `DwLy`, retained verbatim for scene pass scheduling.
    /// This is separate from the particle's priority within an ordinary bucket.
    pub draw_layer: i32,
    /// Source root `SKO`; client Document ordering consumes this before
    /// allocating each document's ordinary and independent draw-key ranges.
    pub soft_key_offset: f32,
    /// 粒子 `DwPr` 绘制优先级。
    pub draw_priority: i32,
    /// Sampling order within the ordinary list (shared with mesh output), or
    /// within the independent Decal list. The lists require separate GPU passes.
    #[serde(skip)]
    pub draw_order: Option<u64>,
    /// 局部枢轴参数；Smpl `PvtX/Y` 按半尺寸平移四角，再施加旋转。
    pub pivot: [f32; 2],
    /// 4 层颜色贴图（TC1..TC4）的文件级贴图序号（TC1：TLst 优先；-1 = 无）。
    pub texture_indexes: [i32; 4],
    /// 各层引用的 UvSet 序号（网格粒子按它选逐顶点 UV 组；四边形基底
    /// 恒为角点，此字段不参与）。
    pub texture_uv_sets: [i32; 4],
    /// TC1 原始 (TCCT, TCAT)：低 3 / 2 位非零时启用对应 RGB / alpha 通道。
    pub combine_mode_tc1: [i32; 2],
    /// TC2/TC3/TC4 的 (颜色 TCCT, alpha TCAT) 合成模式。
    pub combine_modes: [[i32; 2]; 3],
    /// 各层 bC2A（颜色转 alpha）。
    pub color_to_alpha: [bool; 4],
    /// 各层 UV 原点 + 缩放（各层引用自己的 UvSet）。
    pub uv_origins: [[f32; 2]; 4],
    pub uv_scales: [[f32; 2]; 4],
    /// Each color layer whose referenced UvSet uses `CUvT=ByPixelPosition`.
    pub uv_by_pixel_position: [bool; 4],
    /// 各层基底 UV 绕 (0.5, 0.5) 的旋转（UvSet `Rot`+`RotR`，弧度）。
    pub uv_rotations: [f32; 4],
    /// 各层 U/V 边界模式（0 Repeat、1 Clamp、2 Mirror；渐变贴图 Clamp
    /// 防止越界回绕出异色条纹）。
    pub texture_borders: [[i32; 2]; 4],
    /// 各层 TFT：0 禁用过滤，1 启用，2..4 为更高质量档位。
    pub texture_filters: [i32; 4],
    /// TC1 使用 TLst 引用；只记录资源来源，不改变颜色方程。
    pub texture1_is_shape_mask: bool,
    /// TC1 块存在且启用；四边形和网格禁用时均跳过该层。
    pub texture1_enabled: bool,
    /// TC1 `bUSC`；屏幕拷贝的 alpha 不参与首层颜色。
    pub texture1_use_screen_copy: bool,
    /// 原始 `RMT`，包括渲染器暂不支持的模式。
    pub draw_mode: i32,
    /// `DsDt`/`DsDw`：深度测试/写入（如爪笼壳写深度遮挡身后几何）。
    pub depth_test: bool,
    pub depth_write: bool,
    /// 原始 CulT：0 不剔除、1 留正面、2 留背面；Quad 的 3 按批次先背后正。
    pub cull_mode: i32,
    /// TD 扭曲贴图序号（-1 = 无扭曲）。
    pub texture_distortion_index: i32,
    /// TD 扭曲强度（DPow 按当前绘制年龄求值，Quad 保留客户端字节量化）。
    pub distortion_power: f32,
    /// TD 扭曲目标位（bit0..3 = uv1..4）。
    pub distortion_targets: u32,
    /// TD 贴图采样用 UV（TD 引用的 UvSet 变换）。
    pub uvd_origin: [f32; 2],
    pub uvd_scale: [f32; 2],
    /// TD 引用的 UvSet 旋转（弧度）。
    pub uvd_rotation: f32,
    /// TD's referenced UvSet uses `CUvT=ByPixelPosition`.
    pub uvd_by_pixel_position: bool,
    /// TD 引用的 UvSet 序号（网格粒子的基底 UV 选择）。
    pub distortion_uv_set: i32,
    /// TD 边界模式。
    pub distortion_borders: [i32; 2],
    pub distortion_filter: i32,
    /// TP 调色板贴图序号（-1 = 禁用）。
    pub texture_palette_index: i32,
    /// POff + POfR 经客户端 UNORM8 顶点字节量化后的偏移。
    pub palette_offset: f32,
    /// TP 的单一 TBT 同时作用于 U/V。
    pub palette_border: i32,
    pub palette_filter: i32,
}

/// Local screen-space geometry for Quad Data.bMP, before aspect correction.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VfxParallelMaskQuad {
    pub center: [f32; 3],
    pub half_x: [f32; 3],
    pub half_y: [f32; 3],
}

/// Model's normal-dependent color multiplier; evaluated per fragment, not by age.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VfxFresnel {
    /// FrsT: 1 camera, 2 fixed world axis, 3 axis transformed with the model.
    pub kind: i32,
    pub direction: [f32; 3],
    pub exponent: f32,
    pub color_begin: [f32; 4],
    pub color_end: [f32; 4],
}

/// Second draw geometry and its linear blend weight for a Model morph.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VfxModelMorph {
    pub model_index: usize,
    /// The authored Moph value minus its selected first pool slot. Values
    /// outside 0..1 extrapolate the first or last segment.
    pub weight: f32,
}

/// 网格粒子实例：Model/LightModel 粒子把粒子 Data 引用的内嵌绘制模型
/// （`Modl` 的 `VDrw` 网格）按实例仿射变换绘制（火舌、光罩壳等轮廓本体）。
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VfxMeshInstance {
    /// Source Ptcl definition, independent of the selected Modl geometry.
    pub particle_index: usize,
    pub position: [f32; 3],
    /// 与 VfxQuad 相同，粒子局部旋转。
    pub orientation: [f32; 4],
    /// 与 VfxQuad 相同，包含父级、LoDr 及旋转后缩放的前乘基底。
    pub parent_basis: [[f32; 3]; 3],
    pub movement_direction: [f32; 3],
    pub facing_parent_basis: [[f32; 3]; 3],
    pub rotation_direction_base: i32,
    pub scale: [f32; 3],
    /// HDR 颜色（rgb 可 >1，a 为不透明度）。
    pub color: [f32; 4],
    pub fresnel: Option<VfxFresnel>,
    /// Source root `DwLy`, retained verbatim for scene pass scheduling.
    /// This is separate from the particle's priority within an ordinary bucket.
    pub draw_layer: i32,
    /// Source root `SKO`, retained for camera-dependent Document ordering.
    pub soft_key_offset: f32,
    /// 粒子 `DwPr` 绘制优先级。
    pub draw_priority: i32,
    /// Sampling traversal order within a DwPr bucket, shared with quad output.
    #[serde(skip)]
    pub draw_order: Option<u64>,
    pub texture_indexes: [i32; 4],
    /// 各层引用的 UvSet 序号（按它选逐顶点 UV 组）。
    pub texture_uv_sets: [i32; 4],
    /// TC1 原始 (TCCT, TCAT)：低 3 / 2 位非零时启用对应 RGB / alpha 通道。
    pub combine_mode_tc1: [i32; 2],
    pub combine_modes: [[i32; 2]; 3],
    pub color_to_alpha: [bool; 4],
    pub uv_origins: [[f32; 2]; 4],
    pub uv_scales: [[f32; 2]; 4],
    pub uv_by_pixel_position: [bool; 4],
    /// 各层基底 UV 绕 (0.5, 0.5) 的旋转（弧度）。
    pub uv_rotations: [f32; 4],
    pub texture_borders: [[i32; 2]; 4],
    pub texture_filters: [i32; 4],
    /// TN normal texture and its independently selected UvSet (-1 disables it).
    pub texture_normal_index: i32,
    pub normal_uv_set: i32,
    pub normal_uv_origin: [f32; 2],
    pub normal_uv_scale: [f32; 2],
    pub normal_uv_rotation: f32,
    pub normal_uv_by_pixel_position: bool,
    pub normal_texture_borders: [i32; 2],
    pub normal_texture_filter: i32,
    /// TN NPow: client scales tangent-space X/Y by this value before normalize.
    pub normal_power: f32,
    /// TR reflection controls; the shader expects a cube resource.
    pub reflection_enabled: bool,
    pub reflection_use_screen_copy: bool,
    /// TR `TxNo`; VFXEditor maps this to the AVFX `Tex` table. A cube TEX is
    /// usable by the preview; the client's provider precedence is unverified.
    pub reflection_texture_index: i32,
    /// TR `TFT` filter mode.
    pub reflection_texture_filter: i32,
    pub reflection_calculate_color: i32,
    pub reflection_rate: f32,
    pub reflection_power: f32,
    /// TC1 使用 TLst 引用；只记录资源来源，不改变颜色方程。
    pub texture1_is_shape_mask: bool,
    /// TC1 块存在且启用。
    pub texture1_enabled: bool,
    pub texture1_use_screen_copy: bool,
    pub draw_mode: i32,
    /// `DsDt`/`DsDw`：深度测试/写入。
    pub depth_test: bool,
    pub depth_write: bool,
    /// TD 扭曲贴图序号（-1 = 无扭曲）。
    pub texture_distortion_index: i32,
    pub distortion_power: f32,
    pub distortion_targets: u32,
    pub uvd_origin: [f32; 2],
    pub uvd_scale: [f32; 2],
    pub uvd_rotation: f32,
    pub uvd_by_pixel_position: bool,
    /// TD 引用的 UvSet 序号。
    pub distortion_uv_set: i32,
    pub distortion_borders: [i32; 2],
    pub distortion_filter: i32,
    pub texture_palette_index: i32,
    pub palette_offset: f32,
    pub palette_border: i32,
    pub palette_filter: i32,
    /// 原始 CulT：0 双面、1 留正面、2 留背面、3 每实例先背面后正面。
    pub cull_mode: i32,
    /// 内嵌绘制模型序号（文件 `Modl` 顺序）。
    pub model_index: usize,
    pub morph: Option<VfxModelMorph>,
    /// `DsSp` and file-level `SPFR` used by the post-depth soft pass.
    pub soft_particle: bool,
    pub soft_particle_fade_range: f32,
    /// `DOTy/DpOf`: Legacy (0) or FixedIntervalNDC (1) depth offset.
    pub depth_offset_type: i32,
    pub depth_offset: f32,
}

/// 从解析后的 avfx 构建的采样运行时（拷贝子集，构建后与文件解耦）。
#[derive(Debug, Clone)]
pub struct VfxRuntime {
    file: AvfxFile,
    /// 目标模型的特效绑点表（id → 模型空间偏移；空表 = 全部原点）。
    bind_points: Vec<crate::parser::VfxBindPoint>,
    /// Explicit target provider; None keeps static preview admission.
    binder_targets: Option<Vec<VfxBinderTargetSnapshot>>,
    character_bones: Option<std::collections::HashMap<String, VfxBinderMatrix>>,
    /// Independent resolved Character object source (BTPT=0).
    binder_object: Option<VfxBinderObjectSnapshot>,
    /// Ordered host target objects, independent of the caster's providers.
    binder_target_objects: Option<Vec<VfxBinderTargetObjectSnapshot>>,
    binder_listener: Option<VfxBinderListener>,
    simple_slot_captures: Option<std::sync::Arc<VfxSimpleSlotCaptures>>,
    damage_circle_caster: Option<VfxDamageCircleSource>,
    damage_circle_targets: Vec<Option<VfxDamageCircleSource>>,
    weapon_trail_current: VfxWeaponTrailPoints,
    weapon_trail_targets: Vec<VfxWeaponTrailPoints>,
    /// Fixed listener VFX scale for this preview; independent of target bases.
    vfx_scale: f32,
    /// Fixed resolved Document +0x38 getter, including host-side revision.
    document_scale: Option<[f32; 3]>,
    /// Fixed Document update result; host provider/history remain external.
    document_transform: VfxDocumentTransform,
    /// Fixed camera snapshot in the target/particle coordinate space.
    camera_position: Option<[f32; 3]>,
    binder_camera: Option<VfxBinderCameraSnapshot>,
    camera_binder: Option<VfxCameraBinderSnapshot>,
    /// Explicit replay input, shared across all Spline constructors in this runtime.
    client_binder_random: Option<(
        client_random::VfxClientRandomCell,
        VfxClientRandomState,
        VfxClientTrigMode,
    )>,
    client_random_reset: client_random::RandomResetPolicy,
    client_binder_curves: Option<binder_curves::VfxClientBinderCurveEnvironment>,
    client_color_curves: Option<VfxClientColorCurveDefaults>,
    client_particle_curves: Option<particle_curves::VfxClientParticleCurveEnvironment>,
    client_model_skin_curves: Option<model_skin_curves::VfxClientModelSkinCurveEnvironment>,
    model_skin_host: Option<model_skin_target::TargetEnvironment>,
    model_skin_creation_order: Option<model_skin_target::CreationOrderEnvironment>,
    /// Explicit preview owner's raw Euler rotation, independent of the view.
    preview_camera_host_rotation: Option<VfxBinderMatrix>,
    /// Resolved Document depth override (+0x94), separate from scale.
    document_depth_offset: f32,
    /// 采样硬上限，超出丢弃。
    continuous_parents: unstick::SampleMap,
    has_detached_links: bool,
    max_quads: usize,
}

/// 发射器实例的基准变换（子发射器经父链继承；根发射器 = 绑点偏移）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct EmitterBase {
    position: [f32; 3],
    orientation: [f32; 4],
    /// Sum of inherited Euler Z angles; Powder does not inherit parent X/Y.
    rotation_z: f32,
    scale: [f32; 3],
    linear: [[f32; 3]; 3],
    /// Nearest Point Binder or Document's separate +0x30 getter. It must not be folded
    /// into the main matrix: ordinary PICd 2/3/8 children skip this getter.
    auxiliary_matrix: VfxBinderMatrix,
    /// Linear/Spline Binder's +0x128 positions for connected ribbons.
    connected_points: Option<[[f32; 3]; 2]>,
    /// Start-target ordinal passed by the Item Binder factory to its particle descendants.
    binder_target: Option<i32>,
    /// Ancestor Point Binder's independent cached +0x138 output.
    depth_offset_multiplier: f32,
}

impl EmitterBase {
    fn root(bind_offset: [f32; 3]) -> Self {
        Self {
            position: bind_offset,
            orientation: [0.0, 0.0, 0.0, 1.0],
            rotation_z: 0.0,
            scale: [1.0; 3],
            linear: VFX_IDENTITY_BASIS,
            auxiliary_matrix: VfxBinderMatrix::IDENTITY,
            connected_points: None,
            binder_target: None,
            depth_offset_multiplier: 1.0,
        }
    }

    /// 发射器本地点 → 世界，完整保留父链线性变换。
    fn transform_point(&self, point: [f32; 3]) -> [f32; 3] {
        let rotated = basis_transform(self.linear, point);
        [
            self.position[0] + rotated[0],
            self.position[1] + rotated[1],
            self.position[2] + rotated[2],
        ]
    }

    /// 本地四元数 → 世界。
    fn rotate_quat(&self, quat: [f32; 4]) -> [f32; 4] {
        quat_mul(self.orientation, quat)
    }
}

fn timeline_root_binder_index(timeline: &AvfxTimeline, item_binder_index: i32) -> i32 {
    let item_binder_index = signed_byte_index(item_binder_index);
    if item_binder_index < 0 {
        signed_byte_index(timeline.binder_index)
    } else {
        item_binder_index
    }
}

/// Point applies the property translation before the target matrix (client
/// 0x1403c1ca3); only this constant, independent-axis subset is modeled.
fn static_point_binder_position(binder: &AvfxBinder) -> Option<[f32; 3]> {
    let properties = binder.properties_start.as_ref()?;
    let data = binder.data.as_ref()?;
    let spring = data.spring_strength.as_ref()?;
    let position = &properties.position;
    // The client stores bTSc as a byte and Point tests only zero vs nonzero.
    if binder.binder_type != 0
        || binder.life >= 0
        || matches!(binder.rotation_type as i8, 1..=3)
        || binder.transform_scale as u8 == 0
        || binder.vfx_scale_enabled
        || binder.vfx_scale_depth_offset
        || binder.vfx_scale_interpolation
        || binder.transform_scale_depth_offset
        || binder.transform_scale_interpolation
        || binder.bet
        || binder.properties_1.is_some()
        || binder.properties_2.is_some()
        || binder.properties_goal.is_some()
        || properties.bind_point_type != 0
        || properties.bind_target_point_type != 3
        || !matches!(properties.binder_name.as_str(), "" | "null")
        || properties.bind_point_id != binder.bind_point_id
        || properties.generate_delay != 0
        || properties.coord_update_frame != -1
        || properties.ring_enabled
        || position.axis_connect != 0
        || position.axis_connect_random != 0
        || position.random_x.is_some()
        || position.random_y.is_some()
        || position.random_z.is_some()
        || spring.pre_behavior != 0
        || spring.post_behavior != 0
        || spring.random_type != 0
        || spring.keys.len() != 1
        || spring.keys[0].time != 0
        || spring.keys[0].z != 1.0
        || data.spring_strength_random.is_some()
        || data.carry_over_factor.is_some()
        || data.carry_over_factor_random.is_some()
        || data.distance.is_some()
        || data.distance_random.is_some()
        || !data.source.scalars.is_empty()
        || !data.source.curves.keys().all(|name| name == "SpS")
        || !data.source.curve3s.is_empty()
        || !data.source.color_curves.is_empty()
    {
        return None;
    }
    let axis = |curve: Option<&AvfxCurve>| match curve {
        None => Some(0.0),
        Some(curve)
            if curve.pre_behavior == 0
                && curve.post_behavior == 0
                && curve.random_type == 0
                && curve.keys.len() == 1
                && curve.keys[0].time == 0
                && curve.keys[0].z.is_finite() =>
        {
            Some(curve.keys[0].z)
        }
        _ => None,
    };
    Some([
        axis(position.x.as_ref())?,
        axis(position.y.as_ref())?,
        axis(position.z.as_ref())?,
    ])
}

/// Local Point inputs for the explicit matrix source. bStG belongs to Linear's
/// endpoint direction. Point ignores the three Camera-only scaling bits at
/// definition +0x2a. Its rotation switch reads only modes 1, 2 and 3. Random
/// curves, external identities and full child factories remain separate.
fn local_point_binder_curves(
    binder: &AvfxBinder,
    age: f32,
    total_age: f32,
) -> Option<VfxPointBinderCurves> {
    point_binder_curves(binder, age, total_age, false)
}

fn point_binder_curves(
    binder: &AvfxBinder,
    age: f32,
    total_age: f32,
    client: bool,
) -> Option<VfxPointBinderCurves> {
    let properties = binder.properties_start.as_ref()?;
    let data = binder.data.as_ref()?;
    let spring = data.spring_strength.as_ref()?;
    let plain_curve = |curve: &AvfxCurve| {
        (client || curve.random_type == 0)
            && curve.pre_behavior <= 3
            && curve.post_behavior <= 3
            && curve.keys.iter().all(|key| {
                key.interpolation <= 2 && [key.x, key.y, key.z].into_iter().all(f32::is_finite)
            })
    };
    let position = &properties.position;
    if binder.binder_type != 0
        || binder.properties_1.is_some()
        || binder.properties_2.is_some()
        || binder.properties_goal.is_some()
        || !matches!(properties.bind_point_type as u8 & 3, 0 | 1)
        || !matches!(properties.bind_target_point_type, 0..=3)
        || (properties.bind_target_point_type == 3
            && (properties.bind_point_id < 0 || properties.bind_point_id != binder.bind_point_id))
        || properties.ring_enabled
        || position.axis_connect & 15 > 9
        || position.axis_connect_random & 15 > 9
        || (!client
            && (position.axis_connect != 0
                || position.axis_connect_random != 0
                || position.random_x.is_some()
                || position.random_y.is_some()
                || position.random_z.is_some()))
        || !plain_curve(spring)
        || [
            &position.x,
            &position.y,
            &position.z,
            &position.random_x,
            &position.random_y,
            &position.random_z,
        ]
        .into_iter()
        .flatten()
        .any(|curve| !plain_curve(curve))
        || data
            .spring_strength_random
            .as_ref()
            .is_some_and(|c| !client || !plain_curve(c))
        || data.carry_over_factor.is_some()
        || data.carry_over_factor_random.is_some()
        || data.distance.is_some()
        || data.distance_random.is_some()
        || !data.source.scalars.is_empty()
        || !data
            .source
            .curves
            .keys()
            .all(|name| name == "SpS" || client && name == "SpSR")
        || !data.source.curve3s.is_empty()
        || !data.source.color_curves.is_empty()
    {
        return None;
    }
    Some(VfxPointBinderCurves {
        spring: spring.value_at(age, total_age, 1.0),
        position: position.evaluate_at(age, total_age, 0.0),
    })
}

/// Admission for the existing static staged path, independent of explicit sources.
fn static_linear_binder_factor(binder: &AvfxBinder) -> Option<f32> {
    if [&binder.properties_start, &binder.properties_goal].into_iter().flatten()
        .any(|p| p.bind_target_point_type == 3 && p.bct as u8 & 3 != 0)
        || binder.life >= 0
        || binder
            .properties_start
            .as_ref()
            .is_some_and(|point| point.generate_delay != 0)
        || binder.transform_scale as u8 == 0
        || binder.start_to_global_direction
        || binder.vfx_scale_enabled
        || binder.vfx_scale_depth_offset
        || binder.vfx_scale_interpolation
        || binder.transform_scale_depth_offset
        || binder.transform_scale_interpolation
        || binder.following_target_orientation
        || binder.bet
    {
        return None;
    }
    local_linear_binder_factor(binder)
}

/// Deterministic local Linear curve inputs evaluated on the Binder's own clocks.
/// Random readers remain excluded: the native start Pos reader runs twice.
fn local_linear_binder_curves(
    binder: &AvfxBinder,
    age: f32,
    total_age: f32,
) -> Option<VfxLinearBinderCurves> {
    matches!(binder.binder_type, 1 | 4)
        .then(|| local_dual_binder_curves(binder, age, total_age))
        .flatten()
}

fn local_spline_binder_curves_mode(
    binder: &AvfxBinder,
    age: f32,
    total_age: f32,
    client_random: bool,
) -> Option<VfxLinearBinderCurves> {
    if binder.binder_type != 2
        || [binder.properties_1.as_ref(), binder.properties_2.as_ref()]
            .into_iter()
            .flatten()
            .any(|p| {
                !p.ring_position
                    .into_iter()
                    .chain([p.ring_radius])
                    .all(f32::is_finite)
            })
    {
        return None;
    }
    local_dual_binder_curves_mode(binder, age, total_age, client_random)
}

fn local_dual_binder_curves(
    binder: &AvfxBinder,
    age: f32,
    total_age: f32,
) -> Option<VfxLinearBinderCurves> {
    local_dual_binder_curves_mode(binder, age, total_age, false)
}

fn local_dual_binder_curves_mode(
    binder: &AvfxBinder,
    age: f32,
    total_age: f32,
    client_random: bool,
) -> Option<VfxLinearBinderCurves> {
    let start = binder.properties_start.as_ref()?;
    let goal = binder.properties_goal.as_ref()?;
    let data = binder.data.as_ref()?;
    let factor = data.carry_over_factor.as_ref();
    if binder.binder_type == 2 && factor.is_none() && !client_random {
        return None;
    }
    let plain_curve = |curve: &AvfxCurve| {
        (client_random || curve.random_type == 0)
            && curve.pre_behavior <= 3
            && curve.post_behavior <= 3
            && (client_random || !curve.keys.is_empty())
            && curve.keys.iter().all(|key| {
                key.interpolation <= 2 && [key.x, key.y, key.z].into_iter().all(f32::is_finite)
            })
    };
    let supported_point = |point: &crate::parser::AvfxBinderProperties| {
        matches!(point.bind_point_type as u8 & 3, 0 | 1)
            && matches!(point.bind_target_point_type, 0..=3)
            && (point.bind_target_point_type != 3 || point.bind_point_id >= 0)
            && !point.ring_enabled
            && (if client_random {
                point.position.axis_connect & 15 <= 9
                    && point.position.axis_connect_random & 15 <= 9
            } else {
                point.position.axis_connect == 0 && point.position.axis_connect_random == 0
            })
            && (client_random
                || (point.position.random_x.is_none()
                    && point.position.random_y.is_none()
                    && point.position.random_z.is_none()))
            && [
                &point.position.x,
                &point.position.y,
                &point.position.z,
                &point.position.random_x,
                &point.position.random_y,
                &point.position.random_z,
            ]
            .into_iter()
            .flatten()
            .all(plain_curve)
    };
    if !matches!(binder.binder_type, 1 | 2 | 4)
        || !matches!(binder.rotation_type as i8, 0..=3)
        || (binder.binder_type == 2
            && (binder.document_scale_enabled || binder.adjust_to_screen_enabled || binder.ify))
        || (binder.binder_type != 2
            && (binder.properties_1.is_some() || binder.properties_2.is_some()))
        || (start.bind_target_point_type == 3 && binder.bind_point_id != start.bind_point_id)
        || !supported_point(start)
        || !supported_point(goal)
        || factor.is_some_and(|factor| !plain_curve(factor))
        || data.spring_strength.is_some()
        || data.spring_strength_random.is_some()
        || data
            .carry_over_factor_random
            .as_ref()
            .is_some_and(|curve| !client_random || !plain_curve(curve))
        || data.distance.is_some()
        || data.distance_random.is_some()
        || !data.source.scalars.is_empty()
        || !data
            .source
            .curves
            .keys()
            .all(|name| name == "COF" || (client_random && name == "COFR"))
        || !data.source.curve3s.is_empty()
        || !data.source.color_curves.is_empty()
    {
        return None;
    }
    let start_position = start.position.evaluate_at(age, total_age, 0.0);
    Some(VfxLinearBinderCurves {
        factor: factor.map_or(0.0, |factor| factor.value_at(age, total_age, 0.0)),
        start_position,
        goal_position: goal.position.evaluate_at(age, total_age, 0.0),
        // Deterministic readers return the same result on the second call.
        start_position_after: start.position.evaluate_at(age, total_age, 0.0),
    })
}

/// Fixed preview admission stays constant; dynamic curves require persistent
/// playback and an explicitly supplied target snapshot.
fn local_linear_binder_factor(binder: &AvfxBinder) -> Option<f32> {
    if [
        binder.properties_start.as_ref()?,
        binder.properties_goal.as_ref()?,
    ]
    .iter()
    .any(|point| {
        point.bind_target_point_type != 3
            || point.bind_point_type as u8 & 3 != 0
            || !matches!(point.binder_name.as_str(), "" | "null")
    }) {
        return None;
    }
    let factor = binder.data.as_ref()?.carry_over_factor.as_ref()?;
    if factor.pre_behavior != 0
        || factor.post_behavior != 0
        || factor.keys.len() != 1
        || factor.keys[0].time != 0
        || [
            binder.properties_start.as_ref()?,
            binder.properties_goal.as_ref()?,
        ]
        .into_iter()
        .any(|point| point.coord_update_frame != -1 || point.position != Default::default())
    {
        return None;
    }
    local_linear_binder_curves(binder, 0.0, 0.0).map(|curves| curves.factor)
}

/// Preserve local components and the complete parent matrix without decomposing
/// shear or zero scales. Optional inheritance uses separate scalar/Euler getters.
#[derive(Clone, Copy, Debug)]
struct EmitterTransform {
    base: EmitterBase,
    position: [f32; 3],
    orientation: [f32; 4],
    rotation_z: f32,
    scale: [f32; 3],
    coord_compute_order: i32,
}

impl EmitterTransform {
    fn world(self) -> EmitterBase {
        EmitterBase {
            position: self.position,
            orientation: self.base.rotate_quat(self.orientation),
            rotation_z: self.base.rotation_z + self.rotation_z,
            scale: std::array::from_fn(|axis| self.base.scale[axis] * self.scale[axis]),
            linear: basis_mul(
                self.base.linear,
                coordinate_basis(self.coord_compute_order, self.orientation, self.scale),
            ),
            depth_offset_multiplier: self.base.depth_offset_multiplier,
            auxiliary_matrix: self.base.auxiliary_matrix,
            connected_points: self.base.connected_points,
            binder_target: self.base.binder_target,
        }
    }
}

#[derive(Clone)]
struct EmitterAnimation<'a> {
    parameter_values: Option<parameter_link::Values>,
    shape_first: Option<EmitterShapeFirst>,
    emitter: &'a AvfxEmitter,
    clock: InstanceClock,
    base: EmitterBase,
    binder_base: EmitterBase,
    direction: [f32; 3],
    parent: Option<EmitterParent<'a>>,
    /// Staged snapshots resolve the same parent inputs without borrowing a
    /// temporary ancestor animation. They still use the child transform path.
    sampled_parent: Option<EmitterParentFrame>,
    parent_components: ParentComponents<'a>,
    creation_angle: [f32; 3],
    random: SplitMix64,
}

#[derive(Clone, Copy)]
struct EmitterParent<'a> {
    animation: &'a EmitterAnimation<'a>,
    birth: f32,
    detached: Option<unstick::ContinuousLink>,
    transform: EmitterBase,
    motion: motion::InjectionMotion,
    binding: ShapeBinding,
}

#[derive(Clone, Copy)]
struct EmitterParentFrame {
    displacement: Option<[f32; 3]>,
    birth: EmitterBase,
    now: EmitterBase,
    motion: motion::InjectionMotion,
    bound: Option<[f32; 3]>,
}

impl EmitterAnimation<'_> {
    fn model_injection_direction(&self, frame: f32, rng: &mut SplitMix64) -> [f32; 3] {
        let ages = self.clock.ages(frame);
        let mut first_rng = SplitMix64::seeded(self.random.clone().next_u64(), 0, 0, 0x4941_4E47);
        let first: [u16; 3] = std::array::from_fn(|_| first_rng.next_u64() as u16);
        let mut angles = [0.0; 3];
        for axis in (0..3).rev() {
            angles[axis] = cone::curve_value_at(
                &self.emitter.injection_angle[axis],
                &self.emitter.injection_angle_random[axis],
                ages,
                first[axis],
                rng,
            );
        }
        // 0x1403cf650 uses fixed XYZ and +Z, independent of Emit.ROT.
        quat_rotate(quat_from_euler(0, angles), [0.0, 0.0, 1.0])
    }

    fn model_shape_rotation(&self, age: f32, rng: &mut SplitMix64) -> [f32; 4] {
        let ages = self.clock.ages(age);
        let Some(AvfxEmitterData::Model(data)) = &self.emitter.data else {
            return [0.0, 0.0, 0.0, 1.0];
        };
        // Shape angles share emitter-instance random state at birth and while bound.
        let seed = self.random.clone().next_u64() ^ 0x5348_4150;
        let mut angles = [0.0; 3];
        for axis in (0..3).rev() {
            angles[axis] = if let Some(EmitterShapeFirst::Model(first)) = self.shape_first {
                cone::curve_value_at(
                    &data.rotation.angles[axis],
                    &data.rotation.angles_random[axis],
                    ages,
                    first[axis],
                    rng,
                )
            } else if matches!(data.rotation.angles_random[axis].random_type & 7, 3..=5) {
                cone::curve_value_at(
                    &data.rotation.angles[axis],
                    &data.rotation.angles_random[axis],
                    ages,
                    0,
                    rng,
                )
            } else {
                curve_value_seeded_at(
                    &data.rotation.angles[axis],
                    &data.rotation.angles_random[axis],
                    ages,
                    0.0,
                    seed ^ axis as u64,
                )
            };
        }
        quat_from_euler(i32::from(data.rotation.order as u8), angles)
    }

    // The stateless sampler has a nominal one-frame input cadence. Staged playback
    // keeps the actual previous transform, including fractional and repeated updates.
    fn continuous_world_delta(
        &self,
        item: &AvfxEmitterItem,
        age: f32,
        position: [f32; 3],
    ) -> [f32; 3] {
        if !item.inherit_parent_velocity {
            return [0.; 3];
        }
        let previous = if age <= 0.0 {
            [0.; 3]
        } else {
            self.at((age - 1.0).max(0.0)).position
        };
        std::array::from_fn(|axis| position[axis] - previous[axis])
    }

    fn at(&self, age: f32) -> EmitterTransform {
        self.at_with_gravity(age, None)
    }

    fn at_with_gravity(&self, age: f32, gravity_offset: Option<f32>) -> EmitterTransform {
        self.at_with_gravity_at(age, self.clock.ages(age), gravity_offset)
    }

    fn at_with_gravity_at(
        &self,
        age: f32,
        ages: CurveAges,
        gravity_offset: Option<f32>,
    ) -> EmitterTransform {
        let frame = age;
        let range = self.clock.motion_range(age);
        let mut rng = self.random.clone();
        let mut pos = eval3_seeded_at(&self.emitter.position, ages, 0.0, rng.next_u64());
        let mut curve_rot = eval3_seeded_at(&self.emitter.rotation, ages, 0.0, rng.next_u64());
        let mut scale = eval3_seeded_at(&self.emitter.scale, ages, 1.0, rng.next_u64());
        if let Some(values) = self.parameter_values {
            scale = values.apply_xyz(0, scale);
            curve_rot = values.apply_xyz(1, curve_rot);
            pos = values.apply_xyz(2, pos);
        }
        let mut rot = std::array::from_fn(|axis| curve_rot[axis] + self.creation_angle[axis]);
        // Construction prewarm freezes the external parent. A finished emitter
        // retains its last transform while its descendants retire.
        let parent_age = self
            .clock
            .finish_frame()
            .map_or(frame, |end| frame.min(end))
            .max(0.0);
        if self
            .parent
            .is_some_and(|parent| parent.motion.has_optional_components())
            || self
                .sampled_parent
                .is_some_and(|parent| parent.motion.has_optional_components())
        {
            let inherited = self.parent_components.at(parent_age);
            for axis in 0..3 {
                rot[axis] += inherited.rotation[axis];
                scale[axis] *= inherited.scale[axis];
            }
        }
        let orientation = quat_from_euler(self.emitter.rotation_order, rot);
        let parent_frame = self.sampled_parent.or_else(|| {
            self.parent.map(|parent| {
                let now_frame = parent.birth + parent_age;
                let now = parent.animation.at(now_frame).world();
                let inherited = parent.detached.map_or(now, |link| {
                    link.sample(parent_age, self.clock, parent.transform, now, false)
                        .value()
                        .apply(now)
                });
                EmitterParentFrame {
                    displacement: None,
                    birth: parent.transform,
                    now: inherited,
                    motion: parent.motion,
                    bound: parent.binding.position(parent.animation, now_frame, now),
                }
            })
        });
        let (base, mut position) = if let Some(parent) = parent_frame {
            let displacement = parent.displacement.unwrap_or_else(|| {
                parent.motion.emitter_displacement(
                    self.emitter,
                    if self.sampled_parent.is_some() {
                        self.clock.frame_for_curve_total(ages.total)
                    } else {
                        frame
                    },
                    self.clock,
                    self.random.clone().next_u64() ^ 0x454D_4F54,
                )
            });
            for axis in 0..3 {
                pos[axis] += displacement[axis];
            }
            let position = parent.motion.translate(
                coordinate_translation(self.emitter.coord_compute_order, pos, orientation, scale),
                parent.birth,
                parent.now,
                parent.bound,
                self.binder_base,
            );
            let mut base = parent.motion.parent(parent.birth, parent.now);
            base.auxiliary_matrix = self.binder_base.auxiliary_matrix;
            base.linear = parent
                .motion
                .drawing_parent_with_auxiliary(base.linear, base.auxiliary_matrix.basis);
            (base, position)
        } else {
            let mut base = self.base;
            base.linear = basis_mul(base.linear, base.auxiliary_matrix.basis);
            (
                base,
                self.base
                    .transform_point(self.base.auxiliary_matrix.transform_point(
                        coordinate_translation(
                            self.emitter.coord_compute_order,
                            pos,
                            orientation,
                            scale,
                        ),
                    )),
            )
        };
        position[1] += gravity_offset.unwrap_or_else(|| {
            integration::looped_curve_range(
                &self.emitter.gravity,
                &self.emitter.gravity_random,
                range,
                f64::from(self.clock.loop_start),
                f64::from(self.clock.loop_end),
                rng.next_u64(),
            )
            .displacement as f32
        });
        EmitterTransform {
            base,
            position,
            orientation,
            rotation_z: rot[2],
            scale,
            coord_compute_order: self.emitter.coord_compute_order,
        }
    }
}

#[derive(Clone, Copy)]
enum ShapeBinding {
    Center,
    ModelVertex { vertex: [f32; 3], random_seed: u64 },
    ConeModel { index: i16, random_seed: u64 },
    CylinderModel { index: i16, random_seed: u64 },
    SphereModel { index: i16, random_seed: u64 },
}

impl ShapeBinding {
    fn position(
        self,
        animation: &EmitterAnimation,
        frame: f32,
        world: EmitterBase,
    ) -> Option<[f32; 3]> {
        match self {
            Self::Center => Some(world.position),
            Self::ModelVertex {
                vertex,
                random_seed,
            } => {
                // Bound Always curves still lack client callback history.
                let mut rng = SplitMix64::seeded(random_seed, frame.floor() as u64, 0, 0x4249_4E44);
                Some(world.transform_point(quat_rotate(
                    animation.model_shape_rotation(frame, &mut rng),
                    vertex,
                )))
            }
            Self::ConeModel { index, random_seed } => {
                cone_model::position(animation, frame, world, index, random_seed)
            }
            Self::CylinderModel { index, random_seed } => {
                cylinder_model::position(animation, frame, world, index, random_seed)
            }
            Self::SphereModel { index, random_seed } => {
                sphere_model::position(animation, frame, world, index, random_seed)
            }
        }
    }
}

struct SpawnInjection {
    position: [f32; 3],
    direction: motion::InjectionDirection,
    velocity: [f32; 3],
    binding: ShapeBinding,
}

/// Color has its own parent clock: a child's curve loop does not rewind its
/// parent, and Initial snapshots survive the child's local curve loops.
struct EmitterColorAnimation<'a> {
    emitter: &'a AvfxEmitter,
    emitter_index: usize,
    instance_seed: u64,
    clock: InstanceClock,
    parent: ParentColor<'a>,
}

impl EmitterColorAnimation<'_> {
    fn at(&self, frame: f32) -> [f32; 4] {
        self.at_ages(frame, self.clock.ages(frame))
    }

    fn at_ages(&self, frame: f32, ages: CurveAges) -> [f32; 4] {
        let seed = SplitMix64::seeded(
            self.emitter_index as u64 ^ 0xE417,
            0,
            self.instance_seed,
            0xC010,
        )
        .next_u64();
        let color = color_curve_seeded_at(&self.emitter.color, ages, seed);
        self.parent.apply(color, frame)
    }
}

#[derive(Clone, Copy)]
enum ParentColor<'a> {
    None,
    Initial([f32; 4]),
    Always {
        animation: &'a EmitterColorAnimation<'a>,
        birth: f32,
    },
}

impl<'a> ParentColor<'a> {
    fn new(mode: i32, animation: &'a EmitterColorAnimation<'a>, birth: f32) -> Self {
        match mode {
            1 => Self::Initial(animation.at(birth)),
            // The client constructor maps both 2 and 8 to the live-parent branch.
            2 | 8 => Self::Always { animation, birth },
            _ => Self::None,
        }
    }

    fn apply(self, color: [f32; 4], age: f32) -> [f32; 4] {
        let parent = match self {
            Self::None => return color,
            Self::Initial(color) => color,
            Self::Always { animation, birth } => animation.at(birth + age.max(0.0)),
        };
        std::array::from_fn(|axis| parent[axis] * color[axis])
    }
}

/// A complete external root cache, possibly shared by consecutive inputs.
#[derive(Clone, Copy, Debug)]
struct RootTransformSample {
    /// Last input end frame covered by this cache value.
    frame: f32,
    /// First input generation covered by this value; the next sample ends it.
    input_update: usize,
    base: EmitterBase,
}

#[derive(Clone, Copy)]
struct RootTransformHistory<'a> {
    samples: &'a [RootTransformSample],
    sample_frame: f32,
    current_base: EmitterBase,
    file: &'a AvfxFile,
    path: &'a [trace::EmitterSnapshot],
    direction: [f32; 3],
    seed: u64,
}

impl RootTransformHistory<'_> {
    fn sample_at(self, frame: f32) -> Option<RootTransformSample> {
        self.samples
            .iter()
            .find(|sample| sample.frame + 1e-4 >= frame)
            .or_else(|| self.samples.last())
            .copied()
    }
}

/// 一次粒子出生的全部上下文。
#[derive(Clone, Copy)]
struct SpawnContext<'a> {
    /// 粒子年龄（帧，全局=item 起算）。
    age: f32,
    /// Instance age before local-loop writeback.
    total_age: f32,
    clock: InstanceClock,
    /// Birth point, velocity and direction basis in the PICd motion space.
    motion: motion::InjectionMotion,
    /// World position written by a concrete particle collision callback.
    collision_position: Option<[f32; 3]>,
    /// Stored world-Y motion for staged playback; None uses continuous integration.
    gravity_offset: Option<f32>,
    shape_binding: ShapeBinding,
    /// 出生和当前时刻的发射器变换，供 Initial/Always 选择。
    emitter: EmitterTransform,
    emitter_now: EmitterTransform,
    detached_parent: Option<unstick::ParentSrt>,
    /// Ancestor Binder linear transform used by PICd=1/ICbB.
    binder_base: EmitterBase,
    /// Re-evaluate emitter inheritance at a Powder child's birth with the same seed.
    emitter_animation: &'a EmitterAnimation<'a>,
    root_transform_history: Option<RootTransformHistory<'a>>,
    spawn_loop_age: f32,
    parent_color: ParentColor<'a>,
    /// Staged +d0..dc cache, including nonempty prewarm inheritance.
    /// Continuous sampling uses its independent curve evaluator.
    cached_color: Option<[f32; 4]>,
    parameter_values: Option<parameter_link::Values>,
    /// Scale, Euler rotation and position latched by the last property callback.
    /// Drawing and current-input history updates read these without sampling.
    cached_xyz: Option<[[f32; 3]; 3]>,
    cached_textures: Option<particle_curves::VfxClientParticleTextureValues>,
    client_injection: Option<[f32; 3]>,
    /// AvfxMain Revised RGB, applied once after parent-color inheritance.
    revised_color: [f32; 3],
    parent_components: ParentComponents<'a>,
    creation_angle: [f32; 3],
    /// 实例随机种子（随机曲线/颜色随机的确定性播种）。
    seed: u64,
    /// 出生事件与副本的位编码，用于 Powder 子粒子的随机播种。
    create_index: u64,
}

impl SpawnContext<'_> {
    fn parent_now(&self) -> EmitterBase {
        let world = self.emitter_now.world();
        self.detached_parent
            .map_or(world, |cached| cached.apply(world))
    }

    fn curve_ages(&self) -> CurveAges {
        CurveAges {
            local: self.clock.age(self.age),
            total: self.total_age,
        }
    }

    fn bound_position(&self) -> Option<[f32; 3]> {
        self.shape_binding.position(
            self.emitter_animation,
            self.spawn_loop_age + self.age.max(0.0),
            self.emitter_now.world(),
        )
    }

    fn color(&self, particle: &AvfxParticle) -> [f32; 4] {
        let local = self.cached_color.unwrap_or_else(|| {
            color_curve_seeded_at(&particle.color, self.curve_ages(), self.seed)
        });
        let mut color = self.parent_color.apply(local, self.age);
        color[0] *= self.revised_color[0];
        color[1] *= self.revised_color[1];
        color[2] *= self.revised_color[2];
        color
    }

    fn at_age(&self, age: f32) -> Self {
        let frame = self.spawn_loop_age + age.max(0.0);
        let mut now = self.emitter_animation.at(frame);
        let mut binder_base = self.binder_base;
        if let Some(history) = self.root_transform_history {
            let sample_frame = history.sample_frame - (self.age - age);
            if let Some(sample) = history.sample_at(sample_frame) {
                // Only the external cache generation changes here. Instance
                // clocks and immutable ancestor birth paths retain their own
                // ages; prewarm freezes the external source within one input.
                let mut path = history.path.to_vec();
                for snapshot in &mut path {
                    snapshot.input_update = sample.input_update;
                }
                if let Some(animation) = playback::staged_emitter_animation_from_file(
                    history.file,
                    history.current_base,
                    history.samples,
                    history.direction,
                    history.seed,
                    &path,
                ) {
                    now = animation.at(frame);
                    binder_base = animation.binder_base;
                }
            }
        }
        Self {
            // This helper synthesizes a different historical birth, not an
            // original property callback. Never reuse a current XYZ cache there.
            cached_xyz: if age.to_bits() == self.age.to_bits() {
                self.cached_xyz
            } else {
                None
            },
            collision_position: if age.to_bits() == self.age.to_bits() { self.collision_position } else { None },
            cached_textures: if age.to_bits() == self.age.to_bits() {
                self.cached_textures
            } else {
                None
            },
            client_injection: if age.to_bits() == self.age.to_bits() {
                self.client_injection
            } else {
                None
            },
            age,
            total_age: self.clock.ages(age).total,
            emitter_now: now,
            binder_base,
            ..*self
        }
    }
}

impl VfxRuntime {
    pub fn new(file: &AvfxFile) -> Self {
        Self::with_bind_points(file, &[])
    }

    /// 携带武器绑点表构建（avfx Binder 的 `BPID` 经它解析成位置偏移）。
    pub fn with_bind_points(file: &AvfxFile, bind_points: &[crate::parser::VfxBindPoint]) -> Self {
        Self {
            file: file.clone(),
            bind_points: bind_points.to_vec(),
            binder_targets: None,
            character_bones: None,
            binder_object: None,
            binder_target_objects: None,
            binder_listener: None,
            simple_slot_captures: None,
            damage_circle_caster: None,
            damage_circle_targets: Vec::new(),
            weapon_trail_current: [None; 2],
            weapon_trail_targets: Vec::new(),
            vfx_scale: 1.0,
            document_scale: None,
            document_transform: VfxDocumentTransform::new(
                file.global.revised_rotation,
                file.global.revised_scale,
                file.global.revised_position,
                VfxBinderMatrix::IDENTITY,
                None,
            ),
            camera_position: None,
            binder_camera: None,
            camera_binder: None,
            client_binder_random: None,
            client_random_reset: client_random::RandomResetPolicy::Owned,
            client_binder_curves: None,
            client_color_curves: None,
            client_particle_curves: None,
            client_model_skin_curves: None,
            model_skin_host: None,
            model_skin_creation_order: None,
            preview_camera_host_rotation: None,
            document_depth_offset: 0.0,
            continuous_parents: Default::default(),
            has_detached_links: file
                .emitters
                .iter()
                .flat_map(|e| e.particle_items.iter().chain(&e.emitter_items))
                .any(|i| i.enabled && unstick::enabled(i)),
            max_quads: 4096,
        }
    }

    /// Supply the client TLS random snapshot and CRT dispatch for Binder replay.
    /// Reset/seek restores this snapshot; Document REST keeps consuming it.
    /// Polyline/model/Trigger draws share this input. Other consumers still
    /// require complete client stream integration.
    pub fn with_client_binder_random_state(
        mut self,
        state: VfxClientRandomState,
        mode: VfxClientTrigMode,
    ) -> Self {
        self.client_binder_random =
            Some((client_random::VfxClientRandomCell::new(state), state, mode));
        self.client_random_reset = client_random::RandomResetPolicy::Owned;
        self
    }

    /// Attach to an explicitly ordered multi-document preview stream. The
    /// host coordinates replay reset; new playback and individual reset keep
    /// consuming the stream, while per-resource curve caches still reset.
    /// Runtime Clone isolates its cell and restores normal owned reset behavior.
    pub fn with_shared_client_random_stream(
        mut self,
        stream: &VfxSharedRandomStream,
        mode: VfxClientTrigMode,
    ) -> Self {
        self.client_binder_random = Some((stream.cell.share(), stream.snapshot(), mode));
        self.client_random_reset = client_random::RandomResetPolicy::HostManaged;
        self
    }

    pub fn client_binder_random_state(&self) -> Option<VfxClientRandomState> {
        self.client_binder_random
            .as_ref()
            .map(|(state, _, _)| state.get())
    }

    /// Retain Col First bytes and evaluate active Always channels on each
    /// staged property callback using the explicit shared stream. Requires
    /// with_client_binder_random_state. Other constructor/curve consumers
    /// still need complete replay; ModelSkin curves have a separate explicit
    /// environment below. This is not full TLS/provider replay.
    pub fn with_client_color_curve_defaults(
        mut self,
        defaults: VfxClientColorCurveDefaults,
    ) -> Self {
        self.client_color_curves = Some(defaults);
        self
    }

    /// Include common particle TC1/TP and conditional Gra/ARs/VR First states,
    /// then Col and Scl/Rot/Pos First/property reads in the shared stream.
    /// Current drawing reads the retained XYZ property cache; staged particle
    /// gravity and VR/ARs use saved First and shared definition dispatch.
    /// Production factories resolve birth velocity/basis before prewarm;
    /// injection displacement retains each input step. Requires the explicit
    /// Color environment. Full shape/Common factories, large-angle CRT,
    /// texture and emitter constructors still need replay.
    pub fn with_client_particle_constructor(mut self) -> Self {
        self.client_particle_curves =
            Some(particle_curves::VfxClientParticleCurveEnvironment::default());
        self
    }

    /// Supply the bytes already present when the game's scratch allocator
    /// handed a Smpl spawner its slots. Resetting playback replays the captures.
    pub fn with_simple_slot_captures(
        mut self,
        captures: std::sync::Arc<VfxSimpleSlotCaptures>,
    ) -> Result<Self, String> {
        captures.validate(&self.file)?;
        self.simple_slot_captures = Some(captures);
        Ok(self)
    }

    /// Enable ModelSkin-owned First and property/numeric curve caches. Requires
    /// the explicit Color environment and shared stream. Numeric replay assumes
    /// the admitted model receiver succeeds unless an explicit target snapshot
    /// gates it. Full target/provider replay remains.
    pub fn with_client_model_skin_curve_defaults(
        mut self,
        defaults: VfxClientModelSkinCurveDefaults,
    ) -> Self {
        self.client_model_skin_curves =
            Some(model_skin_curves::VfxClientModelSkinCurveEnvironment::new(
                defaults,
                self.file.particles.len(),
            ));
        self
    }

    /// Compare ModelSkin resource creation across documents of the same host group.
    /// Reset the coordinator once before resetting all documents. Independent
    /// Runtime clones preserve their own constructor prefix and isolate the counter.
    pub fn with_shared_model_skin_creation_order(
        mut self,
        order: &VfxModelSkinCreationOrder,
    ) -> Self {
        self.model_skin_creation_order =
            Some(model_skin_target::CreationOrderEnvironment::new(order));
        self
    }

    /// Gate retained ModelSkin Numeric using explicit host targets. Failed
    /// queries preserve the last complete Aura packet; generation changes
    /// retire the original object's callbacks. Reset accepts the current host.
    /// Omit this input to retain legacy static admission behavior.
    pub fn with_model_skin_target_snapshot(mut self, snapshot: VfxModelSkinTargetSnapshot) -> Self {
        self.model_skin_host = Some(model_skin_target::TargetEnvironment::new(snapshot));
        self
    }

    /// Select the current character or a target-list ordinal from the emitter
    /// that constructed each particle. Nested emitters inherit their root selector.
    pub fn with_model_skin_character_list(
        mut self,
        current: VfxModelSkinTargetInput,
        targets: Vec<VfxModelSkinTargetInput>,
    ) -> Self {
        self.model_skin_host = Some(model_skin_target::TargetEnvironment::from_list(current, targets));
        self
    }

    fn color_curve_environment(
        &self,
    ) -> Result<Option<color_curves::VfxClientColorCurveEnvironment>, String> {
        if (self.client_model_skin_curves.is_some() || self.client_particle_curves.is_some())
            && self.client_color_curves.is_none()
        {
            return Err("ModelSkin curve replay requires an explicit Color environment".into());
        }
        if self.client_model_skin_curves.is_some() {
            for particle in &self.file.particles {
                if let AvfxParticleData::ModelSkin(data) = &particle.data {
                    for axes in [&data.fresnel_rotation, &data.uv_point_density] {
                        if axes.axis_connect & 15 > 9 || axes.axis_connect_random & 15 > 9 {
                            return Err(
                                "ModelSkin curve replay requires valid XYZ connection codes".into(),
                            );
                        }
                    }
                }
            }
        }
        self.client_color_curves
            .map(|defaults| {
                self.client_binder_random
                    .as_ref()
                    .map(|(random, _, mode)| {
                        color_curves::VfxClientColorCurveEnvironment::new(defaults, random)
                            .with_model_skin(self.client_model_skin_curves.as_ref())
                            .with_particle_constructor(self.client_particle_curves.as_ref())
                            .with_particle_math(*mode)
                    })
                    .ok_or_else(|| {
                        "client Color replay requires an explicit shared random snapshot".into()
                    })
            })
            .transpose()
    }

    /// Enable owner-local First bytes and the shared dual-target factor or Camera distance
    /// reader cache. Requires an explicit client random snapshot and resolved compiled
    /// defaults; no live global empty descriptor/vector values are inferred.
    /// Starts with fresh lazy COF descriptors. Reset/seek restores that cache;
    /// Document REST preserves it. Current target snapshots never consume RNG.
    pub fn with_client_binder_curve_defaults(
        mut self,
        defaults: VfxClientBinderCurveDefaults,
    ) -> Self {
        self.client_binder_curves = Some(binder_curves::VfxClientBinderCurveEnvironment::new(
            defaults,
            self.file.binders.len(),
        ));
        self
    }

    fn spline_binder_curves(
        &self,
        binder: &AvfxBinder,
        age: f32,
        total: f32,
    ) -> Option<VfxLinearBinderCurves> {
        local_spline_binder_curves_mode(binder, age, total, self.client_binder_curves.is_some())
    }

    fn staged_linear_binder_curves(
        &self,
        binder: &AvfxBinder,
        age: f32,
        total: f32,
    ) -> Option<VfxLinearBinderCurves> {
        if !matches!(binder.binder_type, 1 | 4) {
            return None;
        }
        local_dual_binder_curves_mode(
            binder,
            age,
            total,
            self.client_binder_curves.is_some() && self.client_binder_random.is_some(),
        )
    }

    fn staged_point_binder_curves(
        &self,
        binder: &AvfxBinder,
        age: f32,
        total: f32,
    ) -> Option<VfxPointBinderCurves> {
        point_binder_curves(
            binder,
            age,
            total,
            self.client_binder_curves.is_some() && self.client_binder_random.is_some(),
        )
    }

    fn evaluate_point_curves(
        &self,
        index: usize,
        state: binder_curves::VfxClientPointBinderCurveState,
        ages: [f32; 2],
    ) -> VfxPointBinderCurves {
        self.client_binder_random
            .as_ref()
            .expect("validated Binder RNG")
            .0
            .with_mut(|random| {
                self.client_binder_curves.as_ref().unwrap().point(
                    index,
                    state,
                    &self.file.binders[index],
                    ages,
                    random,
                )
            })
    }

    fn dual_binder_first(&self, binder: &AvfxBinder) -> Option<VfxClientDualBinderCurveState> {
        let environment = self.client_binder_curves.as_ref()?;
        self.client_binder_random.as_ref()?.0.with_mut(|random| {
            VfxClientDualBinderCurveState::construct_from_authored(
                binder,
                environment.defaults,
                random,
            )
        })
    }

    fn evaluate_dual_binder_curves(
        &self,
        index: usize,
        state: Option<VfxClientDualBinderCurveState>,
        age: f32,
        total: f32,
    ) -> VfxLinearBinderCurves {
        let binder = &self.file.binders[index];
        match state {
            Some(state) => self
                .client_binder_random
                .as_ref()
                .expect("validated client Binder RNG")
                .0
                .with_mut(|random| {
                    self.client_binder_curves
                        .as_ref()
                        .expect("validated compiled Binder curve environment")
                        .evaluate(index, state, binder, [age, total], random)
                }),
            None => local_dual_binder_curves(binder, age, total)
                .expect("validated deterministic dual Binder curves"),
        }
    }

    fn reset_client_binder_random_state(&mut self) {
        if let Some(order) = &mut self.model_skin_creation_order {
            order.reset();
        }
        if let Some((state, initial, _)) = &mut self.client_binder_random {
            if self.client_random_reset == client_random::RandomResetPolicy::Owned {
                state.set(*initial);
            } else {
                // Remember this document's actual reconstruction boundary for
                // an independent Clone, without rewinding its peers.
                *initial = state.get();
            }
        }
        if let Some(curves) = &self.client_binder_curves {
            curves.reset();
        }
        if let Some(curves) = &self.client_model_skin_curves {
            curves.reset();
        }
        if let Some(curves) = &self.client_particle_curves {
            curves.reset();
        }
    }

    fn next_client_binder_random_word(&self) -> u16 {
        let (state, _, _) = self
            .client_binder_random
            .as_ref()
            .expect("validated client Binder random snapshot");
        state.next_u16()
    }

    /// Supply an initial resolved ElementId provider. Missing IDs are query
    /// failures, with no static-point fallback. Playback accepts later snapshots.
    pub fn with_binder_target_snapshot(
        mut self,
        targets: &[VfxBinderTargetSnapshot],
    ) -> Result<Self, String> {
        Self::validate_binder_target_snapshot(targets)?;
        self.binder_targets = Some(targets.to_vec());
        Ok(self)
    }

    /// Install the resident caster's posed bones in the same space as its ElementIds.
    /// An empty provider reports a failed query for each requested bone.
    pub fn set_character_bones(
        &mut self,
        bones: std::collections::HashMap<String, VfxBinderMatrix>,
    ) -> Result<(), String> {
        if bones.values().any(|m| {
            !m.basis
                .into_iter()
                .flatten()
                .chain(m.position)
                .all(f32::is_finite)
        }) {
            return Err("Character bone matrix must be finite".into());
        }
        self.character_bones = Some(bones);
        Ok(())
    }

    /// Convert pre-computed bone world * ElementId local matrices into an explicit
    /// target provider. Preserve all affine columns, including mirrored/sheared axes.
    pub fn bind_point_matrix_targets(
        points: &[crate::parser::VfxBindPoint],
        matrices: &[[f32; 16]],
    ) -> Result<Vec<VfxBinderTargetSnapshot>, String> {
        let targets = points
            .iter()
            .zip(matrices.iter().copied())
            .map(|(point, matrix)| VfxBinderTargetSnapshot {
                id: point.id,
                matrix: VfxBinderMatrix {
                    basis: std::array::from_fn(|column| {
                        std::array::from_fn(|row| matrix[column * 4 + row])
                    }),
                    position: [matrix[12], matrix[13], matrix[14]],
                },
            })
            .collect::<Vec<_>>();
        Self::validate_binder_target_snapshot(&targets)?;
        Ok(targets)
    }

    fn validate_binder_target_snapshot(targets: &[VfxBinderTargetSnapshot]) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        for target in targets {
            if !ids.insert(target.id) {
                return Err("duplicate Binder target ID".into());
            }
            if !target
                .matrix
                .basis
                .into_iter()
                .flatten()
                .chain(target.matrix.position)
                .all(f32::is_finite)
            {
                return Err("Binder target matrix must be finite".into());
            }
        }
        Ok(())
    }

    /// Supply BTPT=0 object fields independently of the ElementId provider.
    /// This does not infer an object from ID=0, a skeleton root or Document.
    pub fn with_binder_object_snapshot(
        mut self,
        object: VfxBinderObjectSnapshot,
    ) -> Result<Self, String> {
        object.validate()?;
        self.binder_object = Some(object);
        Ok(self)
    }

    fn particle_collision_world(&self) -> Option<&std::sync::Arc<dyn VfxGroundRaycast>> {
        match self.binder_listener.as_ref()? {
            VfxBinderListener::Action { collision, .. } => Some(collision),
            VfxBinderListener::Character => None,
        }
    }

    fn has_resolved_binder_sources(&self) -> bool {
        self.character_bones.is_some()
            || self.binder_targets.is_some()
            || self.binder_object.is_some()
            || self.binder_target_objects.is_some()
            || self.camera_binder.is_some()
    }

    /// Install the ordered target list used by Point/Linear Scheduler and Item
    /// factories. Empty lists use the caster only in the Point Scheduler branch;
    /// Linear Scheduler and target-list Items consume without creating an object.
    pub fn with_binder_target_objects(
        mut self,
        objects: &[VfxBinderTargetObjectSnapshot],
    ) -> Result<Self, String> {
        Self::validate_binder_target_objects(objects)?;
        self.binder_target_objects = Some(objects.to_vec());
        Ok(self)
    }

    fn validate_binder_target_objects(
        objects: &[VfxBinderTargetObjectSnapshot],
    ) -> Result<(), String> {
        if objects.len() > 256 {
            return Err("Binder target object limit".into());
        }
        for source in objects {
            Self::validate_binder_target_snapshot(&source.targets)?;
            if let Some(object) = source.object {
                object.validate()?;
            }
            if !source.vfx_scale.is_finite() {
                return Err("Binder target listener scale must be finite".into());
            }
        }
        Ok(())
    }

    /// Supply the listener installed by the owning Document for FitGround and DamageCircle queries.
    pub fn with_binder_listener(mut self, listener: VfxBinderListener) -> Result<Self, String> {
        if let VfxBinderListener::Action { command_matrix, .. } = &listener
            && !command_matrix.basis.into_iter().flatten().chain(command_matrix.position).all(f32::is_finite)
        {
            return Err("Binder listener matrix must be finite".into());
        }
        self.binder_listener = Some(listener);
        Ok(self)
    }

    /// Supply independent BPTP=2 providers for the caster and the ordered targets.
    pub fn with_damage_circle_sources(mut self, caster: Option<VfxDamageCircleSource>, targets: Vec<Option<VfxDamageCircleSource>>) -> Self {
        self.damage_circle_caster = caster;
        self.damage_circle_targets = targets;
        self
    }

    fn supports_damage_circle(&self, target_list: bool, coordinate: i32) -> bool {
        if matches!(self.binder_listener, Some(VfxBinderListener::Character)) {
            return true;
        }
        let supplied = |ordinal, object, elements: &[VfxBinderTargetSnapshot], source: Option<&VfxDamageCircleSource>| {
            self.binder_listener.as_ref().and_then(|l| l.point_override(ordinal, coordinate, object, elements)).is_some()
                || match source {
                    Some(VfxDamageCircleSource::Model(_)) => self.binder_listener.is_some(),
                    Some(VfxDamageCircleSource::Resolved(_)) => true,
                    None => false,
                }
        };
        if target_list {
            self.binder_target_objects.as_ref().is_some_and(|objects| objects.iter().enumerate().all(|(i, o)| {
                supplied(i as i32, o.object, &o.targets, self.damage_circle_targets.get(i).and_then(Option::as_ref))
            }))
        } else {
            supplied(-1, self.binder_object, self.binder_targets.as_deref().unwrap_or_default(), self.damage_circle_caster.as_ref())
        }
    }

    fn supports_element_name(&self, point: &crate::parser::AvfxBinderProperties, caster: bool) -> bool {
        // C012 uses the numeric selector for every Element query. The resident
        // Character listener consults the bone name only when BPID's byte is zero.
        matches!(point.binder_name.as_str(), "" | "null")
            || match self.binder_listener {
                Some(VfxBinderListener::Action { .. }) => true,
                Some(VfxBinderListener::Character) => {
                    point.bind_point_id as u8 != 0 || (caster && self.character_bones.is_some())
                }
                None => false,
            }
    }

    fn supports_binder_target_sources(&self, binder: &AvfxBinder) -> bool {
        [
            binder.properties_start.as_ref(),
            binder.properties_goal.as_ref(),
        ]
        .into_iter()
        .flatten()
        .all(|point| {
            if point.bind_point_type as u8 & 3 == 1 && self.binder_target_objects.is_none() {
                return false;
            }
            match point.bind_target_point_type {
                0 => {
                    self.binder_object.is_some()
                        || (point.bind_point_type as u8 & 3 == 1
                            && self.binder_target_objects.is_some())
                }
                1 => self.binder_listener.is_some(),
                2 => self.supports_damage_circle(point.bind_point_type as u8 & 3 == 1, point.bct),
                3 => {
                    self.supports_element_name(point, point.bind_point_type as u8 & 3 == 0)
                        && (self.binder_listener.is_some() || point.bct as u8 & 3 == 0)
                }
                _ => false,
            }
        })
    }

    fn resolved_point_target(
        &self,
        point: &crate::parser::AvfxBinderProperties,
        following: bool,
        target_index: i32,
    ) -> Option<VfxBinderTarget> {
        if target_index < 0 && point.bind_target_point_type == 3 && !self.has_resolved_binder_sources() {
            return self.bind_points.iter().find(|p| p.id == point.bind_point_id as u32)
                .map(|p| VfxBinderTarget::from_matrix(p.local_matrix(), following));
        }
        let (object, elements, damage) = if target_index < 0 {
            (self.binder_object, self.binder_targets.as_deref().unwrap_or_default(), self.damage_circle_caster.as_ref())
        } else {
            let i = target_index as usize;
            let target = self.binder_target_objects.as_ref()?.get(i)?;
            (target.object, target.targets.as_slice(), self.damage_circle_targets.get(i).and_then(Option::as_ref))
        };
        let listener = self.binder_listener.as_ref();
        let override_point = listener.and_then(|l| l.point_override(target_index, point.bct, object, elements));
        let matrix = if let Some(matrix) = override_point {
            matrix
        } else {
            match point.bind_target_point_type {
                0 => if let Some(l) = listener { l.origin(object?) } else { object?.matrix() },
                1 => listener?.fit_ground(object?)?,
                2 => damage?.query(listener, self.binder_object, object)?,
                3 => {
                    let id = point.bind_point_id as u32;
                    if let Some(l @ VfxBinderListener::Action { .. }) = listener {
                        l.element(id, point.bct, object, elements)
                            .or_else(|| object.map(|o| l.apply_command(o.matrix())))?
                    } else if matches!(listener, Some(VfxBinderListener::Character))
                        && id as u8 == 0 && !matches!(point.binder_name.as_str(), "" | "null") {
                        if target_index >= 0 { return None; }
                        *self.character_bones.as_ref()?.get(&point.binder_name)?
                    } else { binder_listener::find_element(elements, id)? }
                }
                _ => return None,
            }
        };
        let [x, y, z] = matrix.basis;
        let p = matrix.position;
        Some(VfxBinderTarget::from_matrix(
            [
                x[0], x[1], x[2], 0.0, y[0], y[1], y[2], 0.0, z[0], z[1], z[2], 0.0, p[0], p[1],
                p[2], 1.0,
            ],
            following,
        ))
    }

    fn point_listener_scale(&self, target_index: i32, scale: &mut f32) -> bool {
        if target_index < 0 {
            *scale = self.vfx_scale;
            return true;
        }
        let Some(source) = self
            .binder_target_objects
            .as_ref()
            .and_then(|sources| sources.get(target_index as usize))
        else {
            return false;
        };
        *scale = source.vfx_scale;
        true
    }

    /// Supply a fixed listener VFX scale. Per-update changes require Binder
    /// history inputs, which are not yet modeled by this runtime constructor.
    pub fn with_vfx_scale(mut self, scale: f32) -> Result<Self, String> {
        if !scale.is_finite() {
            return Err("VFX listener scale must be finite".into());
        }
        self.vfx_scale = scale;
        Ok(self)
    }

    /// Fixed resolved Document scale getter, separate from the Document
    /// matrix/revised transform and listener VFX scale. Dynamic scale and
    /// camera compensation still require their own runtime inputs.
    pub fn with_document_scale(mut self, scale: [f32; 3]) -> Result<Self, String> {
        if !scale.into_iter().all(f32::is_finite) {
            return Err("Document scale must be finite".into());
        }
        self.document_scale = Some(scale);
        Ok(self)
    }

    /// Supply the fixed host affine matrix consumed by Document +0x20.
    /// Root revision is composed before this host matrix. Binder query
    /// targets must already be resolved in the same coordinate space.
    pub fn with_document_matrix(mut self, host: VfxBinderMatrix) -> Result<Self, String> {
        self.document_transform = self.document_transform_for_host(host)?;
        Ok(self)
    }

    fn document_transform_for_host(
        &self,
        host: VfxBinderMatrix,
    ) -> Result<VfxDocumentTransform, String> {
        if !host
            .basis
            .into_iter()
            .flatten()
            .chain(host.position)
            .all(f32::is_finite)
        {
            return Err("Document host matrix must be finite".into());
        }
        Ok(VfxDocumentTransform::new(
            self.file.global.revised_rotation,
            self.file.global.revised_scale,
            self.file.global.revised_position,
            host,
            None,
        ))
    }

    fn document_scale(&self) -> [f32; 3] {
        self.document_scale.unwrap_or(self.document_transform.scale)
    }

    /// Supply a fixed camera in the same space as targets and particles.
    /// This enables bTSd and ZBMs/ZBMd in continuous previews. Dynamic camera
    /// snapshots and Binder query-age caching need per-update host inputs.
    pub fn with_camera_position(mut self, position: [f32; 3]) -> Result<Self, String> {
        if !position.into_iter().all(f32::is_finite) {
            return Err("VFX camera position must be finite".into());
        }
        self.camera_position = Some(position);
        if let Some(camera) = self.binder_camera.as_mut() {
            camera.position = position;
        }
        Ok(self)
    }

    /// Supply all three resolved Binder camera fields. RoTp=1 copies basis,
    /// RoTp=2 uses the parallel vector, and RoTp=3 uses position. A position
    /// alone cannot authorize camera-facing Binder playback.
    pub fn with_binder_camera_snapshot(
        mut self,
        camera: VfxBinderCameraSnapshot,
    ) -> Result<Self, String> {
        camera.validate()?;
        if self
            .camera_binder
            .as_ref()
            .is_some_and(|input| input.camera != camera)
        {
            return Err("Camera Binder requires a complete Camera snapshot".into());
        }
        self.camera_position = Some(camera.position);
        self.binder_camera = Some(camera);
        Ok(self)
    }

    fn supports_binder_camera(&self, binder: &AvfxBinder) -> bool {
        match binder.rotation_type as i8 {
            0 => true,
            1..=3 => self.binder_camera.is_some(),
            _ => binder.binder_type == 0,
        }
    }

    /// Supply complete resolved Camera inputs. Ordinary RoTp snapshots do not
    /// supply inverse view, constructor storage or query partial writes.
    pub fn with_camera_binder_snapshot(
        mut self,
        snapshot: VfxCameraBinderSnapshot,
    ) -> Result<Self, String> {
        self.validate_camera_binder_snapshot(&snapshot)?;
        self.install_camera_binder_snapshot(snapshot);
        Ok(self)
    }

    fn validate_camera_binder_snapshot(
        &self,
        snapshot: &VfxCameraBinderSnapshot,
    ) -> Result<(), String> {
        snapshot.validate()?;
        if snapshot.root_flag_f4 != self.file.global.ags_enabled {
            return Err("Camera root+f4 must match the file's compiled bAGS value".into());
        }
        if snapshot.samples.iter().any(|sample| {
            self.file
                .binders
                .get(sample.binder_index)
                .is_none_or(|binder| binder.binder_type != 3)
        }) {
            return Err("Camera sample references an invalid Camera Binder".into());
        }
        Ok(())
    }

    /// Supply the preview owner's raw Euler angles in radians before the
    /// initial Camera view. A new Camera uses the original Common storage
    /// defaults; these angles are independent of camera, bones and revised
    /// root rotation. Generic resolved snapshots keep their explicit sources.
    pub fn with_preview_camera_host_rotation(mut self, angles: [f32; 3]) -> Result<Self, String> {
        if !angles.into_iter().all(f32::is_finite) {
            return Err("preview Camera host rotation must be finite".into());
        }
        if self.camera_binder.is_some() {
            return Err("preview host rotation must be supplied before initial Camera view".into());
        }
        self.preview_camera_host_rotation =
            Some(VfxBinderMatrix::root_revision(angles, [1.0; 3], [0.0; 3]));
        Ok(self)
    }

    /// Use the renderer's actual view and authored compiled root fields.
    /// bAGS-off Camera does not read query/constructor storage sources. For
    /// bAGS-on uses explicit object/ElementId providers for caster queries;
    /// unknown point sources or host rotation remain capability failures. An
    /// explicit preview owner supplies fresh Common storage for Timeline birth.
    pub fn with_preview_camera_view(mut self, view: VfxCameraViewSnapshot) -> Result<Self, String> {
        view.validate()?;
        let snapshot = self.preview_camera_binder_snapshot(view);
        if let Some(snapshot) = &snapshot {
            self.validate_camera_binder_snapshot(snapshot)?;
        }
        self.camera_position = Some(view.camera.position);
        self.binder_camera = Some(view.camera);
        if let Some(snapshot) = snapshot {
            self.install_camera_binder_snapshot(snapshot);
        }
        Ok(self)
    }

    fn preview_camera_binder_snapshot(
        &self,
        view: VfxCameraViewSnapshot,
    ) -> Option<VfxCameraBinderSnapshot> {
        self.file
            .binders
            .iter()
            .any(|binder| binder.binder_type == 3)
            .then(|| VfxCameraBinderSnapshot {
                inverse_view: view.inverse_view,
                camera: view.camera,
                screen_height: view.screen_height,
                root_flag_f4: self.file.global.ags_enabled,
                ify_scale: None,
                // Emitter-owner 3bfeff..3bff66 reads compiled root a0..a8/94..9c.
                document_rotation: if self.file.global.ags_enabled {
                    VfxBinderMatrix::root_revision(
                        self.file.global.revised_rotation,
                        [1.0; 3],
                        [0.0; 3],
                    )
                } else {
                    VfxBinderMatrix::IDENTITY
                },
                root_position: if self.file.global.ags_enabled {
                    self.file.global.revised_position
                } else {
                    [0.0; 3]
                },
                timeline: self
                    .preview_camera_host_rotation
                    .map(VfxCameraBinderTimelineSnapshot::for_new_object),
                samples: Vec::new(),
            })
    }

    fn install_camera_binder_snapshot(&mut self, snapshot: VfxCameraBinderSnapshot) {
        self.camera_position = Some(snapshot.camera.position);
        self.binder_camera = Some(snapshot.camera);
        self.camera_binder = Some(snapshot);
    }

    fn camera_binder_frame(&self, age: f32) -> Option<VfxCameraBinderFrame> {
        let input = self.camera_binder.as_ref()?;
        Some(VfxCameraBinderFrame {
            age,
            root_flag_f4: input.root_flag_f4,
            inverse_view: input.inverse_view,
            camera: input.camera,
            document_scale: self.document_scale(),
            screen_height: input.screen_height,
            ify_scale: input.ify_scale,
        })
    }

    fn camera_binder_sample(&self, index: usize) -> Option<&VfxCameraBinderSample> {
        self.camera_binder
            .as_ref()?
            .samples
            .iter()
            .find(|sample| sample.binder_index == index)
    }

    fn supports_camera_caster_sources(&self, index: usize) -> bool {
        let Some(point) = self
            .file
            .binders
            .get(index)
            .and_then(|binder| binder.properties_start.as_ref())
        else {
            return false;
        };
        // 3bef20's caster branch uses BPTP's packed three bits and BPID's
        // byte; it never chooses a target-list entry based on BPT.
        match point.bind_target_point_type as u8 & 7 {
            0 => self.binder_object.is_some(),
            1 => self.binder_listener.is_some(),
            2 => self.supports_damage_circle(false, point.bct),
            3 => {
                self.binder_targets.is_some()
                    && self.supports_element_name(point, true)
                    && (point.bct as u8 & 3 == 0 || self.binder_listener.is_some())
                    && !point.ring_enabled
            }
            _ => false,
        }
    }

    fn camera_binder_query(
        &self,
        index: usize,
        scale: &mut [f32; 3],
        vfx: &mut f32,
        depth: &mut f32,
    ) -> bool {
        if let Some(sample) = self.camera_binder_sample(index) {
            return sample.apply_query(scale, vfx, depth);
        }
        if !self.supports_camera_caster_sources(index) {
            return false;
        }
        let binder = &self.file.binders[index];
        let mut point = binder.properties_start.as_ref().unwrap().clone();
        point.bind_target_point_type = (point.bind_target_point_type as u8 & 7) as i32;
        point.bind_point_id = point.bind_point_id as u8 as i32;
        VfxCameraBinderState::query_caster(
            binder,
            self.camera_binder.as_ref().unwrap().camera.position,
            scale,
            vfx,
            depth,
            || self.resolved_point_target(&point, binder.following_target_orientation, -1),
            |value| self.point_listener_scale(-1, value),
        )
    }

    fn camera_binder_distance(
        &self,
        index: usize,
        age: f32,
        total: f32,
        first: Option<VfxClientScalarCurveState>,
    ) -> Option<f32> {
        if let Some(value) = self
            .camera_binder_sample(index)
            .and_then(|sample| sample.distance)
        {
            return Some(value);
        }
        let data = self.file.binders.get(index)?.data.as_ref()?;
        let value = match first {
            Some(first) => {
                let environment = self.client_binder_curves.as_ref()?;
                self.client_binder_random.as_ref()?.0.with_mut(|rng| {
                    environment.camera_distance(index, first, data, [age, total], rng)
                })
            }
            None => data
                .distance
                .as_ref()
                .map_or(0.0, |curve| curve.value_at(age, total, 0.0)),
        };
        value.is_finite().then_some(value)
    }

    fn supports_camera_distance(&self, index: usize, input: &VfxCameraBinderSnapshot) -> bool {
        let binder = &self.file.binders[index];
        let has_rng = self.client_binder_curves.is_some() && self.client_binder_random.is_some();
        if input
            .samples
            .iter()
            .any(|s| s.binder_index == index && s.distance.is_some())
        {
            return true;
        }
        binder.supports_camera_distance_curves(has_rng)
    }

    fn camera_binder_first(&self, index: usize) -> Option<VfxClientScalarCurveState> {
        let environment = self.client_binder_curves.as_ref()?;
        let binder = &self.file.binders[index];
        let empty_mode = environment.defaults.empty_scalar_random_type;
        Some(self.client_binder_random.as_ref()?.0.with_mut(|rng| {
            // Common constructs the start/goal XYZ First bytes before Camera's distance byte.
            for point in [&binder.properties_start, &binder.properties_goal]
                .into_iter()
                .flatten()
            {
                VfxClientVectorCurveState::construct_first(&point.position, empty_mode, rng, false);
            }
            let mode = binder
                .data
                .as_ref()
                .and_then(|d| d.distance_random.as_ref())
                .filter(|c| !c.keys.is_empty())
                .map_or(empty_mode, |c| c.random_type);
            VfxClientScalarCurveState::construct(mode, rng)
        }))
    }

    fn supports_camera_binder(&self, index: usize, timeline: bool) -> bool {
        let Some(input) = &self.camera_binder else {
            return false;
        };
        self.supports_camera_binder_input(index, timeline, input)
    }

    fn supports_camera_binder_input(
        &self,
        index: usize,
        timeline: bool,
        input: &VfxCameraBinderSnapshot,
    ) -> bool {
        let Some(binder) = self.file.binders.get(index) else {
            return false;
        };
        binder.binder_type == 3
            && self.supports_camera_distance(index, input)
            && (!input.root_flag_f4 || !timeline || input.timeline.is_some())
            && (!input.root_flag_f4
                || binder.properties_start.is_none()
                || input
                    .samples
                    .iter()
                    .any(|sample| sample.binder_index == index)
                || self.supports_camera_caster_sources(index))
    }

    fn camera_binder_construction(
        &self,
        index: usize,
        age: f32,
        timeline: bool,
    ) -> Option<(
        VfxCameraBinderConstruction,
        Option<VfxClientScalarCurveState>,
    )> {
        if !self.supports_camera_binder(index, timeline) {
            return None;
        }
        let input = self.camera_binder.as_ref()?;
        let owner = if timeline && input.root_flag_f4 {
            let source = input.timeline.as_ref()?;
            VfxCameraBinderOwner::Timeline {
                host_rotation: source.rotation,
                storage_scale: source.storage_scale,
                local: source.local,
                ancestors: &source.ancestors,
            }
        } else if timeline {
            // +f4 off never reads constructor storage/rotation; the update
            // creates its diagonal auxiliary. These ignored fields are inert.
            VfxCameraBinderOwner::Timeline {
                host_rotation: VfxBinderMatrix::IDENTITY,
                storage_scale: [1.0; 3],
                local: VfxCameraBinderScaleNode {
                    inherits_scale: false,
                    is_timeline: false,
                    scale: [1.0; 3],
                    timeline_scale: [1.0; 3],
                },
                ancestors: &[],
            }
        } else {
            VfxCameraBinderOwner::Emitter {
                document_rotation: input.document_rotation,
            }
        };
        let frame = self.camera_binder_frame(age)?;
        let first = self.camera_binder_first(index);
        let birth = VfxCameraBinderState::construct_with_distance(
            &self.file.binders[index],
            frame,
            |age, total| {
                self.camera_binder_distance(index, age, total, first)
                    .unwrap_or(f32::NAN)
            },
            owner,
            input.root_position,
            |scale, vfx, depth| self.camera_binder_query(index, scale, vfx, depth),
        );
        birth.state.is_finite().then_some((birth, first))
    }

    /// Supply the resolved Document depth override. Zero retains authored
    /// DpOf; this scalar is independent of Document's matrix and scale getter.
    pub fn with_document_depth_offset(mut self, offset: f32) -> Result<Self, String> {
        if !offset.is_finite() {
            return Err("Document depth offset must be finite".into());
        }
        self.document_depth_offset = offset;
        Ok(self)
    }

    fn particle_depth_offset(
        &self,
        ctx: &SpawnContext,
        particle: &AvfxParticle,
        position: [f32; 3],
    ) -> f32 {
        VfxDepthOffsetParameters {
            document_override: self.document_depth_offset,
            // Without a host camera snapshot, retain the existing continuous
            // approximation. Unsupported flags still block staged admission.
            bias_z_max_scale: self
                .camera_position
                .map_or(1.0, |_| self.file.global.bias_z_max_scale),
            bias_z_max_distance: self.file.global.bias_z_max_distance,
        }
        .evaluate(
            particle.depth_offset,
            ctx.binder_base.depth_offset_multiplier,
            position,
            self.camera_position.unwrap_or(position),
        )
    }

    fn spawner_depth_offset(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
    ) -> f32 {
        let position = if self.camera_position.is_some()
            && self.file.global.bias_z_max_scale > 1.0
            && self.file.global.bias_z_max_distance > 0.0
        {
            let (parent, drift) = influence_transform(item, ctx);
            particle_position_at(ctx, particle, ctx.curve_ages(), parent.linear, drift)
        } else {
            // The disabled distance branch never reads particle/camera position.
            [0.0; 3]
        };
        self.particle_depth_offset(ctx, particle, position)
    }

    fn revised_color(&self) -> [f32; 3] {
        if self.file.global.revised_color == [0.0; 3] {
            [1.0; 3]
        } else {
            self.file.global.revised_color
        }
    }

    /// timeline item 的绑点偏移（binder_index → binder.BPID → 武器绑点位置）。
    fn bind_offset(&self, binder_index: i32) -> [f32; 3] {
        let Ok(binder_index) = usize::try_from(signed_byte_index(binder_index)) else {
            return [0.0; 3];
        };
        let Some(binder) = self.file.binders.get(binder_index) else {
            return [0.0; 3];
        };
        if binder.bind_point_id < 0 {
            return [0.0; 3];
        }
        self.bind_points
            .iter()
            .find(|point| point.id == binder.bind_point_id as u32)
            .map(|point| point.translate)
            .unwrap_or([0.0; 3])
    }

    /// Resolve a fixed local Linear birth through the native query/update
    /// order. Dynamic provider identities and lifetime belong to playback.
    fn fixed_linear_binder_initialization(
        &self,
        binder: &AvfxBinder,
    ) -> Option<(VfxLinearBinderState, VfxLinearBinderInitialization)> {
        let birth = self.local_linear_binder_construction(binder)?;
        Some((birth.state, birth.initialization?))
    }

    fn local_linear_binder_construction(
        &self,
        binder: &AvfxBinder,
    ) -> Option<VfxLinearBinderConstruction> {
        self.linear_binder_construction_for_targets(
            binder,
            None,
            0.0,
            point_factory::LinearTargetBirth {
                target_indices: [-1, -1],
                delay: 0.0,
            },
        )
        .map(|(birth, _)| birth)
    }

    fn linear_binder_construction_for_targets(
        &self,
        binder: &AvfxBinder,
        staged_index: Option<usize>,
        age: f32,
        birth: point_factory::LinearTargetBirth,
    ) -> Option<(
        VfxLinearBinderConstruction,
        Option<VfxClientDualBinderCurveState>,
    )> {
        if !self.has_resolved_binder_sources()
            && (binder.life >= 0 || binder.properties_start.as_ref()?.generate_delay != 0)
        {
            return None;
        }
        let deterministic = if staged_index.is_some() {
            self.staged_linear_binder_curves(binder, age, age)
        } else {
            local_linear_binder_curves(binder, age, age)
        }
        .filter(|_| {
            (self.has_resolved_binder_sources() || local_linear_binder_factor(binder).is_some())
                && (!binder.transform_scale_depth_offset || self.camera_position.is_some())
                && self.supports_binder_camera(binder)
                && self.supports_binder_target_sources(binder)
        })?;
        let endpoints = [
            binder.properties_start.as_ref()?,
            binder.properties_goal.as_ref()?,
        ];
        let curves = staged_index.and_then(|_| self.dual_binder_first(binder));
        let document_scale = self.document_scale();
        let birth = VfxLinearBinderState::construct(
            binder,
            VfxLinearBinderFrame {
                age,
                query_deadlines: VfxLinearBinderFrame::authored_query_deadlines(binder),
                // Disabled depth never reads this value. Enabled depth must
                // have the explicit camera required above.
                camera_position: self.camera_position.unwrap_or([0.0; 3]),
                camera: self.binder_camera,
                document_scale,
                self_targets: birth.target_indices.map(|index| index < 0),
                root_ags: self.file.global.ags_enabled,
            },
            birth.delay,
            |endpoint| {
                self.resolved_point_target(
                    endpoints[endpoint],
                    binder.following_target_orientation,
                    birth.target_indices[endpoint],
                )
            },
            |endpoint, value| self.point_listener_scale(birth.target_indices[endpoint], value),
            || match (staged_index, curves) {
                (Some(index), Some(first)) => {
                    self.evaluate_dual_binder_curves(index, Some(first), age, age)
                }
                _ => deterministic,
            },
            if self.file.global.ags_enabled {
                VfxBinderMatrix::root_revision(
                    self.file.global.revised_rotation,
                    document_scale,
                    self.file.global.revised_position,
                )
            } else {
                VfxBinderMatrix::IDENTITY
            },
        );
        Some((birth, curves))
    }

    fn local_spline_binder_construction_for_targets(
        &self,
        index: usize,
        age: f32,
        birth: point_factory::LinearTargetBirth,
    ) -> Option<(
        VfxSplineBinderConstruction,
        Option<VfxClientDualBinderCurveState>,
    )> {
        let binder = &self.file.binders[index];
        let mode = self.client_binder_random.as_ref()?.2;
        self.spline_binder_curves(binder, age, age).filter(|_| {
            self.has_resolved_binder_sources()
                && (!binder.transform_scale_depth_offset || self.camera_position.is_some())
                && self.supports_binder_camera(binder)
                && self.supports_binder_target_sources(binder)
        })?;
        let endpoints = [
            binder.properties_start.as_ref()?,
            binder.properties_goal.as_ref()?,
        ];
        let document_scale = self.document_scale();
        let curves = self.dual_binder_first(binder);
        let birth = VfxSplineBinderState::construct_with_client_trig(
            binder,
            VfxLinearBinderFrame {
                age,
                query_deadlines: VfxLinearBinderFrame::authored_query_deadlines(binder),
                // Disabled depth never reads this value. Enabled depth must
                // have the explicit camera required above.
                camera_position: self.camera_position.unwrap_or([0.0; 3]),
                camera: self.binder_camera,
                document_scale,
                self_targets: birth.target_indices.map(|index| index < 0),
                root_ags: self.file.global.ags_enabled,
            },
            birth.delay,
            |endpoint| {
                self.resolved_point_target(
                    endpoints[endpoint],
                    binder.following_target_orientation,
                    birth.target_indices[endpoint],
                )
            },
            |endpoint, value| self.point_listener_scale(birth.target_indices[endpoint], value),
            || self.next_client_binder_random_word(),
            mode,
            || self.evaluate_dual_binder_curves(index, curves, age, age),
            if self.file.global.ags_enabled {
                VfxBinderMatrix::root_revision(
                    self.file.global.revised_rotation,
                    document_scale,
                    self.file.global.revised_position,
                )
            } else {
                VfxBinderMatrix::IDENTITY
            },
        );
        Some((birth, curves))
    }

    fn local_point_binder_construction(
        &self,
        binder: &AvfxBinder,
    ) -> Option<VfxPointBinderConstruction> {
        self.local_point_binder_construction_at_age(binder, 0.0)
    }

    fn local_point_binder_construction_at_age(
        &self,
        binder: &AvfxBinder,
        age: f32,
    ) -> Option<VfxPointBinderConstruction> {
        self.local_point_binder_construction_for_target(
            binder,
            age,
            point_factory::PointTargetBirth {
                target_index: -1,
                delay: binder.properties_start.as_ref()?.generate_delay as i16 as f32,
            },
        )
    }

    fn local_point_binder_construction_for_target(
        &self,
        binder: &AvfxBinder,
        age: f32,
        birth: point_factory::PointTargetBirth,
    ) -> Option<VfxPointBinderConstruction> {
        self.point_binder_construction_for_target(binder, age, birth, None)
            .map(|(value, _)| value)
    }

    fn point_binder_construction_for_target(
        &self,
        binder: &AvfxBinder,
        age: f32,
        birth: point_factory::PointTargetBirth,
        staged_index: Option<usize>,
    ) -> Option<(
        VfxPointBinderConstruction,
        Option<binder_curves::VfxClientPointBinderCurveState>,
    )> {
        if !self.has_resolved_binder_sources()
            && (binder.life >= 0 || binder.properties_start.as_ref()?.generate_delay != 0)
        {
            return None;
        }
        let curves = (if staged_index.is_some() {
            self.staged_point_binder_curves(binder, age, age)
        } else {
            local_point_binder_curves(binder, age, age)
        })
        .filter(|_| {
            (!binder.transform_scale_depth_offset || self.camera_position.is_some())
                && self.supports_binder_camera(binder)
                && self.supports_binder_target_sources(binder)
        })?;
        let document_scale = self.document_scale();
        let first = staged_index.and_then(|_| {
            let env = self.client_binder_curves.as_ref()?;
            self.client_binder_random.as_ref()?.0.with_mut(|random| {
                binder_curves::VfxClientPointBinderCurveState::construct(
                    binder,
                    env.defaults,
                    random,
                )
            })
        });
        let owner = VfxPointBinderState::construct(
            binder,
            VfxPointBinderFrame {
                age,
                query_deadline: VfxPointBinderFrame::authored_query_deadline(binder),
                camera_position: self.camera_position.unwrap_or([0.0; 3]),
                camera: self.binder_camera,
                document_scale,
                self_target: birth.target_index < 0,
                root_revision: self.file.global.ags_enabled.then(|| {
                    VfxBinderMatrix::root_revision(
                        self.file.global.revised_rotation,
                        document_scale,
                        self.file.global.revised_position,
                    )
                }),
            },
            birth.delay,
            || {
                self.resolved_point_target(
                    binder.properties_start.as_ref()?,
                    binder.following_target_orientation,
                    birth.target_index,
                )
            },
            |scale| self.point_listener_scale(birth.target_index, scale),
            || match (staged_index, first) {
                (Some(index), Some(state)) => self.evaluate_point_curves(index, state, [age, age]),
                _ => curves,
            },
        );
        Some((owner, first))
    }

    /// A fixed Linear query failure bypasses the root child factory. Missing
    /// targets must not turn into a generic root at the start point or origin.
    fn fixed_linear_child_ready(&self, binder_index: i32) -> bool {
        let binder = usize::try_from(signed_byte_index(binder_index))
            .ok()
            .and_then(|index| self.file.binders.get(index));
        if self.has_resolved_binder_sources()
            && let Some(birth) =
                binder.and_then(|binder| self.local_point_binder_construction(binder))
        {
            return birth
                .initialization
                .is_some_and(VfxPointBinderInitialization::child_ready);
        }
        binder
            .and_then(|binder| self.fixed_linear_binder_initialization(binder))
            .is_none_or(|(_, initialization)| initialization.child_direction.is_some())
    }

    /// Root transform for the evidence-backed ElementId subset. The target
    /// query drops its orientation unless bFTO is enabled (0x1403bf498).
    /// Independent scale/depth getters consume the fixed listener and Document
    /// inputs. Dynamic bone/provider history and full Binder lifetime remain external.
    fn bind_base(&self, binder_index: i32) -> EmitterBase {
        let binder_index = signed_byte_index(binder_index);
        if binder_index < 0 {
            let document = self.document_transform;
            return EmitterBase {
                position: document.main_matrix.position,
                orientation: [0.0, 0.0, 0.0, 1.0],
                rotation_z: 0.0,
                scale: self.document_scale(),
                linear: document.main_matrix.basis,
                auxiliary_matrix: document.auxiliary_matrix,
                connected_points: None,
                binder_target: None,
                depth_offset_multiplier: 1.0,
            };
        }
        let mut base = EmitterBase::root(self.bind_offset(binder_index));
        let Some(binder) = usize::try_from(binder_index)
            .ok()
            .and_then(|index| self.file.binders.get(index))
        else {
            return base;
        };
        base.binder_target = Some(-1);
        if let Some((state, _)) = self.fixed_linear_binder_initialization(binder) {
            return EmitterBase {
                position: state.matrix.position,
                orientation: [0.0, 0.0, 0.0, 1.0],
                rotation_z: 0.0,
                scale: state.scale,
                linear: state.matrix.basis,
                auxiliary_matrix: state.auxiliary_matrix,
                connected_points: Some([state.start_property_world, state.matrix.position]),
                binder_target: Some(-1),
                depth_offset_multiplier: state.depth_offset_multiplier(binder),
            };
        }
        if self.has_resolved_binder_sources()
            && let Some(birth) = self.local_point_binder_construction(binder)
        {
            let state = birth.state;
            return EmitterBase {
                position: state.matrix.position,
                orientation: [0.0, 0.0, 0.0, 1.0],
                rotation_z: 0.0,
                scale: state.scale,
                linear: state.matrix.basis,
                auxiliary_matrix: state.auxiliary_matrix,
                connected_points: None,
                binder_target: Some(-1),
                depth_offset_multiplier: state.depth_offset_multiplier(binder),
            };
        }
        if let Some(point) = (binder.bind_point_id >= 0)
            .then(|| {
                self.bind_points
                    .iter()
                    .find(|point| point.id == binder.bind_point_id as u32)
            })
            .flatten()
        {
            let target = VfxBinderTarget::from_matrix(
                point.local_matrix(),
                binder.following_target_orientation,
            );
            if binder.following_target_orientation {
                base.orientation = quat_from_euler(0, point.rotate);
            }
            base.linear = target.basis;
            // Point's independent +0x38 getter uses the target-query scale.
            // Linear/Spline need both queried endpoints and their own update.
            if binder.binder_type == 0 {
                let query = target.query_scale(binder, self.vfx_scale, true);
                let query_scale = query.target_scale;
                let document_scale = self.document_scale();
                base.scale = std::array::from_fn(|axis| query_scale[axis] * document_scale[axis]);
                base.auxiliary_matrix = if self.file.global.ags_enabled {
                    VfxBinderMatrix::root_revision(
                        self.file.global.revised_rotation,
                        document_scale,
                        self.file.global.revised_position,
                    )
                } else {
                    VfxBinderMatrix::scale_matrix(base.scale)
                };
                let depth = self
                    .camera_position
                    .map_or(1.0, |camera| target.query_depth_scale(binder, camera));
                base.depth_offset_multiplier = query.depth_offset_multiplier(binder, depth);
            }
        }
        if let Some(position) = static_point_binder_position(binder) {
            base.position = base.transform_point(position);
        }
        base
    }

    fn static_loop_point_binder(&self, binder_index: i32) -> bool {
        let Some(binder) = usize::try_from(signed_byte_index(binder_index))
            .ok()
            .and_then(|index| self.file.binders.get(index))
        else {
            return false;
        };
        static_point_binder_position(binder).is_some()
    }

    fn root_direction(&self, binder_index: i32) -> [f32; 3] {
        let Some(binder) = usize::try_from(signed_byte_index(binder_index))
            .ok()
            .and_then(|index| self.file.binders.get(index))
        else {
            return [0.0; 3];
        };
        if binder.binder_type == 0 {
            // Point emitter factory params +0x18 is the zero vector; target
            // orientation belongs to the Binder matrix, not injection.
            return [0.0; 3];
        }
        if let Some((_, result)) = self.fixed_linear_binder_initialization(binder) {
            return result.child_direction.unwrap_or([0.0; 3]);
        }
        let Some(point) = (binder.bind_point_id >= 0)
            .then(|| {
                self.bind_points
                    .iter()
                    .find(|point| point.id == binder.bind_point_id as u32)
            })
            .flatten()
        else {
            // Binder direction still requires the external parent-bone basis;
            // retain the preview's +Z approximation when no element rotation
            // is available.
            return [0.0, 0.0, 1.0];
        };
        // MDL ElementId stores the local Euler offset in radians. Applying it
        // to the default emitter axis is the portion that is independent of
        // the missing parent-bone/document transform.
        quat_rotate(quat_from_euler(0, point.rotate), [0.0, 0.0, 1.0])
    }

    pub fn max_quads(&self) -> usize {
        self.max_quads
    }

    /// 采样 `time_seconds` 时刻的全部存活粒子四边形（out 先清空）。
    pub fn sample(&self, time_seconds: f32, out: &mut Vec<VfxQuad>) {
        let mut history = polyline::SubmittedHistory::default();
        if let Some(random) = self.client_binder_random_state() {
            history.random = random;
        }
        self.sample_with_polylines(time_seconds, out, &mut history, None);
    }

    fn weapon_cross_section(
        &self,
        selector: i32,
        data: &crate::parser::AvfxParticleDataPolyline,
    ) -> Option<[[f32; 3]; 3]> {
        if !data.bind_weapon {
            return None;
        }
        let hands = match selector {
            -1 => &self.weapon_trail_current,
            i if i >= 0 => self.weapon_trail_targets.get(i as usize)?,
            _ => return None,
        };
        hands
            .get(usize::try_from(data.bind_weapon_type).ok()?)
            .copied()
            .flatten()
    }

    fn sample_with_polylines(
        &self,
        time_seconds: f32,
        out: &mut Vec<VfxQuad>,
        histories: &mut polyline::SubmittedHistory,
        shared_random: Option<&client_random::VfxClientRandomCell>,
    ) {
        let mut previous = std::mem::take(&mut histories.points);
        out.clear();
        let frame = time_seconds * AVFX_FPS;
        let mut draw_order = 0_u64;
        let mut independent_order = 0_u64;
        self.sample_ambient(frame, &mut |ctx, item, particle| {
            if particle.particle_type == Some(ParticleType::ModelSkin) {
                return;
            }
            let counter = if matches!(
                particle.particle_type,
                Some(ParticleType::Decal | ParticleType::DecalRing)
            ) {
                &mut independent_order
            } else {
                &mut draw_order
            };
            let order = *counter;
            *counter += 1;
            if matches!(
                particle.particle_type,
                Some(ParticleType::Model) | Some(ParticleType::LightModel)
            ) {
                return; // 网格粒子走 sample_mesh
            }
            let start = out.len();
            if let AvfxParticleData::Polyline(data) = &particle.data
                && polyline::needs_submitted_points(particle, data)
            {
                if start >= self.max_quads || !data.supports_history(particle) {
                    return;
                }
                let ages = ctx.curve_ages();
                let points = histories
                    .points
                    .entry(ctx.seed)
                    .or_insert_with(|| previous.remove(&ctx.seed).unwrap_or_default());
                if histories.pending || points.is_empty() {
                    polyline::update_draw_history(
                        points,
                        self.weapon_cross_section(
                            ctx.binder_base.binder_target.unwrap_or(-1),
                            data,
                        ),
                        ctx,
                        item,
                        particle,
                        data,
                        ages,
                        || {
                            shared_random.map_or_else(
                                || histories.random.next_u16(),
                                |state| state.next_u16(),
                            )
                        },
                    );
                }
                if let Some(line) =
                    polyline::draw_history(points, ctx, item, particle, data, ages, ages)
                {
                    self.push_quad_at_with_polyline(ctx, item, particle, ages, ages, line, out);
                }
            } else {
                self.push_quad(ctx, item, particle, out);
            }
            for quad in &mut out[start..] {
                quad.draw_order = Some(order);
            }
        });
        histories.pending = false;
        if self.file.global.draw_order == 1 {
            for quad in out.iter_mut() {
                if quad.decal.is_none() {
                    quad.draw_order = quad.draw_order.map(|order| draw_order - 1 - order);
                }
            }
            out.sort_by_key(|quad| {
                (
                    quad.decal.is_some(),
                    if quad.decal.is_some() {
                        0
                    } else {
                        quad.draw_priority
                    },
                    quad.draw_order,
                )
            });
        }
    }

    /// 采样 `time_seconds` 时刻的网格粒子实例（out 先清空）。
    pub fn sample_mesh(&self, time_seconds: f32, out: &mut Vec<VfxMeshInstance>) {
        out.clear();
        let frame = time_seconds * AVFX_FPS;
        let mut draw_order = 0_u64;
        self.sample_ambient(frame, &mut |ctx, item, particle| {
            if matches!(
                particle.particle_type,
                Some(ParticleType::ModelSkin | ParticleType::Decal | ParticleType::DecalRing)
            ) {
                return;
            }
            let order = draw_order;
            draw_order += 1;
            if !matches!(
                particle.particle_type,
                Some(ParticleType::Model) | Some(ParticleType::LightModel)
            ) {
                return;
            }
            let start = out.len();
            self.push_mesh_instance(&ctx, item, particle, out);
            for mesh in &mut out[start..] {
                mesh.draw_order = Some(order);
            }
        });
        if self.file.global.draw_order == 1 {
            for mesh in out.iter_mut() {
                mesh.draw_order = mesh.draw_order.map(|order| draw_order - 1 - order);
            }
            out.sort_by_key(|mesh| (mesh.draw_priority, mesh.draw_order));
        }
    }

    fn update_continuous_parents(&mut self, frame: f32) {
        if !self.has_detached_links {
            return;
        }
        let mut next = Default::default();
        let mut history = unstick::InputHistory {
            previous: &self.continuous_parents,
            next: Some(&mut next),
        };
        self.visit_timelines(frame, |timeline, age, seed| {
            self.sample_timeline(
                timeline,
                age,
                seed,
                &mut history,
                &mut |_, _, _, _| {},
                &mut |_, _, _| {},
            );
        });
        self.continuous_parents = next;
    }

    /// 遍历常驻（scheduler items 指向的）timeline 上 `frame` 时刻存活的所有
    /// 粒子出生事件。每个 scheduler item 都创建独立的 timeline 实例。
    /// 无 scheduler 时回退遍历全部 timeline。
    fn sample_ambient(
        &self,
        frame: f32,
        sink: &mut dyn FnMut(&SpawnContext, &AvfxEmitterItem, &AvfxParticle),
    ) {
        self.visit_timelines(frame, |timeline, age, seed| {
            self.sample_timeline(
                timeline,
                age,
                seed,
                &mut unstick::InputHistory {
                    previous: &self.continuous_parents,
                    next: None,
                },
                &mut |_, _, _, _| {},
                sink,
            );
        });
    }

    fn visit_ambient(
        &self,
        frame: f32,
        effect: &mut dyn FnMut(i32, f32, EmitterBase, u64),
        sink: &mut dyn FnMut(&SpawnContext, &AvfxEmitterItem, &AvfxParticle),
    ) {
        self.visit_timelines(frame, |timeline, age, seed| {
            self.sample_direct_effectors(timeline, age, seed, effect);
            self.sample_timeline(
                timeline,
                age,
                seed,
                &mut unstick::InputHistory {
                    previous: &self.continuous_parents,
                    next: None,
                },
                effect,
                sink,
            );
        });
    }

    fn visit_timelines(&self, frame: f32, mut visit: impl FnMut(&AvfxTimeline, f32, u64)) {
        if !frame.is_finite() || frame < 0.0 {
            return;
        }
        for (scheduler_index, scheduler) in self.file.schedulers.iter().enumerate() {
            for (item_index, item) in scheduler.items.iter().enumerate() {
                if !item.enabled || item.timeline_index < 0 {
                    continue;
                }
                let Some(timeline) = self.file.timelines.get(item.timeline_index as usize) else {
                    continue;
                };
                if frame < item.start_time as f32 {
                    continue;
                }
                let seed = SplitMix64::seeded(
                    scheduler_index as u64,
                    item_index as u64,
                    item.timeline_index as u64,
                    0x5C4D,
                )
                .next_u64();
                visit(timeline, frame - item.start_time as f32, seed);
            }
        }
        if self.file.schedulers.is_empty() {
            for (index, timeline) in self.file.timelines.iter().enumerate() {
                let seed = SplitMix64::seeded(index as u64, 0, 0, 0x714E).next_u64();
                visit(timeline, frame, seed);
            }
        }
    }

    fn sample_direct_effectors(
        &self,
        timeline: &AvfxTimeline,
        frame: f32,
        seed: u64,
        effect: &mut dyn FnMut(i32, f32, EmitterBase, u64),
    ) {
        if !self.fixed_linear_child_ready(timeline.binder_index) {
            return;
        }
        let looping = timeline.loop_start >= 0 && timeline.loop_end > timeline.loop_start;
        for (i, item) in timeline.items.iter().enumerate() {
            let AvfxTimelineItemTarget::Effector(index) = item.target() else {
                continue;
            };
            if !item.enabled
                || !self.fixed_linear_child_ready(item.binder_index)
                || frame < item.start_time as f32
                || (looping && item.start_time >= timeline.loop_end)
            {
                continue;
            }
            let elapsed = frame - item.start_time as f32;
            let life = if item.end_time < 0 {
                f32::INFINITY
            } else {
                item.end_time as f32 - item.start_time as f32
            };
            let period = if looping && item.start_time >= timeline.loop_start {
                (timeline.loop_end - timeline.loop_start) as f32
            } else {
                f32::INFINITY
            };
            let newest = (elapsed / period).floor() as u64;
            let oldest = if life.is_infinite() {
                0
            } else {
                ((elapsed - life) / period).ceil().max(0.) as u64
            };
            let base = self.bind_base(timeline_root_binder_index(timeline, item.binder_index));
            for cycle in oldest.max(newest.saturating_sub(255))..=newest {
                let age = if cycle == 0 {
                    elapsed
                } else {
                    elapsed - cycle as f32 * period
                };
                if age >= 0. && age <= life {
                    effect(
                        index,
                        age,
                        base,
                        SplitMix64::seeded(seed, i as u64, cycle, 0xEF).next_u64(),
                    );
                }
            }
        }
    }

    fn sample_timeline(
        &self,
        timeline: &AvfxTimeline,
        frame: f32,
        instance_seed: u64,
        history: &mut unstick::InputHistory<'_>,
        effect: &mut dyn FnMut(i32, f32, EmitterBase, u64),
        sink: &mut dyn FnMut(&SpawnContext, &AvfxEmitterItem, &AvfxParticle),
    ) {
        if !self.fixed_linear_child_ready(timeline.binder_index) {
            return;
        }
        // LpSt < LpEd 才循环；0..0 表示一次性播放（item 的 EdTm=-1 = 常驻）。
        let local = loop_age(frame, timeline.loop_start, timeline.loop_end);
        let period = f64::from(timeline.loop_end) - f64::from(timeline.loop_start);
        let period_f32 = timeline.loop_end as f32 - timeline.loop_start as f32;
        let loop_index =
            if timeline.loop_end > timeline.loop_start && frame >= timeline.loop_end as f32 {
                ((frame - timeline.loop_start as f32) / period_f32).floor() as u64
            } else {
                0
            };
        let mut sample_cycle = |local: f32, cycle: u64| {
            for (item_index, item) in timeline.items.iter().enumerate() {
                let AvfxTimelineItemTarget::Emitter(emitter_index) = item.target() else {
                    continue;
                };
                if !item.enabled {
                    continue;
                }
                if timeline.loop_end > timeline.loop_start && item.start_time >= timeline.loop_end {
                    continue;
                }
                if local < item.start_time as f32 {
                    continue;
                }
                let Some(emitter) = self.file.emitters.get(emitter_index as usize) else {
                    continue;
                };
                let seed = SplitMix64::seeded(instance_seed, item_index as u64, cycle, 0xE417).next_u64();
                let age = local - item.start_time as f32;
                self.visit_continuous_item_bases(timeline, item.binder_index, age, |ordinal, age, base, direction| {
                    let seed = if ordinal == 0 { seed } else { SplitMix64::seeded(seed, ordinal as u64, 0, 0x424e).next_u64() };
                self.sample_emitter(
                    emitter_index as usize,
                    emitter,
                    InstanceClock::root(
                        emitter,
                        if item.end_time < 0 {
                            -1.0
                        } else {
                            (item.end_time - item.start_time) as f32
                        },
                    ),
                    age,
                    base,
                    base,
                    direction,
                    None,
                    ParentColor::None,
                    ParentComponents::None,
                    [0.0; 3],
                    seed,
                    0,
                    history,
                    effect,
                    sink,
                );
                });
            }
        };
        if let Some(tail) = self.finite_timeline_tail_bound(timeline) {
            const MAX_REPLAYED_TIMELINE_CYCLES: u64 = 256;
            let oldest = ((f64::from(frame) - f64::from(tail)) / period)
                .floor()
                .max(0.0) as u64;
            let oldest = oldest.saturating_sub(1).min(loop_index);
            if loop_index - oldest < MAX_REPLAYED_TIMELINE_CYCLES {
                for cycle in oldest..=loop_index {
                    let cycle_age = if cycle == loop_index {
                        local
                    } else {
                        frame - (cycle as f32 * period_f32)
                    };
                    sample_cycle(cycle_age, cycle);
                }
                return;
            }
        }
        sample_cycle(local, loop_index);
    }

    /// A finite subtree bound lets continuous sampling keep old loop roots
    /// without guessing how many generations can still be visible.
    fn finite_timeline_tail_bound(&self, timeline: &AvfxTimeline) -> Option<f32> {
        if timeline.loop_start < 0
            || timeline.loop_end <= timeline.loop_start
            || (signed_byte_index(timeline.binder_index) >= 0
                && !self.static_loop_point_binder(timeline.binder_index))
        {
            return None;
        }
        let mut tail = 0.0_f32;
        for item in timeline.items.iter().filter(|item| item.enabled) {
            if item.start_time >= timeline.loop_end {
                continue;
            }
            let emitter_index = match item.target() {
                AvfxTimelineItemTarget::Emitter(index) => index,
                AvfxTimelineItemTarget::None | AvfxTimelineItemTarget::Effector(_) => continue,
                AvfxTimelineItemTarget::Clip(_) => return None,
            };
            // Intro items may not restart with the repeated segment.
            if item.start_time < timeline.loop_start || signed_byte_index(item.binder_index) >= 0 {
                return None;
            }
            let emitter = self.file.emitters.get(emitter_index as usize)?;
            let duration = if item.end_time < 0 {
                -1.0
            } else {
                (item.end_time - item.start_time) as f32
            };
            let clock = InstanceClock::root(emitter, duration);
            let subtree = self.finite_emitter_tail_bound(
                emitter_index as usize,
                clock,
                clock.finish_frame(),
                0,
            )?;
            let last_visible = item.start_time as f32 + subtree;
            if !last_visible.is_finite() {
                return None;
            }
            tail = tail.max(last_visible);
        }
        Some(tail.next_up().next_up())
    }

    fn finite_emitter_tail_bound(
        &self,
        emitter_index: usize,
        clock: InstanceClock,
        max_alive: Option<f32>,
        depth: u32,
    ) -> Option<f32> {
        let emitter = self.file.emitters.get(emitter_index)?;
        if emitter.effector_index >= 0 {
            return None;
        }
        let mut tail = 0.0_f32;
        for creation in &emitter.particle_items {
            if !creation.enabled
                || creation.target_index < 0
                || creation.create_probability <= 0
                || !emitter_can_create(emitter, creation)
            {
                continue;
            }
            let particle = self.file.particles.get(creation.target_index as usize)?;
            if creation.parameter_link >= 0 || particle.collision_type != -1 {
                return None;
            }
            let life = clock.max_child_duration(
                particle.life,
                [particle.loop_start, particle.loop_end],
                creation,
            )?;
            let last_visible = last_creation_age(creation, max_alive)? + life;
            if !last_visible.is_finite() {
                return None;
            }
            tail = tail.max(last_visible.next_up().next_up());
        }
        if depth < 4 {
            for creation in &emitter.emitter_items {
                if !creation.enabled
                    || creation.target_index < 0
                    || creation.create_probability <= 0
                    || !emitter_can_create(emitter, creation)
                {
                    continue;
                }
                if creation.parameter_link >= 0 {
                    return None;
                }
                let child = self.file.emitters.get(creation.target_index as usize)?;
                let child_alive = clock.max_child_duration(
                    child.life,
                    [child.loop_start, child.loop_end],
                    creation,
                );
                let nominal_life = if child.life.enabled {
                    child.life.value
                } else {
                    -1.0
                };
                let child_tail = self.finite_emitter_tail_bound(
                    creation.target_index as usize,
                    InstanceClock::root(child, nominal_life),
                    child_alive,
                    depth + 1,
                )?;
                let last_visible = last_creation_age(creation, max_alive)? + child_tail;
                if !last_visible.is_finite() {
                    return None;
                }
                tail = tail.max(last_visible.next_up().next_up());
            }
        }
        Some(tail)
    }

    /// 枚举发射器在 `emitter_frame`（实例出生起算的帧）时刻存活的粒子出生事件。
    /// `base` 为父链基准变换；创建角加到本地 Euler，按本实例的 ROT/CCOT 求值。
    fn sample_emitter(
        &self,
        emitter_index: usize,
        emitter: &AvfxEmitter,
        clock: InstanceClock,
        emitter_frame: f32,
        base: EmitterBase,
        binder_base: EmitterBase,
        direction: [f32; 3],
        parent: Option<EmitterParent<'_>>,
        parent_color: ParentColor<'_>,
        parent_components: ParentComponents<'_>,
        creation_angle: [f32; 3],
        instance_seed: u64,
        depth: u32,
        history: &mut unstick::InputHistory<'_>,
        effect: &mut dyn FnMut(i32, f32, EmitterBase, u64),
        sink: &mut dyn FnMut(&SpawnContext, &AvfxEmitterItem, &AvfxParticle),
    ) {
        if emitter_frame < 0.0 || depth > 4 || !clock.rate.is_finite() || clock.rate <= 0.0 {
            return;
        }
        let color_animation = EmitterColorAnimation {
            emitter,
            emitter_index,
            instance_seed,
            clock,
            parent: parent_color,
        };
        let component_animation = EmitterComponents {
            parameter_values: None,
            emitter,
            emitter_index,
            instance_seed,
            clock,
            parent: parent_components,
            creation_angle,
        };
        let emitter_cap = if emitter.child_limit > 0 {
            emitter.child_limit as usize
        } else {
            // ClCn <= 0 disables the definition limit in both client factories.
            // Retain the preview's work bound independently of that field.
            self.max_quads
        };
        let mut emitted = 0usize;
        let emitter_animation = EmitterAnimation {
            parameter_values: None,
            shape_first: None,
            emitter,
            clock,
            base,
            binder_base,
            direction,
            parent,
            sampled_parent: None,
            parent_components,
            creation_angle,
            random: SplitMix64::seeded(emitter_index as u64 ^ 0xE417, 0, instance_seed, 0x1A2B),
        };
        let transform_now = emitter_animation.at(emitter_frame);
        if emitter.effector_index >= 0
            && clock.finish_frame().is_none_or(|end| emitter_frame <= end)
        {
            effect(
                emitter.effector_index,
                clock.ages(emitter_frame).total,
                transform_now.world(),
                instance_seed,
            );
        }
        let mut particle_counters = vec![InjectionCounter::default(); emitter.particle_items.len()];
        let mut emitter_counters = vec![InjectionCounter::default(); emitter.emitter_items.len()];
        // Ordered GeMT modes use one counter owned by the emitter instance,
        // shared by every ItPr/ItEm item. Recover calls omitted before the
        // common live-history window without replaying constant tails.
        let schedule =
            CreationSchedule::new(&self.file, emitter, clock, emitter_frame, instance_seed);
        let mut shape_ordinal = schedule.skipped_creations(instance_seed);
        for birth in schedule {
            let event = birth.event;
            let spawn_loop_age = birth.frame;
            let item_index = birth.item_index;
            match birth.target {
                CreationTarget::Particle(particle) => {
                    let particle_item = birth.item;
                    let item_seed =
                        SplitMix64::seeded(instance_seed, item_index as u64, 0, 0x17_5052)
                            .next_u64();
                    let spawn_frame = spawn_loop_age;
                    let emitter_ages = clock.ages(spawn_frame);
                    let age = emitter_frame - spawn_frame;
                    // 出生时刻的发射器变换（曲线按发射器 loop-local 年龄求值）。
                    let transform = emitter_animation.at(spawn_loop_age);
                    let world = transform.world();
                    let per_event = emitter_create_count_at_seeded(
                        emitter,
                        particle_item,
                        emitter_ages.local,
                        emitter_ages.total,
                        event,
                        instance_seed,
                    );
                    let random =
                        |event, copy| SplitMix64::seeded(item_seed, event, copy, 0xC2B2_AE3D);
                    let counter = &mut particle_counters[item_index];
                    counter.begin_event(
                        emitter,
                        clock,
                        particle_item,
                        event,
                        spawn_loop_age,
                        instance_seed,
                        random,
                    );
                    for k in 0..per_event {
                        if emitted >= emitter_cap {
                            return;
                        }
                        let mut rng = random(event, k);
                        if particle_item.create_probability < 100
                            && rng.next_f32() * 100.0 >= particle_item.create_probability as f32
                        {
                            continue;
                        }
                        let creation_angle = counter.take_angle(particle_item);
                        let particle_clock = clock.child(
                            particle.life,
                            [particle.loop_start, particle.loop_end],
                            particle_item,
                            &mut rng,
                        );
                        if !particle_clock.rate.is_finite() || particle_clock.rate <= 0.0 {
                            continue;
                        }
                        let create_index = shape_ordinal;
                        shape_ordinal = shape_ordinal.wrapping_add(1);
                        if let Some(life) = particle_clock.finish_frame() {
                            if age > life {
                                continue;
                            }
                        }
                        // Invalid geometry still consumes the bounded creation budget.
                        emitted += 1;
                        let seed = rng.next_u64();
                        let detached_parent = history.link(particle_item, true, seed).map(|link| {
                            let sample = link.sample(
                                age,
                                particle_clock,
                                world,
                                transform_now.world(),
                                true,
                            );
                            history.retain(true, seed, sample);
                            sample.value()
                        });
                        if history.next.is_some() {
                            continue;
                        }
                        let Some(injection) = self.sample_injection(
                            &emitter_animation,
                            spawn_loop_age,
                            create_index,
                            world,
                            &mut rng,
                        ) else {
                            continue;
                        };
                        let ctx = SpawnContext {
                            cached_color: None,
                            parameter_values: None,
                            cached_xyz: None,
                            collision_position: None,
                            cached_textures: None,
                            client_injection: None,
                            age,
                            total_age: particle_clock.ages(age).total,
                            clock: particle_clock,
                            gravity_offset: None,
                            shape_binding: injection.binding,
                            motion: motion::InjectionMotion::new(
                                particle_item,
                                world,
                                injection.position,
                                injection.direction,
                                injection.velocity,
                                emitter_animation.continuous_world_delta(particle_item, spawn_loop_age, world.position),
                            ),
                            emitter: transform,
                            emitter_now: transform_now,
                            detached_parent,
                            binder_base: emitter_animation.binder_base,
                            emitter_animation: &emitter_animation,
                            root_transform_history: None,
                            spawn_loop_age,
                            parent_color: ParentColor::new(
                                particle_item.parent_influence_color,
                                &color_animation,
                                spawn_frame,
                            ),
                            revised_color: self.revised_color(),
                            parent_components: ParentComponents::new(
                                particle_item,
                                &component_animation,
                                spawn_frame,
                            ),
                            creation_angle,
                            seed,
                            create_index,
                        };
                        sink(&ctx, particle_item, particle);
                    }
                }
                CreationTarget::Emitter(child) => {
                    let emitter_item = birth.item;
                    let item_seed =
                        SplitMix64::seeded(instance_seed, item_index as u64, 0, 0x17_454D)
                            .next_u64();
                    let world = emitter_animation.at(spawn_loop_age).world();
                    let random =
                        |event, copy| SplitMix64::seeded(item_seed, event, copy, 0x3C4D_5E6F);
                    let counter = &mut emitter_counters[item_index];
                    counter.begin_event(
                        emitter,
                        clock,
                        emitter_item,
                        event,
                        spawn_loop_age,
                        instance_seed,
                        random,
                    );
                    let emitter_ages = clock.ages(spawn_loop_age);
                    for k in 0..emitter_create_count_at_seeded(
                        emitter,
                        emitter_item,
                        emitter_ages.local,
                        emitter_ages.total,
                        event,
                        instance_seed,
                    ) {
                        if emitted >= emitter_cap {
                            return;
                        }
                        let mut rng = random(event, k);
                        if emitter_item.create_probability < 100
                            && rng.next_f32() * 100.0 >= emitter_item.create_probability as f32
                        {
                            continue;
                        }
                        emitted += 1;
                        let creation_angle = counter.take_angle(emitter_item);
                        // Only initialization/finish allocate delay helpers.
                        // Those queues still need their own update clock.
                        let child_birth = spawn_loop_age
                            + if emitter_item.create_time == 0 {
                                0.0
                            } else {
                                emitter_item.generate_delay as f32
                            };
                        let child_clock = clock.child(
                            child.life,
                            [child.loop_start, child.loop_end],
                            emitter_item,
                            &mut rng,
                        );
                        let child_seed = rng.next_u64();
                        let create_index = shape_ordinal;
                        shape_ordinal = shape_ordinal.wrapping_add(1);
                        let Some(injection) = self.sample_injection(
                            &emitter_animation,
                            spawn_loop_age,
                            create_index,
                            world,
                            &mut rng,
                        ) else {
                            continue;
                        };
                        let motion = motion::InjectionMotion::new(
                            emitter_item,
                            world,
                            injection.position,
                            injection.direction,
                            injection.velocity,
                            emitter_animation.continuous_world_delta(emitter_item, spawn_loop_age, world.position),
                        );
                        let mut detached = history.link(emitter_item, false, child_seed);
                        if let Some(link) = detached.as_mut() {
                            let frame = emitter_frame - child_birth;
                            let age = child_clock
                                .finish_frame()
                                .map_or(frame, |life| frame.min(life))
                                .max(0.0);
                            let now = emitter_animation.at(child_birth + age).world();
                            let sample = link.sample(age, child_clock, world, now, false);
                            history.retain(false, child_seed, sample);
                            // Cache the value for this input. Sampling descendants may also ask
                            // for the owner's transform at an earlier particle's birth.
                            link.prior = Some(sample);
                            link.advance = false;
                        }
                        self.sample_emitter(
                            emitter_item.target_index as usize,
                            child,
                            child_clock,
                            emitter_frame - child_birth,
                            world,
                            emitter_animation.binder_base,
                            motion.direction,
                            Some(EmitterParent {
                                animation: &emitter_animation,
                                birth: child_birth,
                                detached,
                                transform: world,
                                motion,
                                binding: injection.binding,
                            }),
                            ParentColor::new(
                                emitter_item.parent_influence_color,
                                &color_animation,
                                child_birth,
                            ),
                            ParentComponents::new(emitter_item, &component_animation, child_birth),
                            creation_angle,
                            child_seed,
                            depth + 1,
                            history,
                            effect,
                            sink,
                        );
                    }
                }
            }
        }
    }

    fn sample_injection(
        &self,
        animation: &EmitterAnimation,
        frame: f32,
        create_index: u64,
        world: EmitterBase,
        rng: &mut SplitMix64,
    ) -> Option<SpawnInjection> {
        Self::sample_injection_from_file(
            &self.file,
            animation,
            frame,
            create_index,
            world,
            None,
            rng,
        )
    }

    fn sample_injection_from_file(
        file: &AvfxFile,
        animation: &EmitterAnimation,
        frame: f32,
        create_index: u64,
        world: EmitterBase,
        birth_draws: Option<ShapeBirthDraws>,
        rng: &mut SplitMix64,
    ) -> Option<SpawnInjection> {
        let (offset, direction, speed, binding) =
            Self::sample_spawn_shape_from_file(file, animation, frame, create_index, birth_draws, rng)?;
        let emitter = animation.emitter;
        let position = world.transform_point(offset);
        if matches!(emitter.data, None | Some(AvfxEmitterData::None)) {
            return Some(SpawnInjection {
                position,
                direction: motion::InjectionDirection::Inherited(animation.direction),
                velocity: [0.; 3],
                binding,
            });
        }
        let ages = animation.clock.ages(frame);
        let angles = std::array::from_fn(|axis| {
            if matches!(
                emitter.data,
                Some(
                    AvfxEmitterData::Cone(_)
                        | AvfxEmitterData::ConeModel(_)
                        | AvfxEmitterData::CylinderModel(_)
                        | AvfxEmitterData::SphereModel(_)
                        | AvfxEmitterData::Model(_)
                )
            ) {
                return 0.0;
            }
            curve_value_seeded_at(
                &emitter.injection_angle[axis],
                &emitter.injection_angle_random[axis],
                ages,
                0.0,
                rng.next_u64(),
            )
        });
        let direction = if angles == [0.0; 3] {
            direction
        } else {
            quat_rotate(quat_from_euler(emitter.rotation_order, angles), direction)
        };
        let direction = motion::normalized(basis_transform(world.linear, direction));
        Some(SpawnInjection {
            position,
            direction: motion::InjectionDirection::World(direction),
            velocity: direction.map(|component| component * speed),
            binding,
        })
    }

    /// 形状采样：返回发射器本地空间的 (出生偏移, 注入方向, 注入速度)。
    #[cfg(test)]
    fn sample_spawn_shape(
        &self,
        animation: &EmitterAnimation,
        loop_age: f32,
        create_index: u64,
        rng: &mut SplitMix64,
    ) -> Option<([f32; 3], [f32; 3], f32, ShapeBinding)> {
        Self::sample_spawn_shape_from_file(&self.file, animation, loop_age, create_index, None, rng)
    }

    fn sample_spawn_shape_from_file(
        file: &AvfxFile,
        animation: &EmitterAnimation,
        loop_age: f32,
        create_index: u64,
        birth_draws: Option<ShapeBirthDraws>,
        rng: &mut SplitMix64,
    ) -> Option<([f32; 3], [f32; 3], f32, ShapeBinding)> {
        let binding;
        let emitter_frame = loop_age;
        let sample = match &animation.emitter.data {
            Some(AvfxEmitterData::Cone(cone)) => {
                binding = ShapeBinding::Center;
                cone::sample(animation, cone, emitter_frame, birth_draws, rng)
            }
            Some(AvfxEmitterData::ConeModel(cone)) => {
                return cone_model::sample(animation, cone, emitter_frame, create_index, birth_draws, rng);
            }
            Some(AvfxEmitterData::CylinderModel(cyl)) => {
                return cylinder_model::sample(animation, cyl, emitter_frame, create_index, birth_draws, rng);
            }
            Some(AvfxEmitterData::SphereModel(sphere)) => {
                return sphere_model::sample(animation, sphere, emitter_frame, create_index, birth_draws, rng);
            }
            Some(AvfxEmitterData::Model(model)) => {
                let method = model.generate_method as u8;
                if method > 7 {
                    return None;
                }
                let Some(slot) = emitter_shape::model_slot(model, file.models.len()) else {
                    return Some(([0.0; 3], [0.0; 3], 0.0, ShapeBinding::Center));
                };
                let geometry = &file.models[slot];
                let numbers = &geometry.emit_vertex_numbers;
                let count = u16::try_from(numbers.len()).ok()?;
                if count == 0 {
                    return None;
                }
                // Unlike shape angles, Model's speed First byte stays zero
                // in 0x1403d9a70. Only Always adds a random speed offset.
                let speed = if matches!(model.injection_speed_random.random_type & 7, 3..=5) {
                    cone::curve_value_at_draw(
                        &model.injection_speed,
                        &model.injection_speed_random,
                        animation.clock.ages(emitter_frame),
                        0,
                        birth_draws.and_then(|d| d.speed),
                        rng,
                    )
                } else {
                    let ages = animation.clock.ages(emitter_frame);
                    model.injection_speed.value_at(ages.local, ages.total, 0.0)
                };
                let rotation = animation.model_shape_rotation(emitter_frame, rng);
                // The client reads VEmt[VNum[ordinal]], without inverting VNum.
                // The preview's event/copy ordinal is still a scheduling approximation.
                let ordinal = if method & 1 != 0 {
                    (create_index % u64::from(count)) as usize
                } else {
                    let product = i32::from(count).wrapping_mul(i32::from(birth_draws.map_or_else(|| rng.next_u64() as u16, |draws| draws.coordinates[0])));
                    // Overflowing client indices are not safe vertex selections.
                    usize::try_from(product / 65536).ok()?
                };
                let vertex = geometry
                    .emit_vertices
                    .get(numbers[ordinal] as u16 as usize)?;
                if method & 2 == 0 {
                    binding = ShapeBinding::Center;
                    ([0.0; 3], quat_rotate(rotation, vertex.position), speed)
                } else {
                    // Keep the selected vertex before shape rotation so ICbP can
                    // evaluate it with the current shape angles and emitter matrix.
                    let direction = if animation.emitter.any_direction {
                        birth_draws
                            .and_then(|birth| birth.direction)
                            .unwrap_or_else(|| {
                                animation.model_injection_direction(emitter_frame, rng)
                            })
                    } else {
                        vertex.normal
                    };
                    binding = ShapeBinding::ModelVertex {
                        vertex: vertex.position,
                        random_seed: rng.clone().next_u64(),
                    };
                    (
                        quat_rotate(rotation, vertex.position),
                        quat_rotate(rotation, direction),
                        speed,
                    )
                }
            }
            _ => {
                binding = ShapeBinding::Center;
                ([0.0; 3], [0.0, 1.0, 0.0], 0.0)
            }
        };
        Some((sample.0, sample.1, sample.2, binding))
    }

    /// 粒子曲线求值年龄：粒子自身的 LpSt/LpEd 循环。
    #[cfg(test)]
    fn particle_age(particle: &AvfxParticle, age: f32) -> f32 {
        loop_age(age, particle.loop_start, particle.loop_end)
    }

    fn push_quad(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        out: &mut Vec<VfxQuad>,
    ) {
        self.push_quad_at(ctx, item, particle, ctx.curve_ages(), ctx.curve_ages(), out);
    }

    fn push_quad_at(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        cache_ages: CurveAges,
        draw_ages: CurveAges,
        out: &mut Vec<VfxQuad>,
    ) {
        self.push_quad_at_with_overrides(
            ctx, item, particle, cache_ages, draw_ages, None, None, out,
        );
    }

    fn push_quad_at_with_polyline(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        cache_ages: CurveAges,
        draw_ages: CurveAges,
        polyline: VfxPolyline,
        out: &mut Vec<VfxQuad>,
    ) {
        self.push_quad_at_with_overrides(
            ctx,
            item,
            particle,
            cache_ages,
            draw_ages,
            None,
            Some(polyline),
            out,
        );
    }

    fn push_quad_at_with_overrides(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        cache_ages: CurveAges,
        draw_ages: CurveAges,
        simple_line_delta: Option<&mut dyn FnMut(u64, [f32; 3], [f32; 3]) -> [f32; 3]>,
        polyline_override: Option<VfxPolyline>,
        out: &mut Vec<VfxQuad>,
    ) {
        if out.len() >= self.max_quads {
            return;
        }
        // These types either allocate no client draw object or modify existing
        // model render resources. None of them use generic Shape geometry.
        if matches!(
            particle.particle_type,
            None | Some(
                ParticleType::Parameter
                    | ParticleType::Reserve0
                    | ParticleType::ModelSkin
                    | ParticleType::Dissolve
                    | ParticleType::Unknown(_)
            )
        ) {
            return;
        }
        if particle.particle_type == Some(ParticleType::Laser)
            && !matches!(particle.rotation_direction_base, 0..=2)
        {
            return;
        }
        if particle.particle_type == Some(ParticleType::Line)
            && !particle.simple_anim_enable
            && !matches!(particle.rotation_direction_base, 0..=2)
        {
            return;
        }
        let powder_single = matches!(particle.particle_type, Some(ParticleType::Powder));
        if powder_single && particle.simple_anim_enable {
            self.push_powder(ctx, item, particle, out);
            return;
        }
        if particle.particle_type == Some(ParticleType::Line) && particle.simple_anim_enable {
            self.push_simple_line(
                ctx,
                item,
                particle,
                None,
                cache_ages,
                simple_line_delta,
                out,
            );
            return;
        }
        let windmill = particle.particle_type == Some(ParticleType::Windmill);
        let windmill_uv_type = match particle.data {
            AvfxParticleData::Windmill { uv_type } => uv_type as u8,
            _ => 0,
        };
        if windmill && windmill_uv_type > 1 {
            return;
        }
        let ages = ctx.curve_ages();
        let seed = ctx.seed;
        let tex = ResolvedTexture::at_times_with_client(
            particle,
            cache_ages,
            draw_ages,
            seed,
            ctx.cached_textures,
        );
        let mut color = ctx.color(particle);
        let (parent, pos_drift) = influence_transform(item, ctx);
        let parallel_blur_mask = matches!(
            particle.data,
            AvfxParticleData::Quad { is_movement_particle: true, .. }
        ).then(|| {
            // 0x1403fe7e0 uses only cached local scale, Euler angles and translation
            // (vtable +0x98, +0xa8 and +0xc0). World position still drives distance fade.
            let scale = particle_xyz_at(ctx, particle, ages, 0);
            let rotation = quat_from_euler(particle.rotation_order, particle_euler_at(ctx, particle, ages));
            let order = particle.coord_compute_order;
            let basis = coordinate_basis(order, rotation, scale);
            VfxParallelMaskQuad {
                center: coordinate_translation(order, particle_xyz_at(ctx, particle, ages, 2), rotation, scale),
                half_x: basis[0].map(|v| v * 0.5),
                half_y: basis[1].map(|v| v * 0.5),
            }
        });
        let (scale, parent_basis, orientation, position) = if powder_single || windmill {
            // Powder/Windmill share 0x1403b08a0, 0x1403b0af0 and apricot_powder VS1.
            let local = particle_xyz_at(ctx, particle, ages, 0);
            let mut euler = particle_euler_at(ctx, particle, ages);
            let inherited = ctx.parent_components.at(ctx.age);
            euler[2] += inherited.rotation[2];
            color = apricot_vertex_color(color);
            let scale = std::array::from_fn(|axis| local[axis] * inherited.scale[axis]);
            let orientation = quat_from_euler(2, euler);
            let position = particle_position_at(ctx, particle, ages, parent.linear, pos_drift);
            (scale, VFX_IDENTITY_BASIS, orientation, position)
        } else {
            let transform = particle_draw_transform_at(ctx, item, particle, ages);
            (
                transform.scale,
                transform.parent_basis,
                transform.orientation,
                transform.position,
            )
        };
        // Retail emission can produce a NaN world center. All vertices translated
        // by that center are unrenderable. Polyline submits its own world points.
        if particle.particle_type != Some(ParticleType::Polyline)
            && !position.into_iter().all(f32::is_finite)
        {
            return;
        }
        let disc = if particle.particle_type == Some(ParticleType::Disc) {
            let Some(disc) = disc::sample_at_times_with_client(
                particle,
                draw_ages,
                cache_ages,
                seed,
                scale[2],
                ctx.cached_textures.and_then(|value| value.disc_geometry),
            ) else {
                return;
            };
            Some(disc)
        } else {
            None
        };
        let polygon = if particle.particle_type == Some(ParticleType::Polygon) {
            // Polygon +108 evaluates Cnt/CntR from the current instance ages
            // (0x1403f0291); its transform still comes from the property cache.
            let Some(polygon) = polygon::sample_at_with_client(
                particle,
                draw_ages,
                seed,
                scale[2],
                ctx.cached_textures.and_then(|value| value.polygon_count),
            ) else {
                return;
            };
            Some(polygon)
        } else {
            None
        };
        let laser = if particle.particle_type == Some(ParticleType::Laser) {
            if matches!(particle.rotation_direction_base, 0..=2) {
                let Some(laser) = laser::sample_at_with_client(
                    particle,
                    draw_ages,
                    seed,
                    scale,
                    ctx.cached_textures.and_then(|value| value.laser_dimensions),
                ) else {
                    return;
                };
                Some(laser)
            } else {
                None
            }
        } else {
            None
        };
        let line = if particle.particle_type == Some(ParticleType::Line)
            && !particle.simple_anim_enable
            && matches!(particle.rotation_direction_base, 0..=2)
        {
            let Some(mut line) = line::sample_at_times_with_client(
                particle,
                draw_ages,
                cache_ages,
                seed,
                color,
                ctx.cached_textures.and_then(|value| value.line_geometry),
            ) else {
                return;
            };
            line.scale = scale;
            Some(line)
        } else {
            None
        };
        let polyline = if particle.particle_type == Some(ParticleType::Polyline) {
            let basis = basis_mul(parent_basis, rotation_scale_basis(orientation, scale));
            let Some(polyline) = polyline_override.or_else(|| {
                polyline::sample_at_times_with_client(
                    particle,
                    draw_ages,
                    cache_ages,
                    seed,
                    color,
                    position,
                    basis,
                    ctx.motion.direction,
                    ctx.cached_textures
                        .and_then(|value| value.polyline_geometry),
                )
            }) else {
                return;
            };
            Some(Box::new(polyline))
        } else {
            None
        };
        let decal = if matches!(
            particle.particle_type,
            Some(ParticleType::Decal | ParticleType::DecalRing)
        ) {
            // Ring +108 evaluates WID/WIDR at draw time (0x140404c78),
            // independently of the cached transform's third scale axis.
            let Some(decal) = decal::sample_at(particle, draw_ages, seed, scale[2]) else {
                return;
            };
            Some(decal)
        } else {
            None
        };
        out.push(VfxQuad {
            particle_type: particle.particle_type,
            particle_index: item.target_index as usize,
            soft_particle: particle.is_soft_particle,
            soft_particle_fade_range: self.file.global.effective_soft_particle_fade_range(),
            depth_offset_type: particle.depth_offset_type,
            depth_offset: self.particle_depth_offset(ctx, particle, position),
            parallel_blur_mask,
            powder_single,
            windmill_uv_type,
            disc,
            polygon,
            laser,
            line,
            polyline,
            decal,
            position,
            size: [0.5 * scale[0], 0.5 * scale[1]],
            orientation,
            parent_basis,
            movement_direction: ctx.motion.drawing_direction(parent.linear),
            facing_parent_basis: ctx.motion.drawing_parent(parent.linear),
            rotation_direction_base: particle.rotation_direction_base,
            color,
            draw_layer: self.file.global.draw_layer,
            soft_key_offset: self.file.global.soft_key_offset,
            draw_priority: i32::from(particle.draw_priority as i8),
            draw_order: None,
            pivot: [0.0; 2],
            texture_indexes: tex.texture_indexes,
            texture_uv_sets: tex.texture_uv_sets,
            combine_mode_tc1: tex.combine_mode_tc1,
            combine_modes: tex.combine_modes,
            color_to_alpha: tex.color_to_alpha,
            uv_origins: tex.uv_origins,
            uv_scales: tex.uv_scales,
            uv_by_pixel_position: tex.uv_by_pixel_position,
            uv_rotations: tex.uv_rotations,
            texture_borders: tex.texture_borders,
            texture_filters: tex.texture_filters,
            texture1_is_shape_mask: tex.texture1_is_shape_mask,
            texture1_enabled: tex.texture1_enabled,
            texture1_use_screen_copy: tex.texture1_use_screen_copy,
            draw_mode: particle.draw_mode,
            depth_test: particle.depth_test,
            depth_write: particle.depth_write,
            cull_mode: particle.culling_type,
            texture_distortion_index: tex.texture_distortion_index,
            distortion_power: tex.distortion_power,
            distortion_targets: tex.distortion_targets,
            uvd_origin: tex.uvd_origin,
            uvd_scale: tex.uvd_scale,
            uvd_rotation: tex.uvd_rotation,
            uvd_by_pixel_position: tex.uvd_by_pixel_position,
            distortion_uv_set: tex.distortion_uv_set,
            distortion_borders: tex.distortion_borders,
            distortion_filter: tex.distortion_filter,
            texture_palette_index: tex.texture_palette_index,
            palette_offset: tex.palette_offset,
            palette_border: tex.palette_border,
            palette_filter: tex.palette_filter,
        });
    }

    fn push_mesh_instance(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        out: &mut Vec<VfxMeshInstance>,
    ) {
        let ages = ctx.curve_ages();
        self.push_mesh_instance_at(ctx, item, particle, ages, ages, out);
    }

    fn push_mesh_instance_at(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        render_curve_ages: CurveAges,
        draw_ages: CurveAges,
        out: &mut Vec<VfxMeshInstance>,
    ) {
        self.push_mesh_instance_at_selected(
            ctx,
            item,
            particle,
            render_curve_ages,
            draw_ages,
            None,
            out,
        );
    }

    fn push_mesh_instance_at_selected(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        render_curve_ages: CurveAges,
        draw_ages: CurveAges,
        selected_model_index: Option<i32>,
        out: &mut Vec<VfxMeshInstance>,
    ) {
        if out.len() >= self.max_quads {
            return;
        }
        let (model_index, morph) = match &particle.data {
            AvfxParticleData::Model {
                is_morph: true,
                model_indexes,
                morph,
                ..
            } => {
                let value = morph.as_ref().map_or(0.0, |curve| {
                    curve.value_at(draw_ages.local, draw_ages.total, 0.0)
                });
                let Some((first, target)) = model_morph_pair(model_indexes, value, self.file.models.len()) else {
                    return;
                };
                if self
                    .file
                    .models
                    .get(target.model_index)
                    .and_then(|model| model.draw.as_ref())
                    .is_none()
                {
                    return;
                }
                (first, Some(target))
            }
            AvfxParticleData::Model { .. } => {
                let index = selected_model_index
                    .unwrap_or_else(|| model_particle_index(particle, draw_ages, ctx.seed));
                let Some(index) = document_model_index(index, self.file.models.len()) else {
                    return;
                };
                (index, None)
            }
            AvfxParticleData::LightModel { model_index } => {
                let Some(index) = document_model_index(*model_index, self.file.models.len()) else {
                    return;
                };
                (index, None)
            }
            _ => return,
        };
        if self
            .file
            .models
            .get(model_index)
            .and_then(|model| model.draw.as_ref())
            .is_none()
        {
            return;
        }
        let ages = ctx.curve_ages();
        let seed = ctx.seed;
        let tex = ResolvedTexture::at_times_with_client(
            particle,
            render_curve_ages,
            draw_ages,
            seed,
            ctx.cached_textures,
        );
        let color = ctx.color(particle);
        let (parent, pos_drift) = influence_transform(item, ctx);
        let (scale, parent_basis) = particle_scale_and_parent_at(ctx, particle, ages, parent);
        let position = particle_position_at(ctx, particle, ages, parent.linear, pos_drift);
        if !position.into_iter().all(f32::is_finite) {
            return;
        }
        out.push(VfxMeshInstance {
            particle_index: item.target_index as usize,
            position,
            orientation: particle_orientation_at(ctx, particle, ages),
            parent_basis,
            movement_direction: ctx.motion.drawing_direction(parent.linear),
            facing_parent_basis: ctx.motion.drawing_parent(parent.linear),
            rotation_direction_base: particle.rotation_direction_base,
            scale,
            color,
            fresnel: model_fresnel(&particle.data, render_curve_ages, draw_ages, seed),
            draw_layer: self.file.global.draw_layer,
            soft_key_offset: self.file.global.soft_key_offset,
            draw_priority: i32::from(particle.draw_priority as i8),
            draw_order: None,
            texture_indexes: tex.texture_indexes,
            texture_uv_sets: tex.texture_uv_sets,
            combine_mode_tc1: tex.combine_mode_tc1,
            combine_modes: tex.combine_modes,
            color_to_alpha: tex.color_to_alpha,
            uv_origins: tex.uv_origins,
            uv_scales: tex.uv_scales,
            uv_by_pixel_position: tex.uv_by_pixel_position,
            uv_rotations: tex.uv_rotations,
            texture_borders: tex.texture_borders,
            texture_filters: tex.texture_filters,
            texture_normal_index: tex.texture_normal_index,
            normal_uv_set: tex.normal_uv_set,
            normal_uv_origin: tex.normal_uv_origin,
            normal_uv_scale: tex.normal_uv_scale,
            normal_uv_rotation: tex.normal_uv_rotation,
            normal_uv_by_pixel_position: tex.normal_uv_by_pixel_position,
            normal_texture_borders: tex.normal_texture_borders,
            normal_texture_filter: tex.normal_texture_filter,
            normal_power: tex.normal_power,
            reflection_enabled: tex.reflection_enabled,
            reflection_use_screen_copy: tex.reflection_use_screen_copy,
            reflection_texture_index: tex.reflection_texture_index,
            reflection_texture_filter: tex.reflection_texture_filter,
            reflection_calculate_color: tex.reflection_calculate_color,
            reflection_rate: tex.reflection_rate,
            reflection_power: tex.reflection_power,
            texture1_is_shape_mask: tex.texture1_is_shape_mask,
            texture1_enabled: tex.texture1_enabled,
            texture1_use_screen_copy: tex.texture1_use_screen_copy,
            draw_mode: particle.draw_mode,
            depth_test: particle.depth_test,
            depth_write: particle.depth_write,
            texture_distortion_index: tex.texture_distortion_index,
            distortion_power: tex.distortion_power,
            distortion_targets: tex.distortion_targets,
            uvd_origin: tex.uvd_origin,
            uvd_scale: tex.uvd_scale,
            uvd_rotation: tex.uvd_rotation,
            uvd_by_pixel_position: tex.uvd_by_pixel_position,
            distortion_uv_set: tex.distortion_uv_set,
            distortion_borders: tex.distortion_borders,
            distortion_filter: tex.distortion_filter,
            texture_palette_index: tex.texture_palette_index,
            palette_offset: tex.palette_offset,
            palette_border: tex.palette_border,
            palette_filter: tex.palette_filter,
            cull_mode: particle.culling_type,
            model_index,
            morph,
            soft_particle: particle.is_soft_particle,
            soft_particle_fade_range: self.file.global.effective_soft_particle_fade_range(),
            depth_offset_type: particle.depth_offset_type,
            depth_offset: self.particle_depth_offset(ctx, particle, position),
        });
    }

    /// Draw retained slot positions in staged playback. The stateless path
    /// reconstructs the previous substep when no submitted-frame history exists.
    fn push_simple_line(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        state: Option<&powder::SpawnerState>,
        cache_ages: CurveAges,
        mut endpoint_delta: Option<&mut dyn FnMut(u64, [f32; 3], [f32; 3]) -> [f32; 3]>,
        out: &mut Vec<VfxQuad>,
    ) {
        if !particle.supports_simple_line() {
            return;
        }
        let simple = particle.simple.as_ref().unwrap();
        let spawner_age = ctx.clock.elapsed(ctx.age) * ctx.clock.rate;
        let Some(base_line) = line::sample_at_times_with_client(
            particle,
            ctx.curve_ages(),
            cache_ages,
            ctx.seed,
            ctx.color(particle),
            ctx.cached_textures.and_then(|value| value.line_geometry),
        ) else {
            return;
        };
        let tex = ResolvedTexture::of(particle, spawner_age, ctx.seed);
        let current = simple_spawner_matrix(ctx, item, particle);
        let length_scale = if simple.scale_by_parent {
            current
                .basis
                .map(|axis| axis.into_iter().map(|x| x * x).sum::<f32>().sqrt())
                .into_iter()
                .sum::<f32>()
                / 3.0
        } else {
            1.0
        };
        if !length_scale.is_finite() {
            return;
        }
        let depth_offset = self.spawner_depth_offset(ctx, item, particle);
        for slot_index in 0..(simple.create_count as i16).max(0) as u64 {
            if out.len() >= self.max_quads {
                return;
            }
            let active = state.and_then(|state| state.slots.get(slot_index as usize));
            if active.is_some_and(|slot| slot.phase != powder::SlotPhase::Active) {
                continue;
            }
            let source = self.simple_model_vertex(
                simple.injection_model_index,
                powder::birth_model_ordinal(simple, slot_index),
            );
            let stateless_slot;
            let slot = if let Some(active) = active {
                &active.definition
            } else {
                stateless_slot = powder::SimpleSlot::new_line(
                    simple,
                    ctx.seed,
                    ctx.create_index,
                    slot_index,
                    source.map(|v| v.normal),
                );
                &stateless_slot
            };
            let Some((birth, sub_age)) = active
                .map(|s| (0.0, s.age))
                .or_else(|| slot.sample(spawner_age, simple.create_new_after_delete))
            else {
                continue;
            };
            let bound_vertex = (simple.injection_vertex_bind_model_index as i8) != -1;
            let binding = self
                .simple_model_vertex(
                    simple.injection_vertex_bind_model_index,
                    powder::block_first_slot(simple, slot_index),
                )
                .map(|v| {
                    powder::packed_position(
                        std::array::from_fn(|a| v.position[a] + slot.binding_offset[a]),
                        true,
                    )
                })
                .or(slot.captured_binding);
            let draw = |pos, age| line::slot_draw_position(simple, current, pos, age, binding);
            let (position, previous) = if let Some(active) = active {
                (draw(active.position, sub_age), active.birth_position)
            } else {
                let birth_matrix = simple_spawner_matrix(
                    &ctx.at_age(birth / ctx.clock.rate - ctx.clock.warmup),
                    item,
                    particle,
                );
                let pos = if simple.injection_position_type as i8 == 1 {
                    source.map_or([0.; 3], |v| {
                        std::array::from_fn(|a| v.position[a] + slot.birth_offset[a])
                    })
                } else {
                    slot.birth_offset
                };
                let pos = powder::packed_position(pos, bound_vertex);
                let (origin, velocity) = if simple.bind_parent {
                    (pos, slot.velocity)
                } else {
                    (
                        birth_matrix.transform_point(pos),
                        basis_transform(birth_matrix.basis, slot.velocity),
                    )
                };
                let sample = |age| {
                    let raw = std::array::from_fn(|a| {
                        origin[a]
                            + if bound_vertex {
                                powder::bound_velocity_displacement(
                                    velocity[a],
                                    simple.coord_accuracy[a],
                                    age,
                                    simple.velocity_flattery_rate,
                                    simple.velocity_flattery_speed,
                                )
                            } else {
                                powder::velocity_displacement(
                                    velocity[a],
                                    simple.coord_accuracy[a],
                                    age,
                                )
                            }
                    });
                    draw(raw, age)
                };
                (sample(sub_age), sample((sub_age - 0.1).max(0.0)))
            };
            let birth_delta = std::array::from_fn(|axis| position[axis] - previous[axis]);
            let slot_color =
                sample_flipbook_offset(&simple.colors, &simple.frames, sub_age, slot.life_offset);
            let color_begin = apricot_vertex_color(std::array::from_fn(|axis| {
                base_line.color_begin[axis] * slot_color[axis]
            }));
            let color_end = apricot_vertex_color(std::array::from_fn(|axis| {
                base_line.color_end[axis] * slot_color[axis]
            }));
            if !position.into_iter().all(f32::is_finite) {
                continue;
            }
            let delta = endpoint_delta.as_mut().map_or(birth_delta, |resolve| {
                resolve(slot_index, position, birth_delta)
            });
            let Some(endpoint_offset) = VfxLine::simple_endpoint_offset(
                delta,
                simple.line_length_min * length_scale,
                simple.line_length_max * length_scale,
            ) else {
                continue;
            };
            out.push(VfxQuad {
                particle_type: particle.particle_type,
                particle_index: item.target_index as usize,
                soft_particle: particle.is_soft_particle,
                soft_particle_fade_range: self.file.global.effective_soft_particle_fade_range(),
                depth_offset_type: particle.depth_offset_type,
                depth_offset,
                parallel_blur_mask: None,
                powder_single: false,
                windmill_uv_type: 0,
                disc: None,
                polygon: None,
                laser: None,
                line: Some(VfxLine {
                    scale: [1.0; 3],
                    length: 0.0,
                    endpoint_offset: Some(endpoint_offset),
                    color_begin,
                    color_end,
                }),
                polyline: None,
                decal: None,
                position,
                size: [0.0; 2],
                orientation: [0.0, 0.0, 0.0, 1.0],
                parent_basis: VFX_IDENTITY_BASIS,
                movement_direction: [0.0; 3],
                facing_parent_basis: VFX_IDENTITY_BASIS,
                rotation_direction_base: 0,
                color: [1.0; 4],
                draw_layer: self.file.global.draw_layer,
                soft_key_offset: self.file.global.soft_key_offset,
                draw_priority: i32::from(particle.draw_priority as i8),
                draw_order: None,
                pivot: [0.0; 2],
                texture_indexes: tex.texture_indexes,
                texture_uv_sets: tex.texture_uv_sets,
                combine_mode_tc1: tex.combine_mode_tc1,
                combine_modes: tex.combine_modes,
                color_to_alpha: tex.color_to_alpha,
                uv_origins: tex.uv_origins,
                uv_scales: tex.uv_scales,
                uv_by_pixel_position: tex.uv_by_pixel_position,
                uv_rotations: tex.uv_rotations,
                texture_borders: tex.texture_borders,
                texture_filters: tex.texture_filters,
                texture1_is_shape_mask: tex.texture1_is_shape_mask,
                texture1_enabled: tex.texture1_enabled,
                texture1_use_screen_copy: tex.texture1_use_screen_copy,
                draw_mode: particle.draw_mode,
                depth_test: particle.depth_test,
                depth_write: particle.depth_write,
                cull_mode: particle.culling_type,
                texture_distortion_index: tex.texture_distortion_index,
                distortion_power: tex.distortion_power,
                distortion_targets: tex.distortion_targets,
                uvd_origin: tex.uvd_origin,
                uvd_scale: tex.uvd_scale,
                uvd_rotation: tex.uvd_rotation,
                uvd_by_pixel_position: tex.uvd_by_pixel_position,
                distortion_uv_set: tex.distortion_uv_set,
                distortion_borders: tex.distortion_borders,
                distortion_filter: tex.distortion_filter,
                texture_palette_index: tex.texture_palette_index,
                palette_offset: tex.palette_offset,
                palette_border: tex.palette_border,
                palette_filter: tex.palette_filter,
            });
        }
    }

    fn simple_model(&self, raw: i32) -> Option<&crate::parser::VfxModelGeometry> {
        let index = document_model_index(raw, self.file.models.len())?;
        self.file.models.get(index)
    }

    fn simple_model_vertex(
        &self,
        model_index: i32,
        ordinal: u64,
    ) -> Option<&crate::parser::VfxEmitVertex> {
        let model = self.simple_model(model_index)?;
        powder_emit_vertex(model, ordinal)
    }

    fn new_powder_state(
        &self,
        ctx: &SpawnContext,
        particle: &AvfxParticle,
        allocation: Option<&[u8]>,
        random: Option<powder::client::Constructor>,
    ) -> powder::SpawnerState {
        let simple = particle.simple.as_ref().expect("Smpl definition");
        let is_line = particle.particle_type == Some(ParticleType::Line);
        let model_normal = |head: usize| {
            self.simple_model_vertex(
                simple.injection_model_index,
                powder::birth_model_ordinal(simple, head as u64),
            )
            .map(|vertex| vertex.normal)
            .or_else(|| {
                allocation.map(|bytes| simple_slot_capture::CapturedSlot::at(bytes, head).normal())
            })
        };
        let mut client_slots = random.map(|stream| stream.build(simple, model_normal).into_iter());
        let slots = (0..(simple.create_count as i16).max(0) as u64).map(|index| {
            let source = self.simple_model_vertex(
                simple.injection_model_index,
                powder::birth_model_ordinal(simple, index),
            );
            let raw = allocation
                .map(|bytes| simple_slot_capture::CapturedSlot::at(bytes, index as usize));
            let normal = || model_normal(powder::block_first_slot(simple, index) as usize);
            let mut slot = if let Some(slots) = client_slots.as_mut() {
                slots.next().expect("one client definition per slot")
            } else if is_line {
                powder::SimpleSlot::new_line(simple, ctx.seed, ctx.create_index, index, normal())
            } else {
                powder::SimpleSlot::new_with_direction(
                    simple,
                    ctx.seed,
                    ctx.create_index,
                    index,
                    normal(),
                )
            };
            if let Some(raw) = raw {
                if source.is_none() && simple.injection_position_type as i8 == 1 {
                    slot.captured_position = Some(raw.position(simple));
                }
                if simple.injection_vertex_bind_model_index as i8 != -1
                    && self
                        .simple_model_vertex(
                            simple.injection_vertex_bind_model_index,
                            powder::block_first_slot(simple, index),
                        )
                        .is_none()
                {
                    slot.captured_binding = Some(raw.binding());
                }
            }
            slot
        });
        if is_line {
            powder::SpawnerState::new_line(slots, ctx.seed)
        } else {
            powder::SpawnerState::new(slots)
        }
    }

    fn advance_powder_state(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        frames: f32,
        state: &mut powder::SpawnerState,
        line_random: Option<&mut VfxClientRandomState>,
    ) -> Result<(), &'static str> {
        let simple = particle.simple.as_ref().expect("Smpl Powder definition");
        let matrix = simple_spawner_matrix(ctx, item, particle);
        if let AvfxParticleData::Powder {
            use_character_movement: true,
            use_character_location,
            ..
        } = &particle.data
        {
            state.set_movement(
                simple,
                matrix.position,
                ctx.emitter_now.world().position,
                *use_character_location,
            );
        }
        let model = (simple.injection_position_type as i8 == 1)
            .then(|| self.simple_model(simple.injection_model_index))
            .flatten();
        // The public client update refreshes the birth matrix once before its
        // substep loop. Successful births latch it; later reads cannot change it.
        state.advance(
            simple,
            frames,
            simple.injection_position_type as i8 != 2,
            line_random,
            |index, slot, birth_origin| {
                let vertex = model.and_then(|model| {
                    powder_emit_vertex(model, powder::birth_model_ordinal(simple, index as u64))
                });
                let local = std::array::from_fn(|axis| {
                    slot.birth_offset[axis] + vertex.map_or(0.0, |v| v.position[axis])
                });
                let position = slot.captured_position.unwrap_or_else(|| {
                    powder::packed_position(
                        local,
                        simple.injection_vertex_bind_model_index as i8 != -1,
                    )
                });
                if simple.bind_parent {
                    (position, slot.velocity)
                } else {
                    (
                        VfxBinderMatrix {
                            position: birth_origin.unwrap_or(matrix.position),
                            ..matrix
                        }
                        .transform_point(position),
                        basis_transform(matrix.basis, slot.velocity),
                    )
                }
            },
        )
    }

    /// Powder with bSCt enabled: Smpl emits children instead of the single quad.
    /// Smpl 字段布局参考 VFXEditor，尺寸与旋转打包参考客户端指令。
    /// 重力、发射方向、运动与绑定仍使用近似，尚无客户端轨迹验证。
    fn push_powder(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        out: &mut Vec<VfxQuad>,
    ) {
        self.push_powder_with_state(ctx, item, particle, None, out);
    }

    fn push_powder_with_state(
        &self,
        ctx: &SpawnContext,
        item: &AvfxEmitterItem,
        particle: &AvfxParticle,
        state: Option<&powder::SpawnerState>,
        out: &mut Vec<VfxQuad>,
    ) {
        let Some(simple) = &particle.simple else {
            return;
        };
        if simple.create_count as i16 <= 0 {
            return;
        }
        // spawner 年龄 = 粒子年龄（本体寿命即粒子 Life）。
        let spawner_age = ctx.clock.elapsed(ctx.age) * ctx.clock.rate;
        let particle_age = ctx.clock.age(ctx.age);
        let position_type = simple.injection_position_type as i8;
        let direction_type = simple.injection_direction_type as i8;
        // SIPT=2 is fed by an external point source, not a zero origin.
        // 0x1403e806d -> 0x1403e74f0 clears the birth gate and only restores
        // it after obtaining a valid source and filling its points. No such
        // source is attached to this runtime yet, so no children can start.
        if position_type == 2 {
            return;
        }
        // The client reads IJMN/VBMN as signed bytes. SIPT=0 may prefill a
        // normal for SIDT=5, but only SIPT=1 pre-fills a model position.
        let emit_model = (position_type == 1 || direction_type == 5)
            .then(|| self.simple_model(simple.injection_model_index))
            .flatten();
        let bind_model = self.simple_model(simple.injection_vertex_bind_model_index);
        let spawner_color = ctx.color(particle);
        let tex = ResolvedTexture::of(particle, spawner_age, ctx.seed);
        // Client 0x1403f9969 measures the current spawner matrix's X/Y columns.
        let parent_scale = if simple.scale_by_parent {
            let (parent, _) = influence_transform(item, ctx);
            let (scale, parent_basis) =
                particle_scale_and_parent(ctx, particle, particle_age, parent);
            let basis = basis_mul(
                parent_basis,
                rotation_scale_basis(particle_orientation(ctx, particle, particle_age), scale),
            );
            std::array::from_fn(|axis| {
                let [x, y, z] = basis[axis];
                (x * x + y * y + z * z).sqrt()
            })
        } else {
            // 0x1403fc5df captures the +0x38 Binder/Document getter;
            // 0x1403fb383 multiplies the two half extents by these values.
            [ctx.binder_base.scale[0], ctx.binder_base.scale[1]]
        };
        // SBDT reads the current emitter directly, independently of ItPr PICd.
        // Modes 3/4 divide each original column by the corresponding +0x38
        // base scale before mode 3 permutes it (0x1403fc7c3..7f7).
        let emitter_basis = ctx.emitter_now.world().linear;
        let direction_basis = if matches!(simple.base_direction_type as i8, 3 | 4) {
            std::array::from_fn(|column| {
                emitter_basis[column].map(|value| value / ctx.binder_base.scale[column])
            })
        } else {
            emitter_basis
        };
        if !direction_basis.into_iter().flatten().all(f32::is_finite) {
            // The native division is undefined at zero base scale. Keep the
            // numerical operation, but do not upload its nonfinite geometry.
            return;
        }
        let (facing_basis, facing) = match simple.base_direction_type as i8 {
            0 => (
                VFX_IDENTITY_BASIS,
                crate::parser::rotation_direction_base::SCREEN_BILLBOARD,
            ),
            1 | 3 => (
                [
                    direction_basis[0],
                    direction_basis[2].map(|v| -v),
                    direction_basis[1],
                ],
                crate::parser::rotation_direction_base::NONE,
            ),
            2 | 4 => (
                direction_basis,
                crate::parser::rotation_direction_base::NONE,
            ),
            _ => (
                VFX_IDENTITY_BASIS,
                crate::parser::rotation_direction_base::CAMERA_BILLBOARD,
            ),
        };
        let depth_offset = self.spawner_depth_offset(ctx, item, particle);
        for slot_index in 0..(simple.create_count as i16).max(0) as u64 {
            if out.len() >= self.max_quads {
                return;
            }
            let model_vertex = emit_model.and_then(|model| {
                powder_emit_vertex(model, powder::birth_model_ordinal(simple, slot_index))
            });
            let model_normal = (direction_type == 5)
                .then(|| model_vertex.map(|vertex| vertex.normal))
                .flatten();
            let staged_slot = state.and_then(|state| state.slots.get(slot_index as usize));
            let stateless_slot;
            let slot = if let Some(staged) = staged_slot {
                &staged.definition
            } else {
                stateless_slot = powder::SimpleSlot::new_with_direction(
                    simple,
                    ctx.seed,
                    ctx.create_index,
                    slot_index,
                    model_normal,
                );
                &stateless_slot
            };
            let timing = if let Some(staged) = staged_slot {
                (staged.phase == powder::SlotPhase::Active).then_some((spawner_age, staged.age))
            } else {
                slot.sample(spawner_age, simple.create_new_after_delete)
            };
            let Some((birth, sub_age)) = timing else {
                continue;
            };
            // AVFXTools PowderSpawner latches the transformed source point when
            // each child is born. Replaying a later query must keep that point.
            let at_birth = ctx.at_age(birth / ctx.clock.rate - ctx.clock.warmup);
            // bBnP keeps the slot in the parent's binding path. The client
            // does not bake the birth-time parent matrix into that slot, so
            // a moving parent is sampled at the current frame instead.
            let transform_ctx = if simple.bind_parent { ctx } else { &at_birth };
            let age = ctx.clock.age(transform_ctx.age);
            let (parent, drift) = influence_transform(item, transform_ctx);
            let origin = particle_position(transform_ctx, particle, age, parent.linear, drift);
            let (scale, parent_basis) =
                particle_scale_and_parent(transform_ctx, particle, age, parent);
            let basis = basis_mul(
                parent_basis,
                rotation_scale_basis(particle_orientation(transform_ctx, particle, age), scale),
            );
            // Camera-facing source geometry still lacks the GPU facing basis.
            let local_birth = if position_type == 1 {
                model_vertex.map_or([0.; 3], |v| {
                    std::array::from_fn(|a| v.position[a] + slot.birth_offset[a])
                })
            } else {
                slot.birth_offset
            };
            let offset = basis_transform(
                basis,
                powder::packed_position(local_birth, bind_model.is_some()),
            );
            // SIPT=2 bypasses the birth matrix and the draw-time bBnP matrix.
            let base: [f32; 3] = if simple.injection_position_type as i8 == 2 {
                [0.0; 3]
            } else {
                std::array::from_fn(|axis| origin[axis] + offset[axis])
            };
            // 0x1403fbe43 transforms the initial velocity at birth unless
            // bBnP or SIPT=2 keeps the slot local. Per-axis decay happens
            // afterwards, so it cannot commute with a rotated basis.
            let velocity = if !simple.bind_parent && position_type != 2 {
                basis_transform(basis, slot.velocity)
            } else {
                slot.velocity
            };
            // Client 0x1403f9351/0x1403f9cc9 skips FltR/FltS without VBMN.
            let travel: [f32; 3] = std::array::from_fn(|axis| {
                if staged_slot.is_some() {
                    return 0.0;
                }
                if (simple.injection_vertex_bind_model_index as i8) >= 0 {
                    powder::bound_velocity_displacement(
                        velocity[axis],
                        simple.coord_accuracy[axis],
                        sub_age,
                        simple.velocity_flattery_rate,
                        simple.velocity_flattery_speed,
                    )
                } else {
                    powder::velocity_displacement(
                        velocity[axis],
                        simple.coord_accuracy[axis],
                        sub_age,
                    )
                }
            });
            if !travel.into_iter().all(f32::is_finite) {
                continue;
            }
            // Parent-bound slots accumulate local motion; 0x1403f9e52
            // transforms the complete draw position using the current basis.
            let travel = if simple.bind_parent && position_type != 2 {
                basis_transform(basis, travel)
            } else {
                travel
            };
            let binding = bind_model
                .and_then(|model| {
                    powder_emit_vertex(model, powder::block_first_slot(simple, slot_index))
                })
                .map(|vertex| {
                    let local = std::array::from_fn(|axis| {
                        vertex.position[axis] + slot.binding_offset[axis]
                    });
                    powder::packed_position(local, true)
                })
                .or(slot.captured_binding);
            // 0x1403f9c80 computes CG * age² / 2, but the VBMN branch
            // at 0x1403f9dfe replaces it with interpolation from the raw
            // slot position. SIPT=2 bypasses that branch entirely.
            let gravity = if binding.is_some() {
                [0.0; 3]
            } else {
                let gravity = [
                    0.5 * simple.coord_gravity[0] * sub_age * sub_age,
                    0.5 * simple.coord_gravity[1] * sub_age * sub_age,
                    0.5 * simple.coord_gravity[2] * sub_age * sub_age,
                ];
                // bBnP transforms the complete local draw position at
                // 0x1403f9e52, including gravity; SIPT=2 skips it as well.
                if simple.bind_parent && position_type != 2 {
                    basis_transform(basis, gravity)
                } else {
                    gravity
                }
            };
            let moving = if let Some(staged) = staged_slot {
                let position = if simple.bind_parent {
                    let offset = basis_transform(basis, staged.position);
                    std::array::from_fn(|axis| origin[axis] + offset[axis])
                } else {
                    staged.position
                };
                std::array::from_fn(|axis| position[axis] + gravity[axis])
            } else {
                std::array::from_fn(|axis| base[axis] + travel[axis] + gravity[axis])
            };
            let position = if let Some(point) = binding {
                // VBMN follows the current spawner matrix even when the
                // child's unbound birth position remains latched.
                let (bind_origin, bind_basis) = if simple.bind_parent {
                    (origin, basis)
                } else {
                    let age = ctx.clock.age(ctx.age);
                    let (parent, drift) = influence_transform(item, ctx);
                    let origin = particle_position(ctx, particle, age, parent.linear, drift);
                    let (scale, parent_basis) =
                        particle_scale_and_parent(ctx, particle, age, parent);
                    let basis = basis_mul(
                        parent_basis,
                        rotation_scale_basis(particle_orientation(ctx, particle, age), scale),
                    );
                    (origin, basis)
                };
                let bind = basis_transform(bind_basis, point);
                let progress = (simple.velocity_flattery_rate
                    + sub_age * simple.velocity_flattery_speed)
                    .clamp(0.0, 1.0);
                let factor = 0.5 - 0.5 * (std::f32::consts::PI * progress).cos();
                std::array::from_fn(|axis| {
                    moving[axis] + (bind_origin[axis] + bind[axis] - moving[axis]) * factor
                })
            } else {
                moving
            };
            if !position.into_iter().all(f32::is_finite) {
                continue;
            }
            let nominal_life = simple.create_interval_life as i16;
            let curve_t = if nominal_life > 0 {
                (sub_age / nominal_life as f32).powf(simple.scale_curve)
            } else {
                0.0
            };
            if !curve_t.is_finite() {
                continue;
            }
            let scale = [
                (simple.scale_start[0] + (simple.scale_end[0] - simple.scale_start[0]) * curve_t)
                    * slot.scale[0] as f32
                    / 50.0
                    * parent_scale[0],
                (simple.scale_start[1] + (simple.scale_end[1] - simple.scale_start[1]) * curve_t)
                    * slot.scale[1] as f32
                    / 50.0
                    * parent_scale[1],
            ];
            // 颜色帧簿：Frms 时间点之间插值 Cols。
            let color =
                sample_flipbook_offset(&simple.colors, &simple.frames, sub_age, slot.life_offset);
            // Client 0x1403fa0df multiplies by evaluated Col, then packs
            // through 0x1403af230. Quantizing either input first loses HDR.
            let color = apricot_vertex_color(std::array::from_fn(|axis| {
                color[axis] * spawner_color[axis]
            }));
            let (uv_origin, uv_scale) = slot.uv(simple, sub_age);
            out.push(VfxQuad {
                particle_type: particle.particle_type,
                particle_index: item.target_index as usize,
                soft_particle: particle.is_soft_particle,
                soft_particle_fade_range: self.file.global.effective_soft_particle_fade_range(),
                depth_offset_type: particle.depth_offset_type,
                depth_offset,
                parallel_blur_mask: None,
                powder_single: false,
                windmill_uv_type: 0,
                disc: None,
                polygon: None,
                laser: None,
                line: None,
                polyline: None,
                decal: None,
                parent_basis: facing_basis,
                movement_direction: [0.0; 3],
                facing_parent_basis: emitter_basis,
                position,
                size: scale,
                orientation: quat_from_euler(2, slot.angles(sub_age)),
                rotation_direction_base: facing,
                color,
                draw_layer: self.file.global.draw_layer,
                soft_key_offset: self.file.global.soft_key_offset,
                draw_priority: i32::from(particle.draw_priority as i8),
                draw_order: None,
                pivot: simple.pivot,
                texture_indexes: tex.texture_indexes,
                texture_uv_sets: tex.texture_uv_sets,
                combine_mode_tc1: tex.combine_mode_tc1,
                combine_modes: tex.combine_modes,
                color_to_alpha: tex.color_to_alpha,
                uv_origins: {
                    let mut origins = tex.uv_origins;
                    origins[0] = uv_origin;
                    origins
                },
                uv_scales: {
                    let mut scales = tex.uv_scales;
                    scales[0] = uv_scale;
                    scales
                },
                // Powder/Windmill use their dedicated raw-UV shader path and
                // configure no Apricot UvSet records.
                uv_by_pixel_position: [false; 4],
                uv_rotations: [0.0; 4],
                texture_borders: tex.texture_borders,
                texture_filters: tex.texture_filters,
                texture1_is_shape_mask: tex.texture1_is_shape_mask,
                texture1_enabled: tex.texture1_enabled,
                texture1_use_screen_copy: tex.texture1_use_screen_copy,
                draw_mode: particle.draw_mode,
                depth_test: particle.depth_test,
                depth_write: particle.depth_write,
                cull_mode: particle.culling_type,
                texture_distortion_index: tex.texture_distortion_index,
                distortion_power: tex.distortion_power,
                distortion_targets: tex.distortion_targets,
                uvd_origin: tex.uvd_origin,
                uvd_scale: tex.uvd_scale,
                uvd_rotation: tex.uvd_rotation,
                uvd_by_pixel_position: false,
                distortion_uv_set: tex.distortion_uv_set,
                distortion_borders: tex.distortion_borders,
                distortion_filter: tex.distortion_filter,
                texture_palette_index: tex.texture_palette_index,
                palette_offset: tex.palette_offset,
                palette_border: tex.palette_border,
                palette_filter: tex.palette_filter,
            });
        }
    }
}

fn simple_spawner_matrix(
    ctx: &SpawnContext,
    item: &AvfxEmitterItem,
    particle: &AvfxParticle,
) -> VfxBinderMatrix {
    let age = ctx.clock.age(ctx.age);
    let (parent, drift) = influence_transform(item, ctx);
    let position = particle_position(ctx, particle, age, parent.linear, drift);
    let (scale, parent_basis) = particle_scale_and_parent(ctx, particle, age, parent);
    VfxBinderMatrix {
        position,
        basis: basis_mul(
            parent_basis,
            rotation_scale_basis(particle_orientation(ctx, particle, age), scale),
        ),
    }
}

fn powder_emit_vertex(
    model: &crate::parser::VfxModelGeometry,
    ordinal: u64,
) -> Option<&crate::parser::VfxEmitVertex> {
    if model.emit_vertex_numbers.is_empty() {
        return None;
    }
    let number = model
        .emit_vertex_numbers
        .get((ordinal % model.emit_vertex_numbers.len() as u64) as usize)?;
    model.emit_vertices.get(*number as u16 as usize)
}

fn model_number_random_base(value: i32, random_type: i32, seed: u64) -> i32 {
    if value <= 0 || !matches!(random_type, 0..=2) {
        return 0;
    }
    let mut random = SplitMix64::seeded(seed, 0, 0, 0x4d4e_5256);
    model_number_random_base_from_unit(value, random_type, random.next_u64() as u16)
}

fn model_number_random_base_from_unit(value: i32, random_type: i32, unit: u16) -> i32 {
    if value <= 0 || !matches!(random_type, 0..=2) {
        return 0;
    }
    let unit = i32::from(unit);
    let unsigned = |maximum: i32| maximum.wrapping_add(1).wrapping_mul(unit) / 65_536;
    match random_type {
        0 => unsigned(value.wrapping_mul(2)).wrapping_sub(value),
        1 => unsigned(value),
        2 => unsigned(value).wrapping_sub(value),
        _ => 0,
    }
}

fn cvttss2si(value: f32) -> i32 {
    if (-2147483648.0..2147483648.0).contains(&value) {
        value as i32
    } else {
        i32::MIN
    }
}

// LightModel MNO and both Smpl prefill passes compare signed bytes for
// the compiled index and the Document model count.
fn document_model_index(raw: i32, model_count: usize) -> Option<usize> {
    let index = raw as i8;
    (index >= 0 && index < model_count as i8).then_some(index as usize)
}

/// Installed Model Draw 1403efd10 uses a clamped pool *slot* and preserves
/// the unclamped curve value in the interpolation weight.
fn model_morph_pair(pool: &[i32], value: f32, model_count: usize) -> Option<(usize, VfxModelMorph)> {
    if pool.is_empty() || !value.is_finite() {
        return None;
    }
    let slot = (cvttss2si(value).max(0) as usize).min(pool.len().saturating_sub(2));
    let next = (slot + 1).min(pool.len() - 1);
    Some((
        document_model_index(pool[slot], model_count)?,
        VfxModelMorph {
            model_index: document_model_index(pool[next], model_count)?,
            weight: value - slot as f32,
        },
    ))
}

fn model_particle_value(particle: &AvfxParticle, ages: CurveAges, seed: u64) -> i32 {
    let AvfxParticleData::Model {
        model_number_random_value,
        model_number_random_type,
        ..
    } = &particle.data
    else {
        return 0;
    };
    let random_base =
        model_number_random_base(*model_number_random_value, *model_number_random_type, seed);
    model_particle_value_with_base(particle, ages, random_base)
}

fn model_particle_value_with_base(
    particle: &AvfxParticle,
    ages: CurveAges,
    random_base: i32,
) -> i32 {
    let AvfxParticleData::Model {
        animation_number, ..
    } = &particle.data
    else {
        return 0;
    };
    let number = animation_number
        .as_ref()
        .map(|curve| curve.value_at(ages.local, ages.total, 0.0))
        .unwrap_or(0.0);
    cvttss2si(number).wrapping_add(random_base)
}

fn model_index_from_value(particle: &AvfxParticle, value: i32) -> i32 {
    let AvfxParticleData::Model { model_indexes, .. } = &particle.data else {
        return -1;
    };
    if model_indexes.is_empty() {
        return -1;
    }
    let selected = model_indexes[value.unsigned_abs() as usize % model_indexes.len()];
    i32::from(selected as i8)
}

fn model_particle_index(particle: &AvfxParticle, ages: CurveAges, seed: u64) -> i32 {
    let AvfxParticleData::Model {
        model_number_random_interval,
        model_indexes,
        ..
    } = &particle.data
    else {
        return -1;
    };
    let Some(&fallback) = model_indexes.first() else {
        return -1;
    };

    // Model constructor 0x1403edb17 draws the First random base once. Draw
    // 0x1403ee505 then truncates NoAn, adds that base and maps its unsigned
    // absolute value through MdNo. Our stable instance seed preserves the
    // range and lifetime but not the client's process-wide TLS draw order.
    let selected = if *model_number_random_interval <= 0 {
        return model_index_from_value(particle, model_particle_value(particle, ages, seed));
    } else {
        fallback
    };
    i32::from(selected as i8)
}

/// 粒子的贴图/UV 解析结果（TC1 基准层 + TC2..TC4 合成层 + TD 扭曲层）。
struct ResolvedTexture {
    texture_indexes: [i32; 4],
    texture_uv_sets: [i32; 4],
    combine_mode_tc1: [i32; 2],
    combine_modes: [[i32; 2]; 3],
    color_to_alpha: [bool; 4],
    uv_origins: [[f32; 2]; 4],
    uv_scales: [[f32; 2]; 4],
    uv_by_pixel_position: [bool; 4],
    /// 各层基底 UV 绕 (0.5, 0.5) 的旋转（UvSet `Rot` + `RotR` 随机，弧度）。
    uv_rotations: [f32; 4],
    texture_borders: [[i32; 2]; 4],
    texture_filters: [i32; 4],
    texture_normal_index: i32,
    normal_uv_set: i32,
    normal_uv_origin: [f32; 2],
    normal_uv_scale: [f32; 2],
    normal_uv_rotation: f32,
    normal_uv_by_pixel_position: bool,
    normal_texture_borders: [i32; 2],
    normal_texture_filter: i32,
    normal_power: f32,
    reflection_enabled: bool,
    reflection_use_screen_copy: bool,
    reflection_texture_index: i32,
    reflection_texture_filter: i32,
    reflection_calculate_color: i32,
    reflection_rate: f32,
    reflection_power: f32,
    texture1_is_shape_mask: bool,
    texture1_enabled: bool,
    texture1_use_screen_copy: bool,
    texture_distortion_index: i32,
    distortion_power: f32,
    distortion_targets: u32,
    distortion_uv_set: i32,
    uvd_origin: [f32; 2],
    uvd_scale: [f32; 2],
    uvd_rotation: f32,
    uvd_by_pixel_position: bool,
    distortion_borders: [i32; 2],
    distortion_filter: i32,
    texture_palette_index: i32,
    palette_offset: f32,
    palette_border: i32,
    palette_filter: i32,
}

impl ResolvedTexture {
    fn of(particle: &AvfxParticle, age: f32, seed: u64) -> Self {
        Self::at(particle, age, age, seed)
    }

    fn at(particle: &AvfxParticle, age: f32, draw_age: f32, seed: u64) -> Self {
        Self::at_times(
            particle,
            CurveAges {
                local: age,
                total: age,
            },
            CurveAges {
                local: draw_age,
                total: draw_age,
            },
            seed,
        )
    }

    fn at_times(particle: &AvfxParticle, ages: CurveAges, draw_ages: CurveAges, seed: u64) -> Self {
        Self::at_times_with_client(particle, ages, draw_ages, seed, None)
    }

    fn at_times_with_client(
        particle: &AvfxParticle,
        ages: CurveAges,
        draw_ages: CurveAges,
        seed: u64,
        client: Option<particle_curves::VfxClientParticleTextureValues>,
    ) -> Self {
        let uv = |index: i32| -> ([f32; 2], [f32; 2], f32, bool) {
            let index = (index & 7) as usize;
            particle
                .uv_sets
                .get(index)
                .map(|set| {
                    // Shared references to one UvSt reuse its values; different
                    // sets have independent random curves (AVFXTools UV1..UV4).
                    let seed = SplitMix64::seeded(seed, index as u64, 0x5556, 0).next_u64();
                    (
                        eval2_seeded_at(&set.scroll, ages, 0.0, seed ^ 0x5C01),
                        eval2_seeded_at(&set.scale, ages, 1.0, seed ^ 0x5C1E),
                        // UvSet Rot + RotR 随机（弧度，绕 0.5 中心）。
                        curve_value_seeded_at(
                            &set.rotation,
                            &set.rotation_random,
                            ages,
                            0.0,
                            seed ^ 0xA07,
                        ),
                        set.calculate_uv == 1,
                    )
                })
                .unwrap_or(([0.0, 0.0], [1.0, 1.0], 0.0, false))
        };
        let tcs = [
            particle.texture_color1.as_ref(),
            particle.texture_color2.as_ref(),
            particle.texture_color3.as_ref(),
            particle.texture_color4.as_ref(),
        ];
        let mut texture_indexes = [-1; 4];
        let mut texture_uv_sets = [0; 4];
        let mut color_to_alpha = [false; 4];
        let mut uv_origins = [[0.0; 2]; 4];
        let mut uv_scales = [[1.0; 2]; 4];
        let mut uv_by_pixel_position = [false; 4];
        let mut uv_rotations = [0.0; 4];
        let mut texture_borders = [[0; 2]; 4];
        let mut texture_filters = [1; 4];
        let mut texture1_is_shape_mask = false;
        for (i, tc) in tcs.iter().enumerate() {
            let Some(tc) = tc.filter(|t| t.enabled) else {
                continue;
            };
            let uv_set_index = tc.uv_set_index & 7;
            texture_uv_sets[i] = uv_set_index;
            texture_filters[i] = tc.texture_filter;
            texture_indexes[i] = if i == 0 {
                client
                    .and_then(|c| c.texture_index)
                    .unwrap_or_else(|| tc1_texture_index(tc, ages, seed))
            } else {
                tc.texture_index
            };
            // UvSet 动画对无贴图层也保留（翻页覆盖以它为基底）。
            let (origin, scale, rot, by_pixel_position) = uv(uv_set_index);
            uv_origins[i] = origin;
            uv_scales[i] = scale;
            uv_rotations[i] = rot;
            uv_by_pixel_position[i] = by_pixel_position;
            if texture_indexes[i] < 0 && !(i == 0 && matches!(texture_indexes[i], -2 | -3 | -5)) {
                continue;
            }
            color_to_alpha[i] = tc.color_to_alpha;
            texture_borders[i] = [tc.texture_border_u, tc.texture_border_v];
            if i == 0 {
                texture1_is_shape_mask = tc.is_shape_mask();
            }
        }
        // TD：扭曲贴图用其 UvSN 指向的 UvSet 变换采样；bT1..bT4 按各层
        // 实际引用的 UvSet 序号映射到渲染端 uv1..4。
        let td = particle
            .texture_distortion
            .as_ref()
            .filter(|t| t.enabled && t.texture_index >= 0);
        let (
            texture_distortion_index,
            distortion_power,
            distortion_targets,
            uvd,
            dborders,
            duv_set,
        ) = match td {
            Some(td) => {
                let uv_set_index = td.uv_set_index & 7;
                let uvd = uv(uv_set_index);
                let mut targets = 0u32;
                for (i, tc) in tcs.iter().enumerate() {
                    let Some(tc) = tc.filter(|t| t.enabled) else {
                        continue;
                    };
                    // bT(i+1) 扭曲 UvSet i。
                    let hit = (0..4).any(|u| tc.uv_set_index & 7 == u as i32 && td.target_uv[u]);
                    if hit {
                        targets |= 1 << i;
                    }
                }
                (
                    td.texture_index,
                    {
                        let power = td.power.value_at(draw_ages.local, draw_ages.total, 0.0);
                        if particle.particle_type == Some(ParticleType::Quad) {
                            quantize_quad_distortion(power)
                        } else {
                            power
                        }
                    },
                    targets,
                    uvd,
                    [td.texture_border_u, td.texture_border_v],
                    uv_set_index,
                )
            }
            None => (-1, 0.0, 0, ([0.0, 0.0], [1.0, 1.0], 0.0, false), [0, 0], 0),
        };
        let mut combine_modes = [[0; 2]; 3];
        for (i, tc) in tcs[1..].iter().enumerate() {
            if let Some(tc) = tc.filter(|t| t.enabled) {
                combine_modes[i] = [tc.calculate_color, tc.calculate_alpha];
            }
        }
        let combine_mode_tc1 = particle
            .texture_color1
            .as_ref()
            .filter(|t| t.enabled)
            .map(|tc| [tc.calculate_color, tc.calculate_alpha])
            .unwrap_or([0, 3]);
        let tp = particle
            .texture_palette
            .as_ref()
            .filter(|tp| tp.enabled && tp.texture_index >= 0);
        let (texture_palette_index, palette_offset, palette_border, palette_filter) = tp
            .map(|tp| {
                (
                    tp.texture_index,
                    client.and_then(|c| c.palette_offset).map_or_else(
                        || {
                            particle_palette_offset(
                                particle,
                                curve_value_seeded_at(
                                    &tp.offset,
                                    &tp.offset_random,
                                    draw_ages,
                                    0.0,
                                    seed ^ 0x5041_4C45,
                                ),
                            )
                        },
                        |value| value,
                    ),
                    tp.texture_border,
                    tp.texture_filter,
                )
            })
            .unwrap_or((-1, 0.0, 0, 1));
        let tn = particle
            .texture_normal
            .as_ref()
            .filter(|tn| tn.enabled && tn.texture_index >= 0);
        let (
            texture_normal_index,
            normal_uv_set,
            normal_uv,
            normal_texture_borders,
            normal_texture_filter,
            normal_power,
        ) = tn
            .map(|tn| {
                let uv_set_index = tn.uv_set_index & 7;
                (
                    tn.texture_index,
                    uv_set_index,
                    uv(uv_set_index),
                    [tn.texture_border_u, tn.texture_border_v],
                    tn.texture_filter,
                    tn.power.value_at(draw_ages.local, draw_ages.total, 0.0),
                )
            })
            .unwrap_or((-1, 0, ([0.0; 2], [1.0; 2], 0.0, false), [0; 2], 1, 0.0));
        let tr = particle.texture_reflection.as_ref().filter(|tr| tr.enabled);
        let (
            reflection_enabled,
            reflection_use_screen_copy,
            reflection_texture_index,
            reflection_texture_filter,
            reflection_calculate_color,
            reflection_rate,
            reflection_power,
        ) = tr
            .map(|tr| {
                (
                    true,
                    tr.use_screen_copy,
                    tr.texture_index,
                    tr.texture_filter,
                    tr.calculate_color,
                    tr.rate.value_at(draw_ages.local, draw_ages.total, 0.0),
                    tr.power.value_at(draw_ages.local, draw_ages.total, 0.0),
                )
            })
            .unwrap_or((false, false, -1, 1, 0, 0.0, 0.0));
        Self {
            texture_indexes,
            texture_uv_sets,
            combine_mode_tc1,
            combine_modes,
            color_to_alpha,
            uv_origins,
            uv_scales,
            uv_by_pixel_position,
            uv_rotations,
            texture_borders,
            texture_filters,
            texture_normal_index,
            normal_uv_set,
            normal_uv_origin: normal_uv.0,
            normal_uv_scale: normal_uv.1,
            normal_uv_rotation: normal_uv.2,
            normal_uv_by_pixel_position: normal_uv.3,
            normal_texture_borders,
            normal_texture_filter,
            normal_power,
            reflection_enabled,
            reflection_use_screen_copy,
            reflection_texture_index,
            reflection_texture_filter,
            reflection_calculate_color,
            reflection_rate,
            reflection_power,
            texture1_is_shape_mask,
            texture1_enabled: tcs[0].is_some_and(|tc| tc.enabled),
            texture1_use_screen_copy: tcs[0].is_some_and(|tc| tc.use_screen_copy),
            texture_distortion_index,
            distortion_power,
            distortion_targets,
            distortion_uv_set: duv_set,
            uvd_origin: uvd.0,
            uvd_scale: uvd.1,
            uvd_rotation: uvd.2,
            uvd_by_pixel_position: uvd.3,
            distortion_borders: dborders,
            distortion_filter: td.map_or(1, |td| td.texture_filter),
            texture_palette_index,
            palette_offset,
            palette_border,
            palette_filter,
        }
    }
}

fn tc1_texture_index(
    texture: &crate::parser::AvfxParticleTexture,
    ages: CurveAges,
    seed: u64,
) -> i32 {
    if let Some(source) = texture.tc1_builtin_source() {
        return source;
    }
    let animated = texture.tc1_has_animated_selection();
    if !animated || texture.texture_list.is_empty() {
        return texture.tc1_static_texture();
    }
    let list_len = i32::try_from(texture.texture_list.len() & 0xff).unwrap_or(0);
    if list_len == 0 {
        return -1;
    }
    let value = texture
        .tex_n
        .as_ref()
        .map_or(0.0, |curve| curve.value_at(ages.local, ages.total, 0.0))
        + texture.tex_n_random.as_ref().map_or(0.0, |curve| {
            curve_random_value_at(curve, ages, seed ^ 0x5458_4E52)
        });
    // The client stores the TLst count in 8 bits, initializes this positive
    // bias while parsing, then truncates the combined TxN/TxNR result once.
    let biased = list_len.wrapping_shl(16).wrapping_add(cvttss2si(value));
    let slot = biased % list_len;
    let Some(&selected) = usize::try_from(slot)
        .ok()
        .and_then(|slot| texture.texture_list.get(slot))
    else {
        return -1;
    };
    i32::from(selected as u8 as i8)
}

/// RGBA received by Apricot vertex shaders after the client packs four signed shorts.
/// The upper-bound comparison picks 10000 on unordered inputs, including NaN.
pub fn apricot_vertex_color(color: [f32; 4]) -> [f32; 4] {
    color.map(|value| (value * 1000.0).min(10000.0).max(0.0).trunc() * 0.001)
}

fn quantize_quad_distortion(power: f32) -> f32 {
    // Client 0x1403e7223: f32 * 255, CVTTSS2SI, low byte, UNORM at input.
    // CVTTSS2SI returns INT_MIN on overflow/NaN, whose low byte is zero.
    let scaled = power * 255.0;
    let integer = if (-2147483648.0..2147483648.0).contains(&scaled) {
        scaled as i32
    } else {
        i32::MIN
    };
    f32::from(integer as u8) / 255.0
}

fn particle_palette_offset(particle: &AvfxParticle, value: f32) -> f32 {
    // Model/LightModel +3e0 writes a float uniform (3e73c0); vertex-backed
    // shapes use +3c8 and its UNORM8 byte (3e7250).
    if matches!(
        particle.particle_type,
        Some(ParticleType::Model | ParticleType::LightModel)
    ) {
        value
    } else {
        quantize_palette_offset(value)
    }
}

fn quantize_palette_offset(offset: f32) -> f32 {
    // Client 0x1403e7288: (POff + POfR) * 255, CVTTSS2SI, low byte, UNORM input.
    let scaled = offset * 255.0;
    let integer = if (-2147483648.0..2147483648.0).contains(&scaled) {
        scaled.trunc() as i32
    } else {
        i32::MIN
    };
    (integer as u8) as f32 / 255.0
}

/// 颜色帧簿求值：`frames` 为时间点，`colors` 逐段线性插值。
#[cfg(test)]
fn sample_flipbook(colors: &[[u8; 4]; 4], frames: &[i16; 4], age: f32) -> [f32; 4] {
    sample_flipbook_offset(colors, frames, age, 0)
}

fn sample_flipbook_offset(
    colors: &[[u8; 4]; 4],
    frames: &[i16; 4],
    age: f32,
    offset: i32,
) -> [f32; 4] {
    let to_f32 = |c: [u8; 4]| {
        [
            c[0] as f32 / 255.0,
            c[1] as f32 / 255.0,
            c[2] as f32 / 255.0,
            c[3] as f32 / 255.0,
        ]
    };
    if age <= frames[0] as f32 {
        return to_f32(colors[0]);
    }
    if age >= (frames[3] as i32 + offset) as f32 {
        return to_f32(colors[3]);
    }
    for i in 0..3 {
        let t0 = (frames[i] as i32 + offset) as f32;
        let t1 = (frames[i + 1] as i32 + offset) as f32;
        if age < t1 {
            // Client selects the first strictly later frame, skipping repeated
            // keys, then interpolates byte values before dividing by 255.
            let local = (age - t0) / (t1 - t0);
            return std::array::from_fn(|channel| {
                lerp(
                    colors[i][channel] as f32,
                    colors[i + 1][channel] as f32,
                    local,
                ) / 255.0
            });
        }
    }
    to_f32(colors[3])
}

/// Count selection is independent of event routing and target lifetime.
/// Client CVTTSS2SI returns INT_MIN for nonfinite/out-of-range CrC, then skips it.
fn emitter_create_count(emitter: &AvfxEmitter, item: &AvfxEmitterItem, age: f32) -> u64 {
    emitter_create_count_at(emitter, item, age, age)
}

fn emitter_create_count_at(
    emitter: &AvfxEmitter,
    item: &AvfxEmitterItem,
    local_age: f32,
    total_age: f32,
) -> u64 {
    let count = match item.create_time {
        0 => {
            let value = emitter.create_count.value_at(local_age, total_age, 0.0);
            if !(0.0..2147483648.0).contains(&value) {
                return 0;
            }
            value as i32
        }
        1 | 2 => item.create_count,
        _ => 0,
    };
    count.max(0) as u64
}

fn emitter_create_count_at_seeded(
    emitter: &AvfxEmitter,
    item: &AvfxEmitterItem,
    local_age: f32,
    total_age: f32,
    event: u64,
    seed: u64,
) -> u64 {
    if item.create_time != 0 {
        return emitter_create_count_at(emitter, item, local_age, total_age);
    }
    let random = &emitter.create_count_random;
    let random_seed = if matches!(random.random_type & 7, 0..=2) {
        seed
    } else {
        seed ^ event
    };
    let value = emitter.create_count.value_at(local_age, total_age, 0.0)
        + curve_random_value_at(
            random,
            CurveAges {
                local: local_age,
                total: total_age,
            },
            random_seed,
        );
    if !(0.0..2147483648.0).contains(&value) {
        return 0;
    }
    (value as i32).max(0) as u64
}

fn emitter_can_create(emitter: &AvfxEmitter, item: &AvfxEmitterItem) -> bool {
    if item.generate_delay > 0 {
        // Positive delay suppresses the immediate initialization/finish batch.
        // Initialization needs a helper; finish helpers cannot attach directly
        // to the already dead emitter when PrLk is absent.
        let no_helper = match item.create_time {
            1 => item.create_count <= 1 && item.generate_delay_by_one,
            2 => item.create_count <= 1 || item.parameter_link == -1,
            _ => false,
        };
        if no_helper {
            return false;
        }
    }
    if item.create_time == 0 {
        let keys = &emitter.create_count.keys;
        if keys
            .first()
            .is_some_and(|first| keys.iter().any(|key| key.z.to_bits() != first.z.to_bits()))
        {
            return true;
        }
        // A zero CrC baseline can still produce creations through a nonzero
        // CrCR offset. Do not prune the event stream before seeded count
        // selection has had a chance to evaluate that random curve.
        if emitter
            .create_count_random
            .keys
            .iter()
            .any(|key| key.z != 0.0)
        {
            return true;
        }
    }
    // Avoid replaying empty child histories, even for queries far in the future.
    emitter_create_count(emitter, item, 0.0) != 0
}

fn last_creation_age(item: &AvfxEmitterItem, max_alive: Option<f32>) -> Option<f32> {
    let delay = item.generate_delay.max(0) as f32;
    match item.create_time {
        0 => max_alive.map(|age| age.max(0.0)),
        1 => Some(delay),
        2 => max_alive.map(|age| age.max(0.0) + delay),
        _ => None,
    }
}

/// Latch the next interval at each birth, so querying a later frame cannot rewrite
/// earlier events. The client's exact sampling rule for animated CrI is unverified.
#[cfg(test)]
fn emitter_events(
    emitter: &AvfxEmitter,
    oldest_birth: f32,
    until: f32,
) -> impl Iterator<Item = (u64, f32)> + '_ {
    clock_emitter_events(
        emitter,
        InstanceClock::root(emitter, -1.0),
        oldest_birth,
        until,
        0,
    )
}

fn item_events(
    emitter: &AvfxEmitter,
    clock: InstanceClock,
    create_time: i32,
    oldest_birth: f32,
    until: f32,
    interval_seed: u64,
) -> impl Iterator<Item = (u64, f32)> + '_ {
    let once = match create_time {
        1 => Some((0, -clock.warmup)),
        2 => clock
            .finish_frame()
            .filter(|&finish| until > finish)
            .map(|finish| (0, finish)),
        _ => None,
    };
    let periodic = (create_time == 0)
        .then(|| clock_emitter_events(emitter, clock, oldest_birth, until, interval_seed));
    once.into_iter().chain(periodic.into_iter().flatten())
}

fn clock_emitter_events(
    emitter: &AvfxEmitter,
    clock: InstanceClock,
    oldest_birth: f32,
    until: f32,
    interval_seed: u64,
) -> impl Iterator<Item = (u64, f32)> + '_ {
    let until = f64::from(clock.elapsed(until)) * f64::from(clock.rate);
    let interval_at = move |elapsed: f64, event: u64| {
        let frame = (elapsed / f64::from(clock.rate)) as f32 - clock.warmup;
        let ages = clock.ages(frame);
        let random = &emitter.create_interval_random;
        let seed = if matches!(random.random_type & 7, 0..=2) {
            interval_seed
        } else {
            interval_seed ^ event
        };
        emitter
            .create_interval
            .value_at(ages.local, ages.total, 0.0)
            + curve_random_value_at(random, ages, seed)
    };
    let initial_interval = interval_at(0.0, 0);
    let first = || {
        let constant = emitter
            .create_interval
            .keys
            .iter()
            .all(|key| key.z == emitter.create_interval.value(0.0, 0.0))
            && emitter
                .create_interval_random
                .keys
                .iter()
                .all(|key| key.z == 0.0);
        let oldest = f64::from((oldest_birth + clock.warmup).max(0.0)) * f64::from(clock.rate);
        if constant {
            return seek_constant_event((0, 0.0), initial_interval, oldest);
        }
        let curve = &emitter.create_interval;
        let random = &emitter.create_interval_random;
        let random_is_zero = random.keys.is_empty()
            || random.random_type & 7 >= 6
            || random.keys.iter().all(|key| key.z == 0.0);
        let random_tail = if random_is_zero {
            Some(0.0)
        } else if matches!(random.random_type & 7, 0..=2)
            && random.post_behavior == crate::parser::BEHAVIOR_CONST
            && random
                .keys
                .windows(2)
                .all(|keys| keys[0].scalar_time() <= keys[1].scalar_time())
        {
            random.keys.last().map(|key| f64::from(key.scalar_time()))
        } else {
            None
        };
        let constant_tail = if !clock.loops()
            && curve.post_behavior == crate::parser::BEHAVIOR_CONST
            && curve
                .keys
                .windows(2)
                .all(|keys| keys[0].scalar_time() <= keys[1].scalar_time())
        {
            curve.keys.last().zip(random_tail).map(|(key, random_end)| {
                // Initialization reads CrI before an assigned StFr age.
                // Consume that first interval before seeking the tail.
                (f64::from(key.scalar_time()).max(random_end)
                    - f64::from(clock.motion_range(-clock.warmup)[0]))
                .max(0.0)
                .max(f64::from(initial_interval))
            })
        } else {
            None
        };
        let mut first = (0, 0.0);
        if let Some(tail_start) = constant_tail {
            // Replay only the animated prefix to establish the actual event
            // phase. A keyframe need not itself be a birth event.
            while first.1 < oldest.min(tail_start) {
                let interval = interval_at(first.1, first.0);
                let Some(next) = next_emitter_event(first, interval) else {
                    return first;
                };
                if next.1 > oldest {
                    return first;
                }
                first = next;
            }
            if first.1 >= tail_start {
                first = seek_constant_event(first, interval_at(first.1, first.0), oldest);
            }
        }
        first
    };
    std::iter::successors(Some(first()), move |&(index, birth)| {
        let interval = interval_at(birth, index);
        next_emitter_event((index, birth), interval)
    })
    .take_while(move |&(_, birth)| birth <= until)
    .map(move |(index, birth)| (index, (birth / f64::from(clock.rate)) as f32 - clock.warmup))
}

fn next_emitter_event((index, birth): (u64, f64), interval: f32) -> Option<(u64, f64)> {
    let next_birth = birth + f64::from(interval);
    if !interval.is_finite() || interval <= 0.0 || !next_birth.is_finite() || next_birth <= birth {
        return None;
    }
    Some((index.checked_add(1)?, next_birth))
}

/// Retain the last event at or before `oldest`, with the same f64 additions as
/// full history enumeration. Multiplying the interval by the event number can
/// drift once additions round, changing both birth boundaries and random seeds.
fn seek_constant_event(mut event: (u64, f64), interval: f32, oldest: f64) -> (u64, f64) {
    while event.1 < oldest {
        let Some(next) = next_emitter_event(event, interval) else {
            break;
        };
        if next.1 > oldest {
            break;
        }
        event = next;

        // Within a binary exponent range, f64 has fixed spacing. After a
        // possible ties-to-even transition, repeated addition has a fixed
        // stride. Never jump across the next power of two, where spacing changes.
        let end = f64::from_bits(((event.1.to_bits() >> 52) + 1) << 52);
        let next = event.1 + f64::from(interval);
        let following = next + f64::from(interval);
        let stride = next - event.1;
        if stride <= 0.0 {
            break;
        }
        if next >= end || following >= end || following - next != stride {
            continue;
        }
        let limit = oldest.min(end.next_down());
        let mut jumps = (((limit - event.1) / stride).floor() as u64).min(u64::MAX - event.0);
        let mut birth = event.1 + jumps as f64 * stride;
        if birth > limit && jumps > 0 {
            jumps -= 1;
            birth = event.1 + jumps as f64 * stride;
        }
        event = (event.0 + jumps, birth);
    }
    event
}

/// Life 随机幅度的预览规则；其存储和量化不能套用标量曲线规则。
fn roll_amplitude(rng: &mut SplitMix64, random_type: u32, amp: f32) -> f32 {
    match random_type {
        1 | 4 => rng.next_f32() * amp,
        2 | 5 => -rng.next_f32() * amp,
        _ => (rng.next_f32() * 2.0 - 1.0) * amp,
    }
}

/// 幅度先插值，First 共用实例系数；Always 的完整更新时序仍按整数帧近似。
#[cfg(test)]
fn curve_random_value(curve: &crate::parser::AvfxCurve, time: f32, seed: u64) -> f32 {
    curve_random_value_at(
        curve,
        CurveAges {
            local: time,
            total: time,
        },
        seed,
    )
}

fn curve_random_value_at(curve: &crate::parser::AvfxCurve, ages: CurveAges, seed: u64) -> f32 {
    if curve.keys.is_empty() || curve.random_type & 7 >= 6 {
        return 0.0;
    }
    let time = if curve.post_behavior & 3 >= crate::parser::BEHAVIOR_ADD {
        ages.total
    } else {
        ages.local
    };
    // Continuous sampling has no callback history; integer age approximates
    // the draw index for Always curves outside staged gravity.
    random_curve_offset(
        curve.random_type,
        curve.value_at(ages.local, ages.total, 0.0),
        time.max(0.0) as u64,
        seed,
    )
}

fn random_curve_offset(random_type: u32, amplitude: f32, draw_index: u64, seed: u64) -> f32 {
    let draw_index = if matches!(random_type & 7, 3..=5) {
        draw_index
    } else {
        0
    };
    let draw = SplitMix64::seeded(seed, 0, draw_index, 0xB7E1).next_u64() as u16;
    scalar_random::offset(random_type, amplitude, draw)
}

/// 主曲线 + 随机偏移；无随机键或禁用模式时直接返回主值。
fn curve_value_seeded_at(
    main: &crate::parser::AvfxCurve,
    random: &crate::parser::AvfxCurve,
    ages: CurveAges,
    default: f32,
    seed: u64,
) -> f32 {
    let base = main.value_at(ages.local, ages.total, default);
    if random.keys.is_empty() || random.random_type & 7 >= 6 {
        return base;
    }
    let offset = curve_random_value_at(random, ages, seed);
    if main.keys.is_empty() && default.to_bits() == 0 {
        offset
    } else {
        offset + base
    }
}

/// 三轴主/随机曲线分别按 ACT/ACTR 连接，再叠加随机偏移。
fn eval3_seeded_at(
    curve3: &crate::parser::AvfxCurve3Axis,
    ages: CurveAges,
    default: f32,
    seed: u64,
) -> [f32; 3] {
    let base = curve3.evaluate_at(ages.local, ages.total, default);
    let randoms = [
        curve3.random_x.as_ref(),
        curve3.random_y.as_ref(),
        curve3.random_z.as_ref(),
    ];
    if !vector_curves::random_reader_enabled(curve3) {
        return base;
    }
    let mut extra = [0.0; 3];
    for (axis, random) in randoms.iter().enumerate() {
        if let Some(curve) = random {
            extra[axis] = curve_random_value_at(curve, ages, seed ^ (axis as u64 + 1) * 0x9E37);
        }
    }
    crate::parser::connect_axes3(curve3.axis_connect_random, &mut extra);
    [base[0] + extra[0], base[1] + extra[1], base[2] + extra[2]]
}

/// 两轴曲线求值 + 随机轴（UvSt 的 Scl/Scr 随机）。
#[cfg(test)]
fn eval2_seeded(
    curve2: &crate::parser::AvfxCurve2Axis,
    time: f32,
    default: f32,
    seed: u64,
) -> [f32; 2] {
    eval2_seeded_at(
        curve2,
        CurveAges {
            local: time,
            total: time,
        },
        default,
        seed,
    )
}

fn eval2_seeded_at(
    curve2: &crate::parser::AvfxCurve2Axis,
    ages: CurveAges,
    default: f32,
    seed: u64,
) -> [f32; 2] {
    let base = curve2.evaluate_at(ages.local, ages.total, default);
    let mut extra = [0.0; 2];
    if let Some(curve) = &curve2.random_x {
        extra[0] = curve_random_value_at(curve, ages, seed ^ 0x11);
    }
    if let Some(curve) = &curve2.random_y {
        extra[1] = curve_random_value_at(curve, ages, seed ^ 0x22);
    }
    match curve2.axis_connect_random {
        1 if curve2.random_x.is_some() => extra[1] = extra[0],
        2 if curve2.random_y.is_some() => extra[0] = extra[1],
        _ => {}
    }
    [base[0] + extra[0], base[1] + extra[1]]
}

fn loop_age(age: f32, start: i32, end: i32) -> f32 {
    if end > start && age >= end as f32 {
        start as f32 + (age - start as f32).rem_euclid((end as f32) - start as f32)
    } else {
        age
    }
}

/// Client color order: base + random, channel scales, then RGB brightness.
#[cfg(test)]
fn color_curve_seeded(cc: &crate::parser::AvfxColorCurve, age: f32, seed: u64) -> [f32; 4] {
    color_curve_seeded_at(
        cc,
        CurveAges {
            local: age,
            total: age,
        },
        seed,
    )
}

fn color_curve_seeded_at(
    cc: &crate::parser::AvfxColorCurve,
    ages: CurveAges,
    seed: u64,
) -> [f32; 4] {
    cc.compose_at(ages.local, ages.total, true, [1.0; 4], |channel, curve| {
        (curve.random_type & 7 < 6)
            .then(|| curve_random_value_at(curve, ages, seed ^ (0xC010 + channel as u64)))
    })
}

fn model_fresnel(
    data: &AvfxParticleData,
    cached_ages: CurveAges,
    draw_ages: CurveAges,
    seed: u64,
) -> Option<VfxFresnel> {
    let AvfxParticleData::Model {
        fresnel_type: kind @ 1..=3,
        fresnel_curve,
        fresnel_curve_random,
        fresnel_rotation,
        color_begin,
        color_end,
        ..
    } = data
    else {
        return None;
    };
    // FrC is evaluated during draw; FrRt and both colors are cached by +f0.
    let exponent = fresnel_curve
        .as_ref()
        .map_or(0.0, |c| c.value_at(draw_ages.local, draw_ages.total, 0.0))
        + fresnel_curve_random
            .as_ref()
            .map_or(0.0, |c| curve_random_value_at(c, draw_ages, seed ^ 0xF2C0));
    let rotation = fresnel_rotation.as_ref().map_or([0.0; 3], |c| {
        eval3_seeded_at(c, cached_ages, 0.0, seed ^ 0xF207)
    });
    Some(VfxFresnel {
        kind: *kind,
        direction: fresnel_axis(*kind, rotation),
        exponent,
        color_begin: color_curve_seeded_at(color_begin, cached_ages, seed ^ 0xF2B0),
        color_end: color_curve_seeded_at(color_end, cached_ages, seed ^ 0xF2E0),
    })
}

fn fresnel_axis(kind: i32, [x, y, z]: [f32; 3]) -> [f32; 3] {
    let (sx, cx) = x.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sz, cz) = z.sin_cos();
    // Client 2026.09.15: the two axis modes use different reference axes.
    // Mode 3 is subsequently multiplied by the model's linear transform and normalized.
    match kind {
        2 => [cx * sz - sx * sy * cz, -cx * cz - sx * sy * sz, -sx * cy],
        3 => [-cx * sy * cz - sx * sz, sx * cz - cx * sy * sz, -cx * cy],
        _ => [0.0; 3],
    }
}

fn particle_orientation(ctx: &SpawnContext, particle: &AvfxParticle, age: f32) -> [f32; 4] {
    particle_orientation_at(
        ctx,
        particle,
        CurveAges {
            local: age,
            total: age,
        },
    )
}

fn particle_orientation_at(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    ages: CurveAges,
) -> [f32; 4] {
    if particle.rotation_direction_base == crate::parser::rotation_direction_base::MOVE_DIRECTION {
        let mut z = particle_euler_at(ctx, particle, ages)[2];
        if ctx.motion.has_optional_components() {
            z += ctx.parent_components.at(ctx.age).rotation[2];
        }
        return quat_from_euler(particle.rotation_order, [0.0, 0.0, z]);
    }
    if particle.is_billboard() {
        let mut euler = particle_euler_at(ctx, particle, ages);
        // RBDT 5/6/9 rebuild the drawing basis using the parent-Z getter.
        euler[2] += ctx.parent_components.at(ctx.age).rotation[2];
        quat_from_euler(particle.rotation_order, euler)
    } else {
        particle_coordinate_orientation_at(ctx, particle, ages)
    }
}

fn particle_coordinate_orientation(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    age: f32,
) -> [f32; 4] {
    particle_coordinate_orientation_at(
        ctx,
        particle,
        CurveAges {
            local: age,
            total: age,
        },
    )
}

fn particle_coordinate_orientation_at(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    ages: CurveAges,
) -> [f32; 4] {
    let mut euler = particle_euler_at(ctx, particle, ages);
    if ctx.motion.has_optional_components() {
        let inherited = ctx.parent_components.at(ctx.age);
        euler = std::array::from_fn(|axis| euler[axis] + inherited.rotation[axis]);
    }
    quat_from_euler(particle.rotation_order, euler)
}

fn particle_coordinate_scale(ctx: &SpawnContext, particle: &AvfxParticle, age: f32) -> [f32; 3] {
    particle_coordinate_scale_at(
        ctx,
        particle,
        CurveAges {
            local: age,
            total: age,
        },
    )
}

fn particle_xyz_at(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    ages: CurveAges,
    channel: usize,
) -> [f32; 3] {
    let value = ctx.cached_xyz.map_or_else(
        || {
            let curves = [&particle.scale, &particle.rotation, &particle.position];
            eval3_seeded_at(
                curves[channel],
                ages,
                if channel == 0 { 1.0 } else { 0.0 },
                ctx.seed ^ [0x51C1, 0x307A, 0x9051][channel],
            )
        },
        |cache| cache[channel],
    );
    ctx.parameter_values
        .map_or(value, |link| link.apply_xyz(channel, value))
}

fn particle_coordinate_scale_at(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    ages: CurveAges,
) -> [f32; 3] {
    let local = particle_xyz_at(ctx, particle, ages, 0);
    if ctx.motion.has_optional_components() {
        let inherited = ctx.parent_components.at(ctx.age);
        std::array::from_fn(|axis| local[axis] * inherited.scale[axis])
    } else {
        local
    }
}

fn particle_euler_at(ctx: &SpawnContext, particle: &AvfxParticle, ages: CurveAges) -> [f32; 3] {
    // Client VR curves redirect injection motion; they do not add drawing angles.
    let rotation = particle_xyz_at(ctx, particle, ages, 1);
    std::array::from_fn(|axis| rotation[axis] + ctx.creation_angle[axis])
}

fn particle_scale_and_parent(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    age: f32,
    parent: EmitterBase,
) -> ([f32; 3], [[f32; 3]; 3]) {
    particle_scale_and_parent_at(
        ctx,
        particle,
        CurveAges {
            local: age,
            total: age,
        },
        parent,
    )
}

fn particle_scale_and_parent_at(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    ages: CurveAges,
    parent: EmitterBase,
) -> ([f32; 3], [[f32; 3]; 3]) {
    let (scale, basis) = if particle.is_billboard() {
        let local = particle_xyz_at(ctx, particle, ages, 0);
        let inherited = ctx.parent_components.at(ctx.age);
        (
            std::array::from_fn(|axis| local[axis] * inherited.scale[axis]),
            VFX_IDENTITY_BASIS,
        )
    } else {
        (
            particle_coordinate_scale_at(ctx, particle, ages),
            ctx.motion.drawing_parent_with_auxiliary(
                parent.linear,
                ctx.binder_base.auxiliary_matrix.basis,
            ),
        )
    };
    if matches!(particle.coord_compute_order, 2 | 3 | 5) {
        // Factor S*R as a left-hand scale and unit local scale. Never divide by
        // an axis: zero/mirrored scales and parent shear must survive GPU upload.
        (
            [1.0; 3],
            basis_mul(basis, rotation_scale_basis([0.0, 0.0, 0.0, 1.0], scale)),
        )
    } else {
        (scale, basis)
    }
}

#[derive(Clone, Copy)]
struct ParticleDrawTransform {
    position: [f32; 3],
    scale: [f32; 3],
    parent_basis: [[f32; 3]; 3],
    orientation: [f32; 4],
}

/// Final ordinary-particle transform shared by staged history updates and draw
/// submission. Powder and Windmill have a separate client transform path.
fn particle_draw_transform_at(
    ctx: &SpawnContext,
    item: &AvfxEmitterItem,
    particle: &AvfxParticle,
    ages: CurveAges,
) -> ParticleDrawTransform {
    let (parent, pos_drift) = influence_transform(item, ctx);
    let (scale, parent_basis) = particle_scale_and_parent_at(ctx, particle, ages, parent);
    ParticleDrawTransform {
        position: particle_position_at(ctx, particle, ages, parent.linear, pos_drift),
        scale,
        parent_basis,
        orientation: particle_orientation_at(ctx, particle, ages),
    }
}

/// Shared translation for quads, models and Powder spawners. Integrate the
/// instantaneous ARs multiplier without feeding the scaled delta back into velocity.
fn particle_position(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    age: f32,
    parent_basis: [[f32; 3]; 3],
    pos_drift: [f32; 3],
) -> [f32; 3] {
    particle_position_at(
        ctx,
        particle,
        CurveAges {
            local: age,
            total: age,
        },
        parent_basis,
        pos_drift,
    )
}

fn particle_position_at(
    ctx: &SpawnContext,
    particle: &AvfxParticle,
    ages: CurveAges,
    parent_basis: [[f32; 3]; 3],
    pos_drift: [f32; 3],
) -> [f32; 3] {
    if let Some(position) = ctx.collision_position {
        return position;
    }
    let local = particle_xyz_at(ctx, particle, ages, 2);
    let gravity = ctx.gravity_offset.unwrap_or_else(|| {
        integration::looped_curve_range(
            &particle.gravity,
            &particle.gravity_random,
            ctx.clock.motion_range(ctx.age),
            f64::from(ctx.clock.loop_start),
            f64::from(ctx.clock.loop_end),
            ctx.seed ^ 0x6A17,
        )
        .displacement as f32
    });
    let mut position = ctx
        .motion
        .position(ctx, particle, ages.local, local, parent_basis);
    for axis in 0..3 {
        position[axis] += pos_drift[axis];
    }
    position[1] += gravity;
    position
}

/// ItPr 的 PICd + ICbS/ICbR 解析出粒子的有效发射器变换分量
/// （VFXEditor `ParentInfluenceCoordOptions`；出生点和注入运动由
/// `InjectionMotion` 单独按 PICd 选择当前或出生矩阵）。
fn influence_transform(item: &AvfxEmitterItem, ctx: &SpawnContext) -> (EmitterBase, [f32; 3]) {
    let mut parent = match coordinate_mode(item.parent_influence_coord) {
        2 | 8 => ctx.parent_now(),
        3 => ctx.emitter.world(),
        // PICd=1 inherits scalar scale/Euler through ParentComponents, not a
        // composed emitter matrix. PICd=0 does not inherit drawing components.
        _ => EmitterBase::root([0.0; 3]),
    };
    if coordinate_mode(item.parent_influence_coord) == 1 && item.influence_coord_binder {
        // Client 0x1403d0c90 obtains the ancestor type=9 Binder matrix and
        // 0x14040d340 copies only its linear part, clearing translation.
        parent = ctx.binder_base;
        parent.position = [0.0; 3];
    }
    (parent, [0.0; 3])
}

fn basis_transform(basis: [[f32; 3]; 3], vector: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|row| {
        basis[0][row] * vector[0] + basis[1][row] * vector[1] + basis[2][row] * vector[2]
    })
}

fn basis_mul(left: [[f32; 3]; 3], right: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    right.map(|column| basis_transform(left, column))
}

fn rotation_scale_basis(rotation: [f32; 4], scale: [f32; 3]) -> [[f32; 3]; 3] {
    std::array::from_fn(|axis| {
        let mut column = [0.0; 3];
        column[axis] = scale[axis];
        quat_rotate(rotation, column)
    })
}

/// Client 0x14040c600, using column vectors and VFXEditor CCOT values.
fn coordinate_basis(order: i32, rotation: [f32; 4], scale: [f32; 3]) -> [[f32; 3]; 3] {
    if matches!(order, 2 | 3 | 5) {
        rotation_scale_basis(rotation, [1.0; 3])
            .map(|column| std::array::from_fn(|row| scale[row] * column[row]))
    } else {
        rotation_scale_basis(rotation, scale)
    }
}

fn coordinate_translation(
    order: i32,
    position: [f32; 3],
    rotation: [f32; 4],
    scale: [f32; 3],
) -> [f32; 3] {
    let scaled = |v: [f32; 3]| std::array::from_fn(|axis| scale[axis] * v[axis]);
    match order {
        1 => quat_rotate(rotation, scaled(position)),
        2 => scaled(position),
        3 => scaled(quat_rotate(rotation, position)),
        4 => quat_rotate(rotation, position),
        // Invalid values retain the preview's SRT fallback, not client semantics.
        _ => position,
    }
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// 欧拉角（弧度）→ 四元数（xyzw）。`order` 为 VFXEditor `RotationOrder`
/// （0 XYZ、1 YZX、2 ZXY、3 XZY、4 YXZ、5 ZYX），名称序即旋转施加顺序。
fn quat_from_euler(order: i32, angles: [f32; 3]) -> [f32; 4] {
    // ROT/RoOT reach the client matrix helper through byte fields. Unknown
    // orders return identity only when at least two axes are nonzero.
    let order = order as u8;
    if order > 5 && angles.iter().filter(|&&angle| angle != 0.0).count() > 1 {
        return [0.0, 0.0, 0.0, 1.0];
    }
    let [x, y, z] = angles;
    let qx = [(x * 0.5).sin(), 0.0, 0.0, (x * 0.5).cos()];
    let qy = [0.0, (y * 0.5).sin(), 0.0, (y * 0.5).cos()];
    let qz = [0.0, 0.0, (z * 0.5).sin(), (z * 0.5).cos()];
    // v' = R_first∘... 的相反：列序 XYZ 表示先绕 X，矩阵 M = Rz·Ry·Rx。
    match order {
        0 => quat_mul(qz, quat_mul(qy, qx)),
        1 => quat_mul(qx, quat_mul(qz, qy)),
        2 => quat_mul(qy, quat_mul(qx, qz)),
        3 => quat_mul(qy, quat_mul(qz, qx)),
        4 => quat_mul(qz, quat_mul(qx, qy)),
        _ => quat_mul(qx, quat_mul(qy, qz)),
    }
}

fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

fn quat_rotate(q: [f32; 4], v: [f32; 3]) -> [f32; 3] {
    let [x, y, z, w] = q;
    let t = [
        2.0 * (y * v[2] - z * v[1]),
        2.0 * (z * v[0] - x * v[2]),
        2.0 * (x * v[1] - y * v[0]),
    ];
    [
        v[0] + w * t[0] + y * t[2] - z * t[1],
        v[1] + w * t[1] + z * t[0] - x * t[2],
        v[2] + w * t[2] + x * t[1] - y * t[0],
    ]
}

/// 确定性随机（splitmix64）：同种子序列恒同输出。
#[derive(Debug, Clone)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// 四个索引混合成种子（黄金比例常数旋转混合，避免结构性零）。
    fn seeded(a: u64, b: u64, c: u64, d: u64) -> Self {
        let mut state = a.wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ b.rotate_left(17)
            ^ c.rotate_left(33)
            ^ d.rotate_left(49);
        if state == 0 {
            state = 0x9E37_79B9_7F4A_7C15;
        }
        Self { state }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// [0, 1) 均匀。
    fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1_u64 << 24) as f32
    }
}

#[cfg(test)]
#[path = "sim_tests.rs"]
mod tests;
