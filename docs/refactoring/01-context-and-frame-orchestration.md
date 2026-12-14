#import "../_components/audit/lib.not" as audit;
#import "../_components/pele/lib.not" as pele;

# Step 1 · 上下文拆分、帧编排与轻量皮肤引导

[Step 0](00-gpu-color-table.md) 拆掉了 CPU 烘焙大图，把主片元采样器从 16 压到 6，但渲染器内部最沉重的一块泥球还没动：`src/render/model/context.rs` 里堆了 **4,655 行代码**，`ModelRenderContext` 塞着 **68 个不同生命周期的字段**，而单帧入口 `render_scene_with_vfx_batches` 一个函数就写了 **1,199 行**——里面充斥着手工开关 RenderPass、24 处分散的 MSAA resolve 判定、每帧新建的 BindGroup，以及永远无条件执行的全屏历史拷贝。

更别扭的是，皮肤次表面散射的引导通道 `fs_skin_guide` 为了借用 Alpha 和 Dissolve 裁剪，每次都要把整套 `shade_material`（光照、阴影、雾、ColorTable）全跑一遍再把颜色扔掉。

Step 1 把这块骨头彻底拆干净：**按生命周期重组上下文，自写一套零依赖的 `FramePlan + FrameTarget` 帧编排器，堵住热路径上的三处冗余开销，并把 `fs_skin_guide` 瘦身成独立轻量裁剪路径。**

