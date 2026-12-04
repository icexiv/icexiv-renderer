#import "../_components/pele/lib.not" as pele;

# Renderer 技术债审计与冻结前重构方案

- **日期**：2026-12-04
- **审计对象**：当前 `icexiv-renderer` 工作区
- **上游基线**：`xiv-companion-render@1a7950ac5425c5096d3eda655184ae6a85fe8b43`
- **目的**：在冻结新功能前，记录架构演进、技术债来源、影响范围和可执行的清洗顺序

## 结论先行

当前项目的主要问题不是某个渲染算法，而是**职责边界没有随功能扩张同步收敛**。

更准确地说，项目在十天内从“装备预览器”演进成“统一 FFXIV 场景渲染器”，但每次扩展都采用向现有对象和入口叠加的方式，最终形成三个并行的世界表示：

1. `EffectPlayer` 顶层的旧实体字段；
2. `entities::Instances` 的新场景图；
3. Web 侧的 `compileScene()`、`#instances` 和 `#programs`。

因此，后续功能开发会持续付出三类成本：

- **状态成本**：修改一个时钟、实体或 VFX 生命周期，需要同时核对多套路径。
- **兼容成本**：旧 Native/Web API 无法安全删除，新 API 又必须绕过旧状态。
- **认知成本**：新宿主无法从公共接口看出一条唯一、可解释的渲染链路。

冻结功能后，清洗优先级应是：

> **先统一场景图和时钟，再统一资源加载，最后拆 GPU 与 AVFX 内部。不要重写算法，也不要一开始就拆 crate。**

## 审计范围与方法

本次审计覆盖：

- Git 提交史与字段级 `git blame`；
- 本地 `xiv-companion` 上游源码和导入基线；
- `assets`、`render`、`scene`、`crates/avfx`、`web`、`inspector`；
- Native 与 WASM 公共接口；
- Notist 文档、示例和发布流程；
- `cargo check`、`cargo test`、`cargo clippy` 验证结果。

报告区分三类内容：

- **真实技术债**：已经导致重复状态、重复逻辑或迁移遗留。
- **合理复杂度**：FFXIV 渲染本身需要的状态机，不应为了“简化”而删除。
- **工程治理问题**：文档、构建、测试和上游同步机制不完整。

## 一、它是怎么演化成今天这样的

### 1.1 上游渲染核心

#pele.diagram(r#"""
flowchart LR
    weapon["武器快照 renderer"] --> generic["通用 ModelRenderer"]
    generic --> prepared["PreparedModel / Material 决策层"]
    prepared --> context["ModelRenderContext + ModelInstance"]
    context --> scene["多实例场景与逐件着装"]
    scene --> vfx["武器 VFX 管线"]
    vfx --> base["导入基线 1a7950a"]
"""#)

上游 `xiv-companion-render` 的关键阶段：

| 阶段 | 提交 | 结果 |
| --- | --- | --- |
| 武器渲染提取 | `68eef58`、`ee12b34` | 从快照脚本中提取 renderer |
| 通用化 | `dea3782` | 引入 `ModelRenderer` 和 `ModelData` |
| 材质决策层 | 2026-07 系列提交 | 建立 `PreparedMaterial`、纹理角色、UV、透明/玻璃/描边策略 |
| 上下文拆分 | `8b05941` | 拆出持久 `ModelRenderContext` 与 `ModelInstance` |
| 多实例场景 | `3a76f44` | 支持跨实例透明排序、共享相机和后处理 |
| VFX 导入 | `a54e187`、`8e07bd5` | 从粒子管线快速扩展成可用武器特效预览 |

上游留下的两个长期问题：

1. **武器优先的命名没有彻底通用化**，`WeaponModelData`、`WeaponRenderer` 等名称继续存在。
2. **VFX 扩展速度很快**，复杂状态集中在大文件里。

### 1.2 当前 renderer 的十次关键提交

#pele.diagram(r#"""
flowchart TB
    bd["bd3511b<br/>装备 renderer"] --> anim["1ffafab<br/>蒙皮与 PAP"]
    anim --> fx["81cedee<br/>EffectPlayer 与 effects SDK"]
    fx --> host["162c1fe<br/>统一场景宿主"]
    host --> standalone["b86a82b / 010e659<br/>独立物体与物品 VFX"]
    standalone --> scene_graph["b39aad5<br/>场景图"]
    scene_graph --> flatten["f6c8dcb<br/>去 physis、单 WASM"]
    flatten --> expand["1dc4548<br/>AVFX 与世界效果扩展"]
    expand --> camera["6f25c12<br/>背景、灯光、相机"]
