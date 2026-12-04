# 渲染覆盖清单

这份清单面向“给定一个游戏资源或场景，预览能还原哪些部分”。基线为 2026-12-03 的 renderer `6f25c12`，常规构建锁定 icexiv-data `eeffb96`。本地 data 工作区的改动应在联调报告中单独注明。范围覆盖仓库面向装备、角色、家具、动作和特效的原生与 WebGPU 入口，以及这些入口用到的场景资源；完整游戏地图和天气的绘制范围单列。[依赖修订](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/Cargo.toml) · [公开场景类型](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/web/icexiv-viewport.d.ts)

**读表方式。** “解析”指具体字段能从文件读出。“计算”指该字段参与了运行时状态、几何、姿势或材质参数计算。“绘制”要求能追到对应 GPU 通道。“验证”需注明依据，例如受控计算与客户端函数一致、GPU 开关对照、或相同输入下的游戏参考画面。只读到原始块、回退到默认材质、已具备绘制路径、在特定场景得到相同像素，各自能回答不同的问题。表中的“待核”保留待查问题；“缺输入”应同时记录需要的宿主值。

## 模型、角色与动作

| 范围及输入 | 当前路径 | 已知缺口或验证边界 | 证据入口 |
| --- | --- | --- | --- |
| SqPack、资源名、模型变体 | 原生从游戏安装读逻辑资源。Web 由宿主提供资源读取接口；场景可探测所需文件。IMC 参与部件显隐与材质变体选择 | 应分别记录不存在的资源、宿主未提供的资源、材质路径回退、缺失的部件。一个成功加载的主模型还可能缺依赖 | [资源读取](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/storage/resource.rs) · [Web 依赖探测](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/web_dependencies.rs) · [材质路径约定](integration.md) |
| MDL 几何、子网格、顶点、形状 | 模型路径读取 LOD 0 的网格类别、几何、子网格、属性和可用形状数据。装备和武器可按 IMC 掩码选择可见子网格 | LOD 切换没有该路径的实现。权重或骨索引遇到未支持的顶点编码会报错。原始 MDL 读取、可见子网格、蒙皮后三者需分别验证 | [LOD 0 几何读取](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/formats/mdl/geometry.rs) · [子网格显隐案例](render-support.md) |
| MTRL、SHPK 名称和材质参数 | 材质准备代码识别 16 个具名 shader 族和 Unknown，并生成各材质的 `unsupported_inputs`、运行时输入需求和回退信息 | Skin、Stockings、Glass、Reflection 等族仍有不完整逻辑。背景材质可取 detail 层，但最终颜色与法线混合仍缺可信依据。可按材质名定位状态 | [材质族与逐材质诊断](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/model.rs) · [GPU 材质绑定](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/material/bind_groups.rs) |
| TEX、ATEX、颜色表、染色 | 有 GPU 压缩纹理、CPU 解码、选层 HDR 解码以及 STM 到颜色表的应用路径。修订 `bbc36d9` 更新了 Dawntrail 染色表中的 Legacy STM 回退 | 查询需保留格式、颜色空间、层、mip、采样器及后端。只核对基础 mip 的颜色，无法验证数组层、HDR 或缩小采样。部分实例色和动态发光倍率由宿主提供 | [TEX 解码](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/formats/tex.rs) · [AVFX 纹理读取](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/tex.rs) · [STM 应用](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/formats/stm.rs) · [宿主材质参数](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/options.rs) |
| 角色、装备、持械、坐骑／宠物、陆行鸟 | 场景从角色或物件配方组装网格、装备、挂点和材质。武器支持主副手；怪物与亚人有独立 ModelChara 和材质路径解析 | 身体与头部、装备槽、种族、材质变体、主副手和可见性需按组合核对。目录生成会计数 `skipped_unsupported_models`，应保留这些条目 | [角色装配](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/chara/assemble.rs) · [ModelChara 与跳过计数](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/chara/models.rs) · [副手](offhand.md) |
| 家具、场景实体、模型挂载 | 家具走自己的资源加载路径。场景可装配多个实体，以骨骼、矩阵和时间窗驱动附着物，支持独立姿势和持械驱动 | 单件家具可见与整张地图可见需要不同资源。挂点矩阵、骨骼名、附着层级和姿势来自宿主场景，错误绑定可产生可见但位置错误的模型 | [家具资源](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/furniture.rs) · [场景装配契约](preview-scene.md) · [道具挂载](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/prop.rs) |
| SKLB、PAP、Havok、骨姿势与蒙皮 | 支持从给定 SKLB 和 PAP 记录取样骨姿势、角色局部动画、跳帧以及驱动挂点。已有真实骨架和动作的取样对照 | 记录名、骨架名、变换轨道映射和 blend hint 均有约束。应保留不匹配、未支持或跳过的记录，以及最终动作选择 | [PAP 姿势求值](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/animation.rs) · [局部动画](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/actor/partial.rs) · [实资源对照](motion.md) |
| 动作 TMB／TMLB、过场 CUTB、外部演员 | C012 可随动作创建特效，C010 可选择 PAP。CUTB 中的 C049 有专用解析和宿主入口；已有多个真实演员、装备和材质的 GPU 对照 | 命令号、条件轨道、施术者、命令可选的第二目标、起止帧和演员模型均需要记录。完整过场编排、导演输入和未验证演员组合仍待核 | [动作输入与复现](action.md) · [轨道条件](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/timeline/condition.rs) · [C049 入口](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/cutscene.rs) · [过场实测](avfx-capabilities.md) |