#audit.kpi_row(r#"""
[
  ["68 → 4", "ModelRenderContext 顶层字段数"],
  ["1,199 → 87 行", "帧主入口 render_scene_with_vfx_batches"],
  ["9,602 → 1,417", "fs_skin_guide 表达式数（−85%）"],
  ["0 建组 · 0 B", "稳态热路径 BindGroup 与无历史全屏拷贝"]
]
"""#)

## 一、改造前卡在哪里？

以 Step 0 收尾提交 `c437f72` 为基线，单帧渲染的痛点集中在四处：

1. **不同生命周期的状态搅在一起**：创建一次就不再变的 `Device` / 布局、按需懒编译的管线缓存、随窗口尺寸和 MSAA 重建的离屏目标、以及每帧都会刷新的相机与统计状态，全都平铺在 `ModelRenderContext` 的 68 个字段里。想在下一步拆五套材质管线，连从哪下刀都费劲。
2. **过程式面条编排，每加一个效果都得猜“谁来 Resolve”**：在 1,199 行的主函数里，代码直接调用了 **8 次 `begin_render_pass`**、**6 次手动 `drop(render_pass)`**，并散落着 **24 处 `resolve_target` 判断**。因为 SSS、水面折射、VFX 屏幕抓帧都会在中途读取场景颜色，每多一种效果，前面所有 Pass 都得手动猜自己是不是当前颜色版本的最后一个写入者。
3. **热路径里藏着三笔每帧白干的活**：
   - 每帧都在热路径上新建 **1～4 个 BindGroup**（哪怕场景里根本没有 VFX，也会新建 `scene_copy_bind_group`）；
   - 帧尾无论有没有跨帧消费者，一律把整张 `scene_texture` 全屏拷进 `previous_scene_texture`（`384 × 384` HDR 每帧白拷 `1.13 MiB`，换算到 `1080p` 高达 **`15.82 MiB / 帧`**）；
   - 一张完全静态、从不变动的 **2,048 B** 建筑噪声表 `bg_noise_table` 嵌在 `CameraUniform` 里，导致每帧更新相机矩阵都要重写 **3,536 B**。
4. **皮肤引导通道重跑整套着色**：`fs_skin_guide` 只输出 `(1, P00, P11, 1/w)` 四个数，却调用了完整的 `shade_material`，Naga 静态可达多达 **96 个函数、9,602 条表达式、31 个绑定**。

#audit.pipeline_compare(r#"""
{"title":"单帧编排与热路径对比","subtitle":"基线 c437f72 vs Step 1（13beeae）","rows":[
  {"name":"改造前（c437f72）","tone":"warn","badge":"1,199 行过程式拼接","steps":[
    ["hack","1. 68 字段大上下文 + 每帧写 3,536 B 相机","静态 2 KiB 噪声表随相机每帧重传"],
    ["hack","2. 主函数内 8 次开 Pass / 6 次 drop / 24 处 resolve","手工维护附件状态，每帧新建 1–4 个 BindGroup"],
    ["hack","3. fs_skin_guide 整跑 shade_material","96 个函数 / 9,602 条表达式算完再丢掉颜色"],
    ["approx","4. 帧尾无条件全屏拷贝历史帧","无历史消费者也照拷 1.13 MiB（1080p 为 15.8 MiB）"]
  ]},
  {"name":"改造后（Step 1）","tone":"info","badge":"87 行声明式编排","steps":[
    ["good","1. 四层生命周期 + 独立静态噪声缓冲","Context 瘦为 4 字段，CameraUniform 缩至 1,488 B"],
    ["good","2. FramePlan 一次算清 Pass 与 Resolve 归属","12 行反向扫描决定所有版本 resolve，热路径 0 建组"],
    ["good","3. fs_skin_guide 走独立轻量裁剪路径","表达式直降 85%，与主表面共享裁剪真源，零像素差"],
    ["good","4. VFX 与 TAA 历史各自按需独立","无消费者 0 B 拷贝；首次开启先清透明杜绝脏画面"]
  ]}
]}
"""#)

## 二、编排器选型：为什么自己写，而不上 ECS 或重型 RenderGraph？

动手之前，我们认真比对过三条路：引入 `bevy_ecs` 式的插件调度、引入重型通用 DAG RenderGraph，还是自己写一套轻量编排器。最后决定**零新增外部依赖，纯 Rust 自写 ~640 行的 `FramePlan + FrameTarget`**，原因很务实：

- **不需要插件式 ECS**：`icexiv-renderer` 是面向 FFXIV 固定渲染语义的封闭渲染器，没有外部渲染插件需要无感知插队；同时它要编译为轻量浏览器 WASM（目前整包约 2 MB），为了编排十几个已知阶段扛进 ECS 框架得不偿失。
- **不需要重型动态 DAG**：`wgpu` 已经接管了底层 Barrier，WebGPU 也不暴露显存别名（Heap Aliasing）；而只连“节点先后边”、不声明资源的显式节点 DAG，一旦到 Step 2 拆出五个材质族，很容易陷入 `N × M` 交叉边爆炸。
- **把两种思想里最实用的内核抽出来**：保留 **Frame（全帧前后置）+ View（按相机跑场景）** 的两层划分，用**固定有序阶段 + 逻辑资源读写声明（`FramePlan`）**自动推导依赖与 resolve，再用统一的 **`FrameTarget`** 接管附件、抓帧快照和后处理乒乓。

## 三、Step 1 的四项核心改造

### 1. 按生命周期拆开 `ModelRenderContext`（68 → 4 字段）

原本 4,655 行的 `context.rs` 被缩减到 1,983 行，职责按生命周期拆进了 `src/render/model/context/` 下的八个小模块。`ModelRenderContext` 顶层只剩四个一眼就能看明白的字段：

#pele.diagram(r#"""
flowchart TB
    ctx["ModelRenderContext（4 字段）"]
    gpu["gpu: SharedGpu（31 字段）<br/>Device / Queue · 各类 Layout · 材质纹理缓存<br/>中性资源 · 静态 bg_noise_table 缓冲"]
    pipe["pipelines: PipelineCache（15 字段）<br/>Model / Sky / Post / VFX / Decal 管线<br/>严格保持 v0.2.3 按需懒编译"]
    tgt["targets: RenderTargets（16 字段）<br/>PostProcess / Visibility / Mirror / SSS / OIT / Lens<br/>BindingCache（句柄代际缓存）与 history_valid"]
    frm["frame: FrameState（9 字段）<br/>CameraUniform 缓冲 · 波纹场 · 光源相机<br/>FrameExecutionStats 诊断统计"]

    ctx --> gpu
    ctx --> pipe
    ctx --> tgt
    ctx --> frm