"""#)

| 提交 | 字段数 | 新增内容 | 结构后果 |
| --- | ---: | --- | --- |
| `81cedee` | 19 | `EffectPlayer`、actor、offhand、action、renderer、VFX、时钟 | 一次性建立复杂场景对象 |
| `f536b74` | 20 | `owner_visible` | 模型可见性与骨架生命周期分离 |
| `162c1fe` | 22 | `props`、`pan` | 从武器播放器升级为场景宿主 |
| `b86a82b` | 23 | `standalone` | 支持独立装备、家具、陆行鸟 |
| `010e659` | 24 | `standalone_mounts` | 独立物体拥有自己的常驻 VFX |
| `b39aad5` | 28 | `instances`、`standalone_motion`、挂点状态 | 引入新场景图，但保留旧实体字段 |
| `f6c8dcb` | 28 | 去 physis、合并 workspace、单 WASM | 删除旧装备 renderer 和 `component.js`，但保留旧场景 API |
| `1dc4548` | 32 | 地面、碰撞、伤害圈、dissolve、decal | 世界效果继续堆入场景和渲染层 |
| `6f25c12` | 37 | 相机滚转、背景、灯光 | `EffectPlayer` 达到 37 个字段 |

关键事实：**这十次相关提交没有删除过 `EffectPlayer` 的字段，只有增加。**

## 二、当前架构快照

#pele.diagram(r#"""
flowchart TB
    data["icexiv-data<br/>格式解析"] --> assets["assets<br/>路径、材质、角色、资源存储"]
    assets --> render["render<br/>GPU 管线、模型实例、VFX 绘制"]
    assets --> scene["scene<br/>场景、时钟、动作、世界效果"]
    render --> scene
    scene --> native["Native 宿主"]
    scene --> wasm["WASM / WeaponEffectViewer"]
    wasm --> worker["Web Worker"]
    worker --> viewport["IcexivViewport"]
