#import "./_components/pele/lib.not" as pele;

# 模型加载链路：从物品到画面

在 icexiv-db 打开一个物品时，浏览器先拿到它的**预览配方**，例如装备槽与模型编号。选择单件、试穿或骑乘后，渲染器才按这个场景查找模型、材质、骨架和特效。下图对应 2026-12-03 的本地工作树，icexiv-db 为 `6e3084a`，renderer 为 `6f25c12`。

## 从游戏数据到网页可取的文件

#pele.diagram(r#"""
flowchart TB
    csv["游戏数据表：Item、ItemAction、ModelChara 等"] --> items["icexiv-db 生成 data/items.json，记录每件物品的预览配方"]
    items --> page["物品页内嵌 previewSpec"]
    items --> crawl["db-assets 按配方和共享资源查找依赖"]
    sq["本机游戏 SqPack"] --> crawl
    crawl --> index["game-assets：逻辑路径索引和按 SHA-256 存储的文件"]
    old["已有 VFS 索引"] --> index
    page --> build["浏览器按当前模式构建 PreviewScene"]
    index --> source["浏览器的 VFS 读取接口"]
    source -->|"角色预设、坐骑或动作元数据、挂点等"| build
    build --> sdk["viewport.loadScene"]
    source -->|"按需提供资源字节"| sdk
"""#)

**物品配方。** 武器和防具取 `ModelMain`、`ModelSub` 与槽位。坐骑、宠物和时尚配饰经 `ItemAction` 查到 `ModelChara`，鸟甲查 `BuddyEquip`，眼镜用 `AdditionalData` 查 `Glasses`。家具由物品反查室内或庭具模型键，外观解锁取发型或面妆编号，情感动作取 `Emote` 和时间轴。网页构建时再补进物品 ID 和染色通道数。[配方规则](https://github.com/icexiv/icexiv-db/blob/6e3084ad45045696ea7ea7b70162a8ea3ebf3740/scripts/db_data/routes.py#L169) · [页面配方](https://github.com/icexiv/icexiv-db/blob/6e3084ad45045696ea7ea7b70162a8ea3ebf3740/scripts/prepare.py#L477)

**资源发布。** `db-assets` 从游戏包提取文件，按自己的规则展开 IMC、SGB、MDL、MTRL 和 AVFX 引用，把找到的路径合并进已有索引。索引叶子将游戏逻辑路径映射到 SHA-256，blob 保存供网页读取的字节。部分内容经过发布转换，例如 SHPK 会保留材质所用的元数据。当前索引还包含 `_actors.json`、`_mounts/{itemId}.json`、`_actions/{itemId}.json` 等预览元数据。网页通过站点配置的根哈希或 manifest 进入这棵索引。[发布入口与合并](https://github.com/icexiv/icexiv-db/blob/6e3084ad45045696ea7ea7b70162a8ea3ebf3740/tools/db-assets/src/vfs.rs#L87) · [依赖展开](https://github.com/icexiv/icexiv-db/blob/6e3084ad45045696ea7ea7b70162a8ea3ebf3740/tools/db-assets/src/vfs.rs#L510) · [浏览器 VFS](https://github.com/icexiv/icexiv-db/blob/6e3084ad45045696ea7ea7b70162a8ea3ebf3740/static/vfs-source.js#L69)

**场景入口。** 同一物品可以请求不同的资源。单件武器一般是一个武器实体，染色时走带染色参数的物件加载器。试穿防具会合入角色的装备槽，手持武器则保留独立实体并挂到角色骨骼上。坐骑可额外挂骑手，情感动作把动作程序绑定到角色。部分元数据或挂点查询发生在调用 `loadScene` 之前。[网页场景构建](https://github.com/icexiv/icexiv-db/blob/6e3084ad45045696ea7ea7b70162a8ea3ebf3740/static/preview-scene-builder.js#L140) · [挂载与变体](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/web/scene-graph.js#L50)

## 从打开预览到第一帧

#pele.diagram(r#"""
flowchart TB
    scene["主线程：编译选中的实体、挂点和动作"] --> prepare["为实体或动作准备一组资源"]
    prepare -->|"有显式必需文件时先读"| read["主线程：查 VFS 索引"]
    prepare -->|"探测模型等其余依赖"| probe["Worker / WASM：用 Rust 加载器探测依赖"]
    probe -->|"发现待确认的路径"| read
    read -->|"有 SHA"| blob["读取并校验 blob，或复用缓存字节"]
    blob --> probe
    read -->|"无条目"| miss["调试面板：探测缺失"]
    miss -->|"候选缺失，交回加载器"| probe
    miss -->|"显式必需文件缺失"| fail["本次场景加载失败"]
    probe -->|"无法装配，加载器报错"| fail
    probe -->|"加载器成功且没有新请求"| ready["这组资源的完整字节"]
    prepare -->|"命中整组缓存"| ready
    ready --> commit["Worker：装配新增或变化的实体，绑定骨骼、材质与效果"]
    commit --> gpu["创建或复用 GPU 实例，上传顶点、索引、纹理与骨骼缓冲"]
    gpu --> frame["每帧推进姿势与特效，合并绘制批次"]
    frame --> canvas["WebGPU 提交到 OffscreenCanvas，网页显示"]