"""#)

整套拆分完全保持了对外公共 API 兼容和 `v0.2.3` 的管线按需懒编译——纯模型首帧依然只编译实际用到的 3 条管线，稳态后续帧新增管线严格为 `0`。

### 2. `FramePlan`：12 行反向扫描，终结 24 处手工 MSAA Resolve

在创建 `CommandEncoder` 之前，`FramePlan::build` 先根据本帧实际可见的模型、VFX 和选项，按固定阶段顺序排出一张纯数据的执行计划，并为每个节点标出它读写的逻辑资源（`SceneColor`、`SceneDepth`、`SkinGuide`、`HistoryColor`、`TemporalHistory`、`Mirror`、`DecalSeed`、`PostPingPong` 等共 18 种）。

最棘手的 MSAA `resolve_target` 归属问题，从原来分散在主函数里的 **24 处手工判断**，直接收敛成了 `FramePlan::resolve_versions` 里一段 12 行的反向扫描：

```rust
// 每当有节点读取 SceneColor（如 SSS、折射、屏拷），就封闭了一个逻辑颜色版本；
// 从后往前扫一遍，每个被读取版本的“最后一个写入者”自动负责触发 MSAA resolve。
fn resolve_versions(&mut self) {
    let mut needed = true;
    for node in self.nodes.iter_mut().rev() {
        if node.writes.contains(Resource::SceneColor) {
            node.resolve = needed;
            needed = false;
        }
        if node.reads.contains(Resource::SceneColor) {
            needed = true;
        }
    }
}
```

这套逻辑既精确又不会漏：没有中间读取的纯模型（`4× MSAA`）整帧只触发 **1 次** resolve；开启 SSS 或水面折射时自动在中间版本补上 resolve（共 **2 次**），后续写入依然接着 Load 多重采样附件，互不打架。

同时，**历史帧拷贝也被彻底理顺**：

- 只有当场景里真有读取上一帧的 VFX（如 `-3` 历史采样）或材质历史消费者时，`FramePlan` 才排入 `HistoryCopy`；没有消费者时直接跳过，拷贝字节归零。
- **TAA 不再绑架 VFX 历史拷贝**：TAA 的时域历史由 `LensPass` 独立维护（冷启动 `previous = None` 时权重自动为 0），不再强迫主渲染链路多拷一份 VFX 历史。
- **防陈旧画面**：当 VFX 历史消费者首次开启、或关闭后重新打开时，编排器先执行 `initialize_history` 把历史纹理清为透明，再拷入当前帧，绝不让首帧采到上次残留的旧画面。

### 3. `FrameTarget`、`GenerationCache` 与静态噪声表剥离

- **统一的 `FrameTarget` 与 `FrameEncoder`**：把 `begin_scene_pass`（自动接管颜色/辉光/深度附件与 `Clear/Load`）、`snapshot_scene`（折射与 VFX 屏拷共用）、`lens_pair`（从后往前倒推目标，让双遍 Lens 链零额外快照完成乒乓）以及 `finish_post`（Bloom 水平/垂直 + Compose/Grade）全部收口。主入口 `render_scene_with_vfx_batches` 从 **1,199 行骤降到 87 行**，里面直接出现的 `begin_render_pass`、`drop(render_pass)`、`resolve_target` 和 `create_bind_group` 全部清零（`8 / 6 / 24 / 3 → 0 / 0 / 0 / 0`）。
- **按 `wgpu` 句柄代际缓存 BindGroup（`GenerationCache`）**：以前热路径每帧重建 BindGroup 是怕纹理换了没更新。现在直接用 `wgpu` 的 `(BindGroupLayout, Vec<(binding, Handle)>)` 做键（包含 `TextureView` / `Sampler` / `Buffer` 句柄身份），并在帧尾淘汰本帧未用到的条目。这同时解决了三个问题：**稳态渲染每帧新建 BindGroup 归零**、**同尺寸重建深度图也能立刻命中失效并重绑**、**切走粒子系统后不会把旧实例缓冲死锁在缓存里**。
- **剥离 2,048 B 静态 `bg_noise_table`**：将固定噪声表从 `CameraUniform` 移出，放到独立的 `@group(0) @binding(5)` 静态 Uniform 缓冲，只在初始化和宿主调用 `set_bg_noise_table` 时上传。每帧相机 Uniform 上传体积从 **`3,536 B` 直降到 `1,488 B`（−57.9%）**。

### 4. `fs_skin_guide` 剥离独立轻量裁剪路径

`fs_skin_guide` 的本职工作其实很简单：和主表面保持完全一致的“哪些像素被裁掉”，剩下的像素写下深度和投影尺度即可。我们从主着色路径里抽出了公共裁剪函数 `discard_surface_if_clipped`（覆盖 `apply_actor_coverage`、`dissolve_at`、`depth_alpha`、`clip_mask` 和 `clip_final_alpha`），让 `fs_skin_guide` 直接调用它，彻底绕开所有 PBR 光照、阴影、SSAO、IBL、雾和 ColorTable 全套着色。

#audit.score_bars(r#"""
{"title":"fs_skin_guide 轻量裁剪路径瘦身幅度（Naga 静态可达统计）","subtitle":"剔除其余入口后 compact 对比 c437f72 → Step 1","rows":[
  ["WGSL 表达式数（9,602 → 1,417）",85,"green","削减"],
  ["WGSL 可达函数数（96 → 26）",73,"green","削减"],
  ["原生 Dissolve 绑定数（32 → 14）",56,"blue","削减"],
  ["标准 WebGPU 绑定数（31 → 19）",39,"blue","削减"]
]}
"""#)

在资源层面，标准 WebGPU 模式下 `fs_skin_guide` 可达采样纹理从 **15 降到 8**、存储缓冲从 **4 降到 1**；原生硬件 Dissolve 模式下采样纹理更是从 **17 降到 6**、存储缓冲直接归零（**3 → 0**）。

## 四、改完赚了多少？实测与 40 份输出零差异验收

全部测试均在 **RTX 4070 Ti SUPER（Vulkan，驱动 `620.85.02`，`384 × 384 Rgba8UnormSrgb` + `Rgba16Float` HDR）** 上，以同一套探针与镜头对照基线 `c437f72` 采集。

### 1. 结构与热路径开销总览

| 指标 | 改造前（`c437f72`） | 改造后（Step 1） | 变化 |
| --- | --- | --- | --- |
| `ModelRenderContext` 顶层字段 | 68 | **4** | 拆为 4 层生命周期 |
| `context.rs` 文件行数 | 4,655 | **1,983** | −57.4% |
| `render_scene_with_vfx_batches` 行数 | 1,199 | **87** | −92.7% |
| 主入口直接 `begin / drop / resolve / create_bg` | 8 / 6 / 24 / 3 | **0 / 0 / 0 / 0** | 全部收口至编排层 |
| `CameraUniform` 单次上传 | 3,536 B | **1,488 B** | −2,048 B（−57.9%） |
| 无历史消费者帧尾全屏拷贝（`384²` / `1080p` 推算） | 1.13 MiB / 15.82 MiB | **0 B / 0 B** | −100% |
| `fs_skin_guide` 可达函数 / 表达式 / 绑定 | 96 / 9,602 / 31 | **26 / 1,417 / 19** | −73% / −85% / −39% |

### 2. 四大典型场景稳态实测（第 1 帧稳态读数，`1×` 与 `4× MSAA` 一致）

| 场景（国服原包 / 合成回归） | 每帧新建 BG 前 → 后 | 新增管线 | VFX 历史拷贝前 → 后 | TAA 拷贝 | `4×` Scene Resolve |
| --- | --- | ---: | --- | --- | ---: |
| 纯模型 `#30690`（`gear`） | 1 → **0** | 0 | 1,179,648 → **0 B** | 0 B | 1 |
| 水面镜像 + 折射 `0289`（`water`） | 2 → **0** | 0 | 1,179,648 → **0 B** | 0 B | 2 |
| 维斯纳雀斑 + SSS + Dissolve（`face` / `dissolve`） | 1 → **0** | 0 | 1,179,648 → **0 B** | 0 B | 2 |
| WBOIT + 软粒子 + 屏拷（`screen` / `off`） | 3 → **0** | 0 | 1,179,648 → **0 B** | 0 B | 2 |
| 上述叠加 TAA 开启 / 重启（`taa` / `restart`） | 4 → **0** | 0 | 1,179,648 → **0 B** | 1,179,648 B | 2 |

另专门测试了 VFX `-3` 历史消费者“开 → 稳态 → 同尺寸替换深度图 → 关 → 重开”五步序列（`1× / 4×`）：
- 稳态下热路径新建 BindGroup 为 **0**；
- 同尺寸替换深度纹理时 `GenerationCache` 精准捕获句柄变更，仅重建 **1** 个关联 BindGroup；
- 关闭后 `HistoryCopy` 从 `FramePlan` 消失、拷贝归 **0 B**；
- 重开首帧自动补一次透明清屏初始化（`render_passes` 6 → 7），杜绝陈旧残影。

### 3. 逐像素与中间 HDR 零差异验证

四组场景在 `1×` 与 `4× MSAA` 下采集的首帧、稳态帧，以及维斯纳皮肤和 Dissolve 场景额外读回的 **`guide.f32`（皮肤引导 HDR 缓冲）** 与 **`horizontal.f32`（水平扩散 HDR 缓冲）**，共计 **40 份输出文件**：

> **40 / 40 份输出全部 `max = 0, mean = 0`，前后 SHA-256 逐字节完全一致。**

这证明 `FramePlan`、`FrameTarget`、静态噪声表独立绑定以及轻量 `fs_skin_guide` 裁剪路径在像素和中间浮点缓冲层面均实现了**严格无损等价**。

### 4. WebGPU 预算与全量门禁

- **WebGPU 预算零退步**：标准 WebGPU 13 模块 110 入口峰值仍为 `15 采样纹理 / 10 采样器 / 2 存储纹理 / 4 存储缓冲 / 4 组 / 14 插值位置`（全部安全落在 `16 / 16 / 4 / 8 / 4 / 15` 上限内）；Chromium 真实 Dawn/Tint 14 个 WGSL 模块（含原生硬件 Dissolve 变体）编译 **0 错误 0 警告**。
- **全量门禁全绿**：Native / `assembly-audit` / `wasm32` 三项 `cargo check` 通过；workspace 单元测试 **1,907 过 0 败**；RTX Vulkan GPU 测试 **799 过 0 败**（另专项运行 context 7 项 ignored 用例全过）；能力树检查与 Notist 文档检查全过。

## 五、本步边界与下一步

Step 1 把上下文、Pass 编排、热路径缓存和皮肤引导理顺了，但还没有动材质本身的绑定布局：

- 仍保留在役的 Hack：`visibility_words`（阴影/SSAO/风场）、`sphere_pixels`、Tile/Detail 2D 图集、单一 `@group(1)` 和 `flow0/1` 插值槽劫持。
- 下一步将按[重构路线图](README.md)进入 **Step 2 · 五族材质拆分与硬件纹理归位**：有了 Step 0 腾出的采样器和 Step 1 拆干净的 `PipelineCache` 与 `FramePlan`，拆分五个材质族的独立布局与着色器入口将彻底轻装上阵。

---

## 附录：模块索引、新增测试与复现命令

### A.1 新增与核心改动文件速查（提交 `13beeae`）

| 模块 / 文件 | 职责与关键入口 |
| --- | --- |
| `src/render/model/context/resources.rs` | `SharedGpu`（31 字段）、`PipelineCache`（15 字段）、`RenderTargets`（16 字段）、`FrameState`（9 字段） |
| `src/render/model/context/device.rs` | 设备与共享资源初始化（`new_with_msaa`） |
| `src/render/model/context/pipeline_cache.rs` | 按需懒编译管线缓存（`ensure_model_pipeline`、`ensure_vfx_shader` 等） |
| `src/render/model/context/frame_plan.rs` | `Resource` / `Phase` / `FramePlan::build` / `resolve_versions` |
| `src/render/model/context/frame_target.rs` | `FrameExecutionStats`、`GenerationCache` / `BindingCache`、`FrameEncoder`、`FrameTarget` |
| `src/render/model/context/frame.rs` | 87 行 `render_scene_with_vfx_batches` 与 `prepare_frame` / `draw_prepasses` / `draw_post` |
| `src/render/model/context/view.rs` | `draw_view`、`solid_batches`、`draw_transparent_run`（主视角与透明段统一绘制） |
| `src/render/model/context/particles.rs` | `particle_bindings`（接入代际缓存）与 `draw_particles` |
| `shaders/bg_noise.wesl`、`shaders/camera.wesl` | 将 2,048 B `bg_noise_table` 移至 `@group(0) @binding(5)` 静态缓冲 |
| `shaders/main.wesl` | `clip_final_alpha`、`discard_surface_if_clipped`、`fs_skin_guide` 轻量入口 |
| `src/render/model/frame_tests.rs` | 四大场景 RTX Vulkan 回归与历史切换测试 |

### A.2 新增单元测试与 GPU 回归用例

- `render::model::context::frame_plan::tests::last_writer_resolves_each_sampled_version`
- `render::model::context::frame_plan::tests::only_previous_scene_consumers_schedule_history_copy`
- `render::model::context::frame_target::binding_cache_tracks_resource_generations`
- `render::model::wgsl_audit::static_noise_is_separate_from_camera_uploads`
- `render::model::wgsl_audit::skin_guide_excludes_lighting_and_visibility_bindings`
- `render::model::tests::material_optics_tests::frame_tests::frame_plan_retail_model_and_mirror`
- `render::model::tests::material_optics_tests::frame_tests::frame_plan_freckles_and_dissolve`
- `render::model::tests::material_optics_tests::frame_tests::frame_plan_oit_soft_screen_and_temporal_switch`
- `render::model::tests::material_optics_tests::frame_tests::frame_target_rebinds_depth_and_resets_previous_scene`

### A.3 复现命令

```sh
cargo check --locked --workspace
cargo check --locked --features assembly-audit
cargo check --locked --target wasm32-unknown-unknown
cargo test --locked --workspace
node scripts/check-webgpu-wgsl.mjs --deny-warnings
XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests --lib -- \
  frame_tests:: wgsl_audit:: --nocapture --test-threads=1
XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests -- --test-threads=3
```