"""#)

当前约 18.6 万行 Rust/JS 源码，最大的几个文件：

| 文件 | 行数 | 当前职责 |
| --- | ---: | --- |
| `crates/avfx/src/sim/playback.rs` | 34,140 | AVFX 播放状态机 |
| `src/assets/loaders/game_data.rs` | 17,732 | 武器、装备、家具、角色、材质、纹理、VFX 加载 |
| `crates/avfx/src/sim.rs` | 17,076 | AVFX 连续模拟 |
| `crates/avfx/src/parser.rs` | 12,288 | AVFX 解析 |
| `src/assets/model.rs` | 7,387 | 模型、材质、Prepared 决策 |
| `src/render/model/vfx_attachments.rs` | 6,982 | VFX 挂载、Aura、Dissolve |
| `src/render/model/context.rs` | 4,000 | GPU 上下文、场景绘制、后处理、VFX |
| `web/icexiv-viewport.js` | 1,582 | 浏览器场景、缓存、RPC、相机、UI 状态 |
| `src/scene/web.rs` | 1,472 | WASM 绑定和旧/新两套 API |
| `src/scene/entities.rs` | 1,045 | 新场景图 |

## 三、技术债热力图

| 优先级 | 问题 | 主要影响 | 来源 |
| --- | --- | --- | --- |
| **P0** | `EffectPlayer` 上帝对象 | 所有场景功能共享一个巨大状态容器 | `81cedee` 后持续叠加 |
| **P0** | 新旧两套场景模型 | 实体、动作、VFX、挂载都有两条路径 | `b39aad5` 加入场景图但未迁移旧字段 |
| **P0** | 多套时钟 | pause、seek、replay、固定步进容易不同步 | 武器 VFX、角色动画、场景图、动作时间轴分别引入 |
| **P0** | `game_data.rs` 加载器巨文件 | 格式知识、路径回退、同步/异步逻辑耦合 | 武器加载器逐步扩展为全类型加载器 |
| **P0** | 上游源码深度分叉且治理丢失 | 无法安全同步上游，本地补丁难以追踪 | `f6c8dcb` 删除 `UPSTREAM.md` |
| **P1** | `ModelRenderContext` 仍过大 | GPU 资源、帧资源、场景绘制混在一起 | VFX、decal、shadow、diagnostics 持续加入 |
| **P1** | AVFX 播放器复杂度集中 | 修改 Binder/粒子路径回归范围大 | `8e07bd5`、`1dc4548` 大规模扩展 |
| **P1** | 数据模型命名未通用化 | 公共 API 语义混乱 | 上游武器优先命名 + 当前类型复用 |
| **P1** | Web 新旧兼容层并存 | WASM/JS/RPC 面巨大，无法安全删除旧入口 | `component.js` 已删但旧方法保留 |
| **P1** | 场景协议和类型三份维护 | JS、TS、Rust 校验容易漂移 | 手工 DTO 与 Worker 协议 |
| **P1** | 资源探测反复试错 | 加载轮数和缓存行为不可预测 | Rust loader 直接驱动 Web VFS |
| **P1** | 错误与诊断字符串化 | 无法程序化恢复，过滤逻辑脆弱 | `anyhow`、`String`、warning 文本过滤 |
| **P1** | 测试强但 CI 护栏不足 | 真实 GPU/游戏资源回归依赖人工 | Nix `doCheck = false`，大量 ignored 测试 |
| **P2** | README 和 examples 失效 | 新宿主按文档接入会失败 | `f6c8dcb` 后未同步文档 |
| **P2** | Inspector 与 SDK 同 crate | 应用和库边界不清 | `inspector` feature 拉入 eframe/egui |
| **P2** | 构建脚本手工复制 | 新增 Web 文件容易漏包 | `justfile`、`package.json`、Nix 三套流程 |
| **P2** | 预览假设混入核心 | 外部宿主难以获得可配置语义 | studio lighting、component layout、neutral tone |

## 四、P0：必须先处理的五个问题

### 4.1 `EffectPlayer` 是上帝对象，而且是“分布式单体”

当前 `src/scene/mod.rs` 的 `EffectPlayer` 有 37 个字段，混入至少六类状态：

| 类别 | 字段 |
| --- | --- |
| 场景实体 | `actor`、`offhand`、`props`、`standalone`、`instances` |
| 动画与挂点 | `standalone_motion`、`standalone_anchors`、`actor_anchor`、`pose` |
| VFX 运行时 | `mounts`、`standalone_mounts`、`particles`、`composite`、`random` |
| 时间系统 | `tick`、`resident_origin`、`host_tick`、`remainder`、`material_seconds` |
| 相机与画面 | `pan`、`camera_roll`、`background_color`、灯光字段 |
| GPU 与世界 | `renderer`、`depth`、`scene_ground`、碰撞、伤害圈 |

`impl EffectPlayer` 又分散在 `mod.rs`、`entities.rs`、`actor.rs`、`actor/partial.rs`、`offhand.rs`、`standalone.rs`、`composite.rs`、`prop.rs`、`pose.rs`、`territory.rs` 等文件。

**前世**：`81cedee` 初始 19 字段；之后每次功能扩展都继续加字段。

**今生**：任何新功能都可以继续往 `EffectPlayer` 加状态，子模块也能直接访问私有字段，边界完全失效。

**影响**：

- 修改时钟可能影响动画、VFX、动作和材质滚动。
- 修改实体生命周期需要同时核对旧路径和新场景图。
- 无法单独测试场景图、VFX 播放或相机而不构造整个 player。
- 新功能只能继续加字段，形成正反馈。

**方向**：先拆状态所有权，不拆外部行为。

```rust
struct EffectPlayer {
    scene: SceneGraph,
    clock: SceneClock,
    vfx: VfxRuntime,
    camera: CameraState,
    world: WorldRuntime,
    render: RenderSession,
}
```

### 4.2 新旧两套场景模型长期并存

`b39aad5` 引入 `entities::Instances` 时，没有移除旧字段：

```rust
actor: Option<actor::Actor>
offhand: Option<offhand::Offhand>
props: Vec<prop::Prop>
standalone: Vec<ModelInstance>
standalone_motion: Option<StandaloneMotion>
```

新场景图自己又有 `Node`、`Body`、`EntityAction`、`motion`、`mounts`、`particles`、`parent`、`world`、`clock`。

**今生**：`frame()` 同时合并两套模型、两套 VFX、两套动作：

```rust
scene_models(... actor, offhand, props, standalone ...)
instances.extend(self.instances.meshes());
```

**影响**：

- 同一概念有两条生命周期和缓存路径。
- 新场景图修复的挂载/时钟问题，旧路径不一定同步。
- Web 同时保留 `graphActor` 和 `setActor`、`graphObject` 和 `setStandalone`。
- 每加一种实体，都要决定支持哪套路径。

**方向**：让 `entities::Instances` 成为唯一场景图；旧 API 变成 adapter，把 actor、offhand、prop、standalone 转成节点。

### 4.3 时间系统已经分裂

当前至少存在：

- `tick`：VFX/动作固定步时钟；
- `host_tick`：宿主实体时钟；
- `resident_origin`：常驻 VFX 局部起点；
- `remainder`：固定步累积器；
- `material_seconds`：材质滚动时间；
- `instances.start / offset`：场景图时间偏移；
- `EntityAction.origin`：每个动作自己的起点；
- `StandaloneMotion.origin_tick`：独立动画起点；
- JS 侧 `#currentTime`、`#lastTime`、`#pendingSeek`。

`frame_with_host()` 在多个阶段重复采样：

```text
sample_standalone_motion
→ place_attached_actor
→ entities_with_host
→ advance
→ sample_actor_partials
→ upload_documents
```

**影响**：

- pause、seek、replay、resize 时容易出现不同步。
- “零 delta 重绘”和“推进一帧”的语义复杂。
- 确定性回放依赖多个 origin 同时正确。
- 新宿主难以知道应该传什么时间。

**方向**：引入统一 `SceneClock`，明确三种时间：

```rust
wall_time: f64       // 宿主真实时间
simulation_tick: u64 // 固定 60 Hz
local_time(entity)  // 场景图、动作、VFX 的局部时间
```

材质滚动、VFX、动作和实体动画都从同一时钟派生。

### 4.4 `game_data.rs` 是加载器巨文件

`src/assets/loaders/game_data.rs` 约 1.77 万行，同时负责：

- 武器、装备、家具、Chara、角色装配、着装角色；
- MDL 网格、材质、纹理、色表、染色；
- IMC、EQP、SGB、SKLB、PAP；
- 武器 VFX、挂点、骨架；
- 同步和异步两套加载；
- 候选路径、回退、诊断；
- 低层 SHPK/MTRL 字段解析。

**前世**：上游先是武器加载器；当前项目不断把装备、家具、角色和 VFX 塞进同一文件。

**今生**：同步/异步函数大量成对出现，且 `f6c8dcb` 声称统一到 `icexiv-data` 后，仍保留大量手工二进制读取和 CRC 常量。

**影响**：

- 格式知识散落在 loader、adapter、renderer 三处。
- 同步/异步逻辑容易漂移。
- 资源探测和回退规则无法独立测试。
- 新游戏版本补一个字段可能需要改多个大文件。

**方向**：

1. 异步优先，同步做 wrapper。
2. 拆成 `weapon/`、`equipment/`、`chara/`、`furniture/`、`material/`、`texture/`、`vfx/`。
3. 把候选路径选择独立成 `AssetResolver`。
4. 把底层格式读取下沉 `icexiv-data`，renderer 只保留适配层。

### 4.5 上游源码深度分叉，但治理信息丢失

对比上游基线 `1a7950a`：

- 可对比的 35 个文件中，**30 个已不同，只有 5 个相同**。
- `UPSTREAM.md` 在 `f6c8dcb` 中被删除。
- 当前仓库没有保留“哪些改动是本地补丁、如何同步上游”的说明。

**影响**：

- 不知道哪些 bug 已在上游修复。
- 不敢升级上游。
- 本地补丁和上游改动难以区分。
- 最终形成第二份渲染器源码，却没有第二份源码库的治理。

**方向**：

- 恢复 `UPSTREAM.md` 或 `PROVENANCE.md`。
- 记录本地补丁清单：shader、深度偏移、粒子色调、BC passthrough、diagnostics 等。
- 建立定期 diff 上游的流程。
- 长期把可通用部分回推上游，renderer 只保留场景和宿主层。

## 五、P1：明显拖慢开发，但可以渐进处理

### 5.1 `ModelRenderContext` 仍是 GPU 层上帝对象

`src/render/model/context.rs` 约 4000 行、60 多个字段，包含：

- 表面管线；
- VFX 管线；
- 后处理；
- 相机 uniform；
- 点光阴影；
- 水面 decal；
- 材质 decal；
- dissolve；
- inspection；
- 场景绘制。

**前世**：上游 `8b05941` 拆出了 context/instance，但后续 VFX、decal、shadow、diagnostics 都继续加进 context。

**方向**：

```text
GpuDeviceState       设备、队列、格式、limits
PipelineLibrary      各种 render pipeline
FrameGraph           当前帧的 RT、depth、camera
SurfaceRenderer      模型表面
VfxRenderer          粒子、decal、aura、dissolve
PostProcess          bloom、compose、background
Inspector            可选诊断和 readback
```

### 5.2 `ModelRenderer` 是历史兼容壳

当前 `ModelRenderer` 包装“一个 context + 一个 instance”，但 `EffectPlayer` 实际需要“一个 context + 多个 instance”，于是出现 `renderer.scene_parts()` 这种拆开内部状态借用的 API。

**方向**：保留 `ModelRenderer` 作为兼容 facade，但新代码直接使用 `ModelRenderContext + ModelInstance`。

### 5.3 AVFX 播放器是单文件状态机巨人

`crates/avfx/src/sim/playback.rs` 34,140 行，`sim.rs` 17,076 行，`parser.rs` 12,288 行。这里同时有：

- 连续预览和分步 staged 两条路径；
- fallback reason；
- Binder 状态机；
- 粒子曲线缓存；
- 随机流；
- Aura/Dissolve；
- Polyline/Powder/Line/Laser；
- 客户端数值对齐逻辑。

**影响**：修改一个 Binder 或粒子路径，回归范围很大。

**方向**：

- 提取 `PlaybackContext`、`RootState`、`EmitterState`、`ParticleState`。
- 把连续和分步共用的求值逻辑下沉。
- 不重写算法，先做状态容器和接口拆分。
- 保留 golden tests 和真实资源测试作为安全网。

### 5.4 数据模型命名没有完成通用化

当前存在：

```rust
WeaponModelData
EquipmentModelData = WeaponModelData
FurnitureModelData = WeaponModelData
CharaModelData = WeaponModelData
CharacterAssemblyData = WeaponModelData
```

以及：

```rust
ModelData
WeaponRenderer = ModelRenderer
WeaponRenderOptions = ModelRenderOptions
```

**影响**：类型名和实际语义不一致，新宿主无法判断 `EquipmentModelData` 是否真是装备专用类型；`model_main` 对不同资产的含义也不同，却都塞在 `PackedModelId` 里。

**方向**：

- 引入中性 `ModelAsset` / `LoadedModel`。
- `WeaponModelData` 保留为 deprecated alias。
- 把 `item_id`、`model_main`、`stain_ids` 等武器元数据移到可选 `AssetMetadata`。

### 5.5 公共 API 过度暴露，却没有版本策略

`src/lib.rs` 和 `src/assets/mod.rs` 大量使用：

```rust
pub use scene::*;
pub use assets::*;
pub use loaders::*;
pub use model::*;
```

**影响**：

- 根 API 极大，内部类型意外变成公共契约。
- 任何内部重构都可能破坏下游。
- `0.1.0` 但已经发布滚动 `dev-build`，语义不明确。
- Web 和 Native 公共面没有分层。

**方向**：

- 建立显式 `prelude`。
- 根 crate 只导出稳定类型：`EffectPlayer`、`StandaloneSpec`、`Resource`、`Scene` 等。
- 底层模块可以公开，但不做 glob re-export。
- 制定 major/minor 兼容策略。

### 5.6 Web 层存在完整的新旧兼容层

`src/scene/web.rs` 同时暴露：

```text
新场景图：graph_object / graph_weapon / graph_actor / graph_evaluate / graph_reparent
旧 API：set_standalone / set_actor / set_offhand / add_prop / play_action / install_action
```

JS `IcexivViewport` 也同时保留 `loadScene()`、`setActorBundle()`、`setStandalone()`、`addProp()`、`playActionBundle()`。

**前世**：`loadScene` 是新场景图；旧方法是之前 SDK 的公共 API。

**今生**：`f6c8dcb` 删了 `web/component.js`，但没有删完旧方法，形成“半迁移”。

**方向**：

- 明确 `loadScene` 为主入口。
- 旧方法标记 deprecated，但内部作为 adapter。
- 下一个 major 删除旧 RPC。
- 最终只保留一套场景协议。

### 5.7 场景协议和类型定义手工三份维护

同一场景概念存在于：

1. `web/scene-graph.js`；
2. `web/icexiv-viewport.d.ts`；
3. Rust `NodeSpec` / `StandaloneSpec` / serde 类型。

**影响**：JS 和 Rust 校验规则可能不一致；新字段需要手工同步三处；运行时错误只能靠字符串。

**方向**：

- 用 Rust schema 生成 TS 类型，或反之。
- 把场景 DTO 独立成协议 crate。
- Worker RPC 增加协议版本。

### 5.8 资源探测依赖“反复试错”

Web 加载采用：

```text
Rust loader 请求路径
→ JS source 返回 bytes / null / pending
→ 下一轮继续探测
```

并有 TEX stub、192 MB JS 缓存、absent set、多轮 probe 和深度上限。

**影响**：

- 加载轮数不可预测。
- 同一候选路径可能被多次探测。
- 缓存键依赖 JSON 序列化。
- 难以做离线依赖分析和预取。

**方向**：引入显式 `AssetRequestPlan`；loader 只消费 `AssetStore`，不直接触发 I/O；先 plan、后 fetch、再 assemble。

### 5.9 错误和诊断主要靠字符串

大量 API 返回 `anyhow::Result`、`Result<..., String>`、`Vec<String>`，Web 最终转成 `JsError`。`retain_scene_gaps()` 甚至通过 warning 字符串内容过滤诊断。

**影响**：无法程序化区分缺文件、读取失败、解析失败和不支持；字符串改一个字就可能破坏过滤逻辑。

**方向**：

```rust
enum LoaderError {
    Missing { path },
    Read { path, source },
    Parse { path, kind, offset },
    Unsupported { feature, path },
    InvalidHostInput { entity, reason },
}
```

诊断使用 typed code + message，字符串只用于展示。

### 5.10 测试很强，但 CI 没有把优势变成护栏

实际验证结果：

- `cargo test --lib`：**574 passed，0 failed，48 ignored**；
- 集成测试另有 **9 passed，8 ignored**；
- 大量真实资源测试需要 `XIV_GAME_DIR`、GPU 或 `ICEXIV_AVFX_FIXTURES`。

但 Nix 构建使用 `doCheck = false`，CI 主要执行 `nix flake check` 和 `nix build .#sdk`。

**方向**：

- CI 分三层：纯 CPU 单测、GPU 软件适配器、真实游戏资源夜间任务。
- 增加 Web SDK 的 Playwright/Chromium 测试。
- 把 golden image 作为发布门禁。

### 5.11 Clippy 已无法作为质量门禁

本次运行：

```sh
cargo clippy --locked --all-targets -j4 -- -D warnings
```

结果：`icexiv-avfx` 出现 **110 个 lint 错误**，主要是：

- 30 个可折叠 `if`；
- 31 个函数参数过多；
- 9 个常量 `chunks_exact`；
- 多个复杂类型、冗余闭包和样式问题。

这不等于 110 个功能 bug，但说明代码复杂度已经高到无法用默认 lint 保持整洁。

**方向**：建立 clippy baseline，禁止新增，再随模块拆分逐步清理，不要一次性全修。

## 六、P2：迁移遗留和工程治理

### 6.1 README 和 examples 已实际失效

具体证据：

- 根目录 `README.md` 仍写 `EquipmentModel::from_mdl`、`Renderer::new`、`renderer.upload`、`GpuModel`，这些当前 API 已不存在。
- `examples/viewer.html` 和 `examples/action.html` 仍导入 `../pkg/component.js`，但 `web/component.js` 已在 `f6c8dcb` 删除，`pkg/component.js` 也不存在。
- `src/assets/loaders/mod.rs` 注释仍写 “Physis-backed” 和 “gated”，但 physis 已删除，也没有 feature gate。
- `game_data.rs:165-166` 有重复的 `#[cfg(not(target_arch = "wasm32"))]`。

这些是明确的“架构迁移未收尾”信号。

### 6.2 Inspector 与 SDK 共用同一个 crate

`inspector` feature 把 eframe、egui、rfd、tokio、clap 拉进根 crate。

**方向**：长期拆成 `icexiv-inspector` app crate，依赖 `icexiv-renderer`。

### 6.3 构建和发布脚本比较脆弱

`package.json` 和 `justfile` 都手工执行 `rm -rf pkg`、`cargo build`、`wasm-bindgen` 和 `cp web/*.js`。

**影响**：新增 Web 文件容易漏复制；没有 TS 构建步骤；Nix、just、npm 三套流程容易漂移。

**方向**：用一个 build script 或 Nix 派生统一产出 SDK。

### 6.4 “预览器假设”混入了通用 renderer

代码中有很多预览专用默认值：

- `component_preview_layout`；
- studio lighting；
- neutral particle tone；
- 默认背景；
- 相机自动包围球；
- 材质 UV 独立滚动时钟；
- 近似光照和雾规则。

**影响**：外部宿主把 renderer 当通用游戏渲染器时，会发现很多行为是“为了预览好看”，不是可配置语义。

**方向**：区分 `RenderMode::Preview`、`RenderMode::GameLike`、`RenderMode::Raw`，预览策略作为 preset，不写进核心状态机。

## 七、哪些复杂度不是技术债

以下内容虽然复杂，但属于合理复杂度，不应为了“简化”而删掉：

1. **AVFX 的连续/分步双路径**
   它们服务不同宿主输入，且有真实资源回归支撑。

2. **`PreparedMaterial` 决策层**
   这是上游最有价值的设计之一，把游戏材质语义从 GPU 绘制中分离出来。

3. **同步/异步资源接口**
   Native 和 Web 确实需要不同 I/O；问题不是存在两套接口，而是两套加载逻辑重复。

4. **多实例透明排序、共享深度、后处理**
   这是渲染正确性所需，不是过度设计。

5. **大量诊断和回退**
   FFXIV 资源候选路径和版本差异很大，回退是必要能力；问题在于诊断没有 typed 化。

6. **当前 574 个单测**
   这是资产，不是负担。重构应围绕它建立安全网，而不是推倒重来。

## 八、推荐的目标架构

#pele.diagram(r#"""
flowchart TB
    hosts["Native App / Web Viewport / Inspector"] --> api["Public API<br/>Scene / EffectPlayer / StandaloneSpec"]
    api --> runtime["SceneRuntime<br/>SceneGraph + Clock + Attachments + Actions"]
    runtime --> assets["AssetPipeline<br/>Resolver / Loader / AssetStore"]
    runtime --> vfx["VfxRuntime<br/>Documents / Particles / Binders"]
    assets --> render["RenderEngine<br/>Pipelines / FrameGraph / Surface / VFX"]
    vfx --> render
    render --> gpu["GpuDevice / Queue / Textures / Buffers"]