"""#)

主线程先读计划中显式必需的文件，再把本轮结果发给 Worker。如果 Rust 还要查别的路径，就继续下一轮。单个模型的 `root` 是资源分组和诊断归属，实际读取哪些文件取决于加载器。图中的候选缺失可能触发下一条路径、默认材质、跳过某个效果，或最终让加载器报错。已在索引中命中但下载失败或完整性校验失败，走读取错误分支。宿主直接调用 `exists` 查不到路径时也能留下“探测缺失”。[读文件与重试](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/web/icexiv-viewport.js#L99) · [探测器](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/web_dependencies.rs#L62) · [调试面板的记录规则](https://github.com/icexiv/icexiv-db/blob/6e3084ad45045696ea7ea7b70162a8ea3ebf3740/static/preview-debug.js#L262)

探测和绘制共用一个 Worker。探测时，已取回且有足够头部数据的 TEX / ATEX 用 1×1 纹理代替，以节省重复解码。正式装配才用整组真实字节创建资源。切换物品状态时，先为新场景备齐文件，再按实体 ID、资源与动作签名决定复用、移除、重新挂载或重建。主线程负责相机和帧调度，Worker 在每帧获取 WebGPU 表面、绘制并呈现。[纹理占位](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/web/effect-worker.js#L167) · [准备和提交](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/web/icexiv-viewport.js#L775) · [帧呈现](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/web.rs#L1232)

## 在哪里决定画面内容

#pele.diagram(r#"""
flowchart TB
    web["网页：已取回的文件字节"] -->|"MemoryResource"| load["Rust 模型与场景加载器"]
    native["本机：游戏安装目录"] -->|"SqPackResource 直接读包"| load
    load --> model["模型分支：按部件与变体选择 MDL"]
    load --> rig["骨骼与动画分支：SKLB、PAP"]
    load --> effect["效果分支：常驻挂载或动作事件 → AVFX 与效果资源"]
    model --> mesh["网格、索引、骨骼权重、挂点"]
    model --> material["材质引用 → 候选 MTRL → 纹理、色表与着色参数"]
    mesh --> instance["GPU 模型实例"]
    material --> instance
    rig --> pose["逐帧求姿势与挂点"]
    pose --> instance
    pose --> effect
    instance --> output["合并模型与特效批次，绘制到目标表面"]
    effect --> output