## 按文件格式定位

| 要查的输入 | 从哪一层查起 | 已有边界 |
| --- | --- | --- |
| SqPack index/index2、DAT、EXH/EXD | 资源定位、读取结果、sheet 版本和行 | 路径哈希只能核对一个已知名字。角色、装备、动作等逻辑引用还需要从上层记录解析。 |
| MDL、MTRL、SHPK、TEX/ATEX、STM | 顶点声明和 LOD、材质族与采样器、解码格式和 mip、染色数据 | 例：历史数据层审计找到 273 个 type-4 volume 条目，完整重建存在缺字节，但 273 个 base mip 均有可独立消费的像素。逐 mip 结论应保留。 |
| IMC、EQP、EQDP、CMP、PBD | 部件/种族变体、显隐、体型、骨骼变形 | 解析掩码或骨矩阵后还需核对它作用的部件、子网格和角色组合。 |
| SKLB、PAP、内嵌 Havok、TMB/TMLB、CUTB | 容器版本、骨架和动画绑定、命令号、演员 | 数据层已有 SKLB V1301。PAP 版本和轨道绑定另行判定。C049 的演员与第二目标有独立的命令级证据。 |
| SGB、LVB、ENVB、AMB、布局和碰撞资源 | 实例类型、引用闭包、环境参数、碰撞几何 | 家具组、区域静态碰撞及环境文件各有独立的消费路径。地图可见几何、天气及完整场景像素仍待核。 |
| AVFX、内嵌模型和曲线 | 先看下方逐文件记录，再查节点、判别值、字段与使用位置 | 数据层可保留未知块，renderer 也会自行解释部分字段。需要把两个仓库的结论分开。 |