"""#)

核心原则：

- **一个场景图**；
- **一个时钟**；
- **一个资源加载实现**；
- **一个 Web 场景协议**；
- **一个公共 API 主入口**；
- 旧 API 只作为 adapter。

## 九、分阶段改造路线

#pele.diagram(r#"""
flowchart LR
    p0["Phase 0<br/>止血与基线"] --> p1["Phase 1<br/>拆状态不拆行为"]
    p1 --> p2["Phase 2<br/>统一场景图"]
    p2 --> p3["Phase 3<br/>资源加载重构"]
    p3 --> p4["Phase 4<br/>GPU 与 AVFX 整理"]
    p4 --> p5["Phase 5<br/>Web SDK 收敛"]
    p5 --> p6["Phase 6<br/>crate 边界"]
"""#)

### Phase 0：止血与建立基线，1～2 周

目标：停止继续制造迁移遗留。

1. 修复 README 和两个失效 examples。
2. 恢复 `UPSTREAM.md` 或 `PROVENANCE.md`。
3. 建立 API inventory：Native 公共类型、WASM 导出、JS 方法、TS 类型。
4. 建立 golden image 和真实资源测试清单。
5. 给 clippy 建 baseline，禁止新增，不要求一次清零。
6. 删除明确死代码和重复 cfg，但不做行为重构。

**这一阶段不拆大模块，只恢复可维护性基线。**

### Phase 1：拆状态，不拆行为，2～4 周

目标：先把 `EffectPlayer` 从“字段容器”变成“协调器”。

提取：

```rust
SceneClock
CameraState
VfxRuntime
WorldRuntime
RenderSession
```

要求：

- 不改变外部 API；
- 不改变帧输出；
- 每个结构体只拥有明确状态；
- `EffectPlayer` 保留兼容方法，内部委托。

同时拆分 `ModelRenderContext` 的死代码和明显独立模块，但暂不改变绘制流程。

### Phase 2：统一场景图，4～8 周

目标：移除新旧两套实体模型。

1. 让 `entities::Instances` 成为唯一场景表示。
2. 把旧 `actor`、`offhand`、`props`、`standalone` 转成节点。
3. 旧 Web 方法继续存在，但内部调用同一套节点 API。
4. 删除 `EffectPlayer` 中重复的旧字段。
5. 统一动作、常驻 VFX、挂载和时钟到节点级。

这是最高收益、也最高风险的一步，必须有 Phase 0/1 的测试基线。

### Phase 3：资源加载异步化和模块化，4～8 周

1. 以 `AsyncGameResource` 为主接口。
2. 同步 `Resource` 变成 wrapper。
3. 拆分 `game_data.rs`。
4. 提取 `AssetResolver` 和 `AssetRequestPlan`。
5. 诊断改成 typed error。
6. 把仍留在 renderer 的底层格式解析下沉 `icexiv-data`。

### Phase 4：GPU 与 AVFX 内部整理，6～12 周

1. 拆分 `ModelRenderContext`。
2. 提取 AVFX `PlaybackContext` 和状态容器。
3. 用 context struct 消除超多参数函数。
4. 逐步清理 clippy。
5. 保持 golden tests 和真实资源测试全部通过。

这一阶段不要改算法，只改状态归属和接口。

### Phase 5：Web SDK 收敛，4～8 周

1. 只保留 `loadScene` 作为主入口。
2. 旧方法标记 deprecated。
3. 场景 DTO 和 TS 类型自动生成或单源化。
4. Worker RPC 增加版本号。
5. 下一个 major 删除旧 RPC。
6. 增加浏览器自动测试。

### Phase 6：crate 边界，可选

只有当模块边界稳定后再拆 crate：

```text
icexiv-types
icexiv-assets
icexiv-avfx
icexiv-render
icexiv-scene
icexiv-web
icexiv-inspector
```

不要一开始就拆 crate。**先拆模块，再拆 crate。**

## 十、冻结期间的“大清洗”清单

### 可以立即做，低风险

- 修复 README 和失效 examples。
- 删除重复 cfg、明确死代码和未使用字段。
- 恢复上游来源说明。
- 给旧 API 加 deprecated 标记。
- 建立 clippy baseline。
- 固定公共 API inventory。
- 为关键场景补 golden image。

### 必须等测试基线后做

- 统一场景图。
- 合并时钟。
- 删除旧实体字段。
- 拆分 `game_data.rs`。
- 拆分 `ModelRenderContext`。
- 删除旧 Web RPC。

### 暂时不要做

- 不要重写 AVFX 算法。
- 不要一次性拆成很多 crate。
- 不要在没有真实资源回归的情况下改透明排序、深度偏移、Binder 或粒子随机流。
- 不要为了 clippy 全绿而批量改数值表达式和浮点求值顺序。
- 不要在冻结期同时改公共 API 和渲染行为。

## 十一、如果只做三件事

1. **统一场景图，删除 `EffectPlayer` 的新旧双实体状态。**
2. **统一时钟，消除 `tick`、`host_tick`、`remainder`、`origin` 的多套时间语义。**
3. **统一资源加载，异步优先，拆掉 `game_data.rs`，诊断 typed 化。**

这三件事做完，项目才会从“能跑的预览 SDK”变成“可持续演进的渲染引擎”。

## 十二、验证记录

审计期间未修改 renderer 代码。当前工作区原本已有若干未提交变更，本报告只记录审计结果。

| 命令 | 结果 |
| --- | --- |
| `cargo check --locked --all-targets -j4` | 通过，13 个 warning |
| `cargo check --locked --target wasm32-unknown-unknown --lib -j4` | 通过，9 个 warning |
| `cargo test --locked --lib -j4` | 574 passed，0 failed，48 ignored |
| `cargo test --locked --tests -j4` | 通过；集成测试另 9 passed、8 ignored |
| `cargo clippy --locked --all-targets -j4 -- -D warnings` | 失败；`icexiv-avfx` 110 个 lint 错误，主要是复杂度和样式问题 |

## 十三、最终评价

这个项目的功能覆盖和测试资产都不错，真正的瓶颈是**架构收敛**。

最不该做的是重写；最该做的是：

> **先统一场景图、时钟和资源加载，再逐步拆 GPU 与 AVFX。**

冻结功能之后，正是做这件事的最佳窗口。