"""#)

| 场景用到的输入 | 加载和计算 | 可以在画面里检查什么 |
| --- | --- | --- |
| 模型编号、槽位、种族、IMC、MDL | 选择部件与变体，读取网格、索引、材质引用和挂点。家具先从 SGB 展开模型及其变换 | 几何、部件可见性、家具部件的位置 |
| MTRL、TEX、SHPK、染色用的 STM | 在候选路径中解析材质，按采样器角色绑定纹理，结合色表、着色参数与染色模板生成材质输入 | 贴图、颜色、透明度、染色。模型可以在某个槽采用回退材质时继续出图 |
| 角色外观与装备、SKLB、PAP | 组装角色和装备，按骨架采样动作，求蒙皮矩阵和子实体挂点 | 试穿部件、姿态、武器握点、坐骑与骑手是否同步 |
| 物品常驻 AVFX，或动作程序中的效果与道具事件 | 常驻效果随宿主装配，动作效果由时间轴触发。逐帧计算粒子、宿主表面效果和绘制批次 | 主体已出现时，可单独检查效果是否触发、位置、时序以及对像素的贡献 |

格式读取多处使用 `icexiv-data`，例如 MDL、MTRL、TEX 和 SKLB。如何选择路径、如何将格式字段转成网格和材质、如何在场景中播放由 renderer 负责，AVFX 的解析与模拟在 renderer 工作区的 `icexiv-avfx`。GPU 端创建模型实例，按当前帧的模型和效果批次绘制。各格式和效果的验证进度见[渲染覆盖清单](render-inventory.md)。[模型与材质装配](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/loaders/game_data.rs#L2691) · [武器常驻效果](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/prop.rs#L15) · [GPU 模型实例](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/render/model/context.rs#L2099) · [场景绘制](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/scene/mod.rs#L738)

**本机直接读游戏包。** Native 的 `SqPackResource` 可以按逻辑路径直接读本地游戏目录，传给 Rust 模型加载器。它绕过网页配方、发布索引和浏览器探测循环。因此定位某个文件时，应记下游戏版本和 VFS 根，分别检查“原包存在”和“当前网页能取到”。[本地资源入口](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/storage/resource.rs#L230) · [从游戏目录加载武器](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/src/assets/loaders/game_data.rs#L678)

## 2026-12-03 的装配实测

此次检查使用 DB 配方版本 1，网页资产的 manifest 标记为 `2026.11.03.0000.0000`，VFS 根为 `50fa292a47861bfdd6b822b6318da69f44563cfec4f61ee5830df47fa01dc9ae`。本机安装包版本为 `2026.11.25.0000.0000`。多目标配方的最新场景计数见[物品页的入口](assembele/details.md#物品页的入口)。

| 实际检查 | 观测 | 覆盖到的步骤 |
| --- | --- | --- |
| 扫描本地 `data/items.json` 及 VFS 根下的索引叶子 | 51,228 件物品中，33,259 件有预览配方，分属 12 种；索引收录 159,394 条逻辑路径 | 配方和资源索引的规模 |
| #100 过期青铜步兵剑，单件模式 | 用站点的场景构建器得到 `w0201b0001.mdl`，通过 VFS 实读 29,676 字节 | 从具体物品到模型字节 |
| 168 件情感动作物品的配方与动作元数据逐项比对 | 159 件有对应元数据，9 件缺失。例如 #13004 演技教材·胜利欢呼的 `_actions/13004.json` 返回 `NotFoundError`，宿主在构建动作场景前抛出“动作资源尚未收录”并结束预览 | 确认具体断点在站点元数据层 |
| #45048 鲨滩之幻梦，打开单件预览后切换副件 | 副件这组依赖探测了 9 轮。面板记录 11 项已加载、4 项探测缺失、0 项读取失败。4 个落空的候选都在 `w0387` 的材质目录，实际读到的模型为 `w0387b0001.mdl`，材质为主件目录 `w0337/obj/body/b0001/material/v0001/mt_w0337b0001_a.mtrl` | 本地物品页 → VFS → Worker → WebGPU 截图，能看到蓝色外壳和红色内侧 |
| #51778 群星手锯，单件主件 | 面板记录 24 项已加载、5 项探测缺失、0 项读取失败。其中 3 个特效候选 `vw4.avfx`、`vw04.avfx`、`vw004.avfx` 落空，`vw0004.avfx` 实际读到。另 2 项是材质变体候选，最终读到 `v0001` 的材质 | Chromium 的 SwiftShader WebGPU，同一机位、656 × 473。开启常驻特效并推进 48 帧，画面出现发光六边环，与关闭图有 11,551 个像素的 RGB 值不同。[关闭截图](model-loading-51778-off.png) · [开启截图](model-loading-51778-on.png) |

![物品 45048 在本地网页上的副件截图，蓝色外壳与红色内侧可见](model-loading-45048.png)

复核副件时，在物品 #45048 的网页打开模型，选择“副件”，在调试面板同时查看已加载和探测缺失的 `.mtrl` 路径。上图来自该场景的 WebGPU 输出。像素还原度仍需同视角的游戏画面对照。

记录一个渲染问题时，把物品 ID、模式、VFS 根、请求的候选、最终采用的资源和对应帧放在一起。面板里的“探测缺失”能给出查过的路径；要判断画面为何异常，还要知道那一项资源最后是命中、回退还是跳过，以及哪部分像素受到了影响。