数据仓库的格式矩阵列有各格式的验证样本、已知变体及其边界。表中的历史见证保留其原始样本范围。本页的 AVFX 全量扫描不会重新验证所有 MDL、TEX、SHPK 或动画文件。[数据层格式矩阵与解码见证](https://github.com/icexiv/icexiv-data/blob/eeffb96caf45b95200a62b95ad7bf3951be48d5b/docs/requirements-coverage.md)

## 场景与 GPU 通道

| 范围及输入 | 当前路径 | 已知缺口或验证边界 | 证据入口 |
| --- | --- | --- | --- |
| 地图布局、场景碰撞、地面 | TerritoryType 到 LVB 及布局资源可用于组装静态碰撞三角形，并驱动地面射线查询。另有家具碰撞和显式地面输入 | 完整地图可见几何、区域动态对象、天空、天气和昼夜环境没有在该入口获得整场景验收。查某个地域时应区分碰撞查询与地图像素 | [Territory 加载与射线查询](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/territory.rs) · [家具碰撞](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/furniture/collision.rs) · [动作地面查询](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/timeline/ground.rs) |
| 模型光照、遮挡、反射、透明与深度 | 主视图有材质绘制、深度以及后续透明粒子通道，提供可选反射输入。点光有面向场景模型的阴影绘制路径 | 预览光源及部分环境输入由宿主设置；VFX 场景点光参数可容纳两盏。需按角色／地图遮挡物、材质族、接收面和光源种类核对 | [场景绘制顺序](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/context.rs) · [点光阴影](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/point_shadow.rs) · [光源输入](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/options.rs) |
| 贴花、GBuffer、水面 | 有普通、延迟材质贴花以及静态水接收面深度路径。材质族、接收掩码及 MSAA 会改变绘制分支 | 客户端动态水面及折射仍缺验证；部分贴花掩码的实际视图和接收材质尚未定位。应记录目标分类和采样源 | [延迟贴花](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/deferred_decal.rs) · [水接收面](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/water_decal.rs) · [贴花逐项证据](avfx-capabilities.md) |
| 场景拷贝、屏幕特效、HDR 与合成 | 有深度快照、场景颜色拷贝、遮罩、bloom 和最终合成。特效可驱动震屏、定向／径向等模糊及色差 | 屏幕拷贝的时刻、宿主反射与肖像纹理、半分辨率掩码、MSAA、色调和透明背景会改变结果；应记录实际使用的输出通道和对照帧 | [场景通道](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/context.rs) · [后处理](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/postprocess.rs) · [合成着色器](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/shaders/postprocess.wesl) |
| Native、WebGPU、预览环境与截图 | Native 有检查器和离屏像素回读。Web 场景可加载实体和动作。`6f25c12` 接入相机 roll、场景光照、背景色及 alpha，并更新截图接口 | 当前 SDK 已有这些控件。要证明某个效果在不同浏览器、设备、MSAA 和透明背景下表现一致，仍需为相应组合留实测 | [Web 接口](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/web/icexiv-viewport.d.ts) · [场景输入与校验](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/mod.rs) · [Web 绑定](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/web.rs) · [原生截图验证](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/test_support.rs) |

## AVFX 解析、运行与绘制

下表按文件中的构件拆分。同一份 AVFX 可以同时引用多个粒子、发射器、材质和宿主输入。一个分支未出生，或者触发较早的回退，其他分支应保留“本窗口未观测”的状态。

| 构件 | 当前路径 | 应单独登记的缺口或条件 | 证据入口 |
| --- | --- | --- | --- |
| 文档、调度器、时间线、触发和曲线 | 读取并运行调度项、时间线、已知 Clip、循环、生命周期、淡入淡出和多种标量／向量曲线，可重放随机状态 | 逐 Clip 类型、条件、求值阶段、随机模式和字段值登记。固定起始种子和有限时间窗可能不会进入某个分支 | [AVFX 类型与解析](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/parser.rs) · [调度与运行时](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/playback.rs) · [曲线及实例单测](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/trace.rs) |
| Binder、挂点和外部输入 | 可处理角色、目标、端点、相机、部分移动／弹簧、地面和碰撞查询。绑定器分支可产生不同出生姿势 | 宿主缺挂点、模型、相机或地面输入，应记录具体字段与实例。部分 Binder 运动及配置组合仍有显式回退 | [Binder](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/binder.rs) · [地面与 Binder 实测](avfx-capabilities.md) |
| 发射器与出生 | 已识别 Point、Cone、ConeModel、SphereModel、CylinderModel、Model。形状、速度、父子继承和模型顶点取样有独立实现 | 按发射类型、生成方法、索引、随机输入和父级组合核对。解析器保留未知类型值；相同形状名下可有不同计算路径 | [类型枚举](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/parser.rs) · [出生形状](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/emitter_shape.rs) · [继承](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/inheritance.rs) |
| 面片和网格粒子 | Quad、Windmill、Disc、Polygon 以及 Model、LightModel 有对应几何或网格提交路径；嵌入模型可带变形与纹理 | 应记录变形、面向、深度、顶点色和材质分支。几何位置与构造顺序正确以后，颜色、混合及遮挡仍可能有差异 | [几何提交](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim.rs) · [GPU 粒子与网格](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/vfx.rs) · [绘制着色器](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/shaders/vfx.wesl) |
| Smpl、Powder、Line、Laser、Polyline | 支持槽位更新、部分模型发射、线段、激光及轨迹。已有原始槽循环和不同输入下的几何／GPU 对照 | Smpl 可依赖分配前保留的槽位位置／法线，Polyline 可依赖武器端点和既往帧。缺失输入、零寿命、重生和重复采样需分别记录 | [Powder 槽位](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/powder.rs) · [Polyline](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/polyline.rs) · [原档覆盖与边界](avfx-capabilities.md) |
| Decal、DecalRing、ModelSkin、Dissolve | 可将贴花投影到接收面，并将 Aura、溶解注册到宿主材质；已有真实角色与材质的最终画面对照 | 按宿主槽、材质族、掩码、兼容表面与实际注册时刻登记。单独播放时缺角色表面，同一动作接回原角色后可能成功 | [贴花](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/decal.rs) · [表面查询](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/model_skin_target.rs) · [Dissolve 绘制](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/vfx_attachments/dissolve.rs) |
| Parameter、Reserve0、未知粒子 | Parameter 可供发射项参数链接使用；解析器明确区分 Reserve0 和 Unknown 原始值 | 无独立图元的构件需要按其对其他实例的影响验证。未知值或保留类型需要先确认客户端用途，不能从空画面推断结论 | [粒子定义](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/parser.rs) · [参数链接](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/parameter_link.rs) |
| Effector、纹理源和绘制状态 | 已实现场景点光、方向光、相机震动和多种屏幕效应；粒子依赖纹理、场景拷贝、颜色、深度、混合及绘制顺序 | 按效应类型、场景作用对象、所需纹理和视图阶段核对。能生成参数包、能影响模型和能影响其他粒子是不同观测结果 | [Effector 类型](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/effector.rs) · [场景效果](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/scene_effects.rs) · [绘制顺序](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/draw_order.rs) |

## 按特效查询

在 renderer 仓库根目录运行下列命令。首次扫描使用当前工作树的 Rust 播放器和 Cargo.lock 中的 data 依赖。默认数据库为本地的 `target/avfx-audit.sqlite`，记录游戏版本、渲染器修订、审计源码指纹和每份资源的 SHA-256。查询只读数据库，无需重新扫描。

```sh
nix develop -c python tools/audit_avfx.py scan ~/LinuxGames/ffxiv/game/sqpack
python tools/audit_avfx.py summary
python tools/audit_avfx.py lookup vfx/common/eff/m0741_stlp_dance_c0r1.avfx
python tools/audit_avfx.py find fallback --contains ModelSkin --files --limit 10
python tools/audit_avfx.py find data_view_gap --contains CoEB --files --limit 10
python tools/audit_avfx.py find particle --contains Polyline --files --limit 10
```

`lookup` 也接受 16 位十六进制 SqPack 路径哈希，返回所有匹配的包位置、文件摘要、按定义顺序排列的类型、解析警告、首个播放回退及触发前已完成的采样。索引中普遍只有哈希，不能从中恢复全部游戏路径。`find` 默认按出现该值的文件数排序，加 `--files` 可列原始条目。换游戏目录或依赖后重新扫描；通过全局参数 `--db 路径` 可保存多份版本记录。

| 查询项 | 实际证据 | 如何处理 |
| --- | --- | --- |
| `parse_error`、`data_view_error` | renderer 解析失败，或锁定版 data 对文件／节点 Data 的读取失败 | 用资源哈希和字段位置定位对应读取器。两个结果独立记录。 |
| `unknown_root`、`data_view_gap` | renderer 未消费的根标签，或 data 的未知节点 Data 变体／直接参数 | 查 renderer 是否另有实现。例如 Polyline 的 CoEB、CoEC、CoEE 在 data 中可列为未知，但 renderer 已读入，并计算首、中、尾的边缘颜色。[解析](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/parser.rs) · [轨迹颜色计算](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/polyline.rs) |
| `renderer_warning` | renderer 对文件声明生成的静态警告 | 查具体运行入口是否已消费该功能或过滤了历史警告。警告数不能直接充当剩余功能数。 |
| `fallback` | 固定场景分步播放器首个回退原因；探针在该处停止 | 若缺宿主值，先找真实动作／演员或实际槽位来源。后续分支没有经过此次验证，连续预览另有自己的行为。 |
| `audit_error` | 探针未能完成测量 | 先修正测量或重现异常，保留为未验证。 |
| `quads`、`meshes`、`nonfinite_packets` | 一秒内 CPU 提交数，以及粒子位置／大小／颜色、网格位置中的非有限值 | 无独立几何的 Aura、Dissolve、灯光和后处理应检查其专用输出来验证。像素结果需要加载原材质，在实际 GPU 通道核对。 |

### 当前安装的全量基线

2026-12-03 重扫 Win32 `2026.11.25.0000.0000` 的 59 张主索引。1,803,008 个物理位置中有 1,208,039 个标准资源，通过实际内容发现 57,743 份 AVFX，共 4,228,525,072 字节。本次安装没有重复地址或主索引 synonym。固定输入包含同位置的施术者和目标、两端 0–100 号单位挂点、包围盒、相机和无命中地面查询；每个文件重置随机种子。探针初次输入为零，再推进 30 次，统计成功完成的采样。

| 可复查的问题 | 文件数 | 此次观察 |
| --- | ---: | --- |
| renderer 能读入几份 | 57,743 | 全部读入，根级未识别标签 0 个。 |
| 锁定版 icexiv-data 在何处读失败 | 4 | 全部报 `invalid AVFX: model stream sizes`。四份的 `VNum` 项数与 `VEmt` 顶点数不等，renderer 均完成了 31 次采样。 |
| 数据层直接 Data 变体或参数出现 Unknown | 3,833 | Polyline 的 `CoEB`、`CoEC`、`CoEE` 各见于 3,823、3,681、3,823 份；另有 10 份 Polygon 的 Data 变体未被锁定版识别。单文件可出现多个字段。 |
| 固定宿主跑完一秒 | 57,132 | 其中 53,670 份提交过 Quad 或 Mesh，审计字段中的非有限提交为零。 |
| 固定宿主首先在哪一步回退 | 611 | 410 份首先需要 ModelSkin 表面、137 份需要 Dissolve 表面、41 份需要 Smpl 槽位位置、23 份需要槽位法线。 |
| 出现 renderer 静态警告 | 55,707 | 查询可返回每个警告对应的文件。这个计数与上一行回答的问题不同。 |

在该版本的资源中观察到 6 种发射器、15 种粒子、5 种 Binder 和 8 种 Effector。解析器中具名的第 16 种粒子 Reserve0 在这次扫描中没有出现。Binder 与 Effector 的查询保留文件内的整数，可用下表解读。

| 判别字段 | 本次观察到的取值 |
| --- | --- |
| `BnVr` | 0 Point，1 Linear，2 Spline，3 Camera，4 LinearAdjust |
| `EfVT` | 0 点光，1 方向光，3 色差，4 高斯模糊，5 方向模糊，6 可变相机震动，7 径向模糊，9 相机震动 |

以下两份原档可直接复现上述差异。

- `python tools/audit_avfx.py lookup bda0ff581b4651a2`。Modl[0] 有 8 项 `VNum` 和 127 个 `VEmt` 顶点。锁定版数据读取器要求两者相等，renderer 在相同文件上提交 240 个 Quad、364 个 Mesh。还需对照客户端查清这个索引表在该资源中的含义。
- `python tools/audit_avfx.py lookup vfx/monster/m0101/eff/m0101sp02c0f.avfx`。这个特效有 24 条静态警告，data 视图列出三个未知的 Polyline 参数，renderer 在固定输入下完成 31 次采样，提交 2,522 个 Quad、24 个 Mesh。普通 C012 动作的独立 GPU 对照使用实际演员和命令时长，该例测得 263 个像素变化。[原动作场景的 GPU 对照](avfx-capabilities.md)

此表使用 Cargo 锁定的依赖；相邻 icexiv-data 工作区已增加 Polygon 变体及 `Cnt/CntR` 的处理。用相邻工作区的读取器重测这 10 份原档，全部识别为 ParticlePolygon。上表所列的 4 份模型流错误在相邻工作区也能独立复现。

### 下一步怎样选

每个候选缺口记录资源标识、节点／字段、卡住的层、宿主与时间条件、当前表现，以及什么结果能判定已修复。例如“这份角色溶解在第几帧请求哪个角色的何种模型表面”可用真实 C012 场景验证；“volume 的指定 mip 能否还原缺失切片”需要资源字节或客户端上传证据。先复现其中一项，再实施修复，并把成功条件变成可重跑的查询或对照。无法分类的字段或缺游戏参考的画面继续列为待核。

当前自动索引的粒度到文件、类型、根块和直接 Data 参数。要定位静默跳过的任意深层标签、已读但未参与计算的每个字段、同一文件首个回退之后的缺口，以及最终像素差异，还需逐路径的字段消费记录、多场景驱动和对应的游戏参考。这些是这份清单自身尚缺的测量能力。
