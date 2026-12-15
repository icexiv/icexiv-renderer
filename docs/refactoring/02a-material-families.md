#import "../_components/audit/lib.not" as audit;
#import "../_components/pele/lib.not" as pele;

# Step 2A · 五族材质拆分与强类型化

[Step 0](00-gpu-color-table.md) 拆掉了 CPU 烘焙大图，[Step 1](01-context-and-frame-orchestration.md) 把 68 字段上下文和 1,199 行帧主函数理成了 `FramePlan + FrameTarget`。但整座渲染器里最扭曲架构的一块硬骨头还没拔掉：**全游戏 17 种着色器依然合租在同一个 `@group(1)`、同一个大一统着色器（Ubershader）和同一个 138 字段的 `ModelMaterial` 里。**

为了把结构重构与采样算法变化彻底解耦，我们把 Step 2 拆成两步：

- **本篇（Step 2A，已完成）**：只做**纯结构拆分**——按材质族拆开 `@group(1)` 布局、按族生成精简 `VertexOutput` 与 Uniform、用 `MaterialKind` 强类型视图收拢 `ModelMaterial`，消灭全部同槽借用和 `flow0/1` 劫持；**不改底层采样算法**，确保全族样本逐像素严格零差异。
- **下篇（[Step 2B](02b-hardware-textures.md)）**：吃掉 Step 2A 腾出来的 7～13 个硬件纹理槽，把阴影、SSAO、波纹、球图、Tile/Detail 数组、折射和 Dissolve 全部切回 GPU 硬件原生纹理。

#audit.kpi_row(r#"""
[
  ["15 → 2～9", "2A 各材质族采样纹理峰值（默认 WebGPU）"],
  ["138 → 40", "ModelMaterial 顶层公开字段数"],
  ["1,520 → 848 B", "代表材质 Uniform 瘦身（最小 112 B）"],
  ["46 / 46 零差异", "全族 1×/4× RGBA 逐字节 SHA-256 一致"]
]
"""#)

## 一、核心概念：为什么 WebGPU 下不能搞“大锅饭材质组”？

WebGPU 采用传统的 **Bindful** 绑定模型：在创建 `PipelineLayout` 时，系统会把所有对片元阶段可见的 `BindGroupLayout` 里的采样纹理加在一起，严格卡死 **`≤ 16` 张采样纹理、`≤ 16` 个采样器、`≤ 15` 个顶点→片元插值槽**。

为什么不直接用现代图形学的 **Bindless**（全局纹理大表 + 整数下标采样）一步绕开 16 槽上限？有两个硬现实：

1. **浏览器 WebGPU 正式版尚未开放 Bindless**：虽然 `wgpu` 桌面原生端支持 `TEXTURE_BINDING_ARRAY`，但 W3C 的 `GPUResourceTable` / `bindless` 仍停留在规范草案和实验标志阶段，Chrome、Safari、Firefox 正式版都没有向普通网页开放，`wgpu` 编译到 `wasm32` 时明确禁用；而我们的核心宿主是 `icexiv-db` 网页预览。
2. **即便将来有了 Bindless，拆分材质族依然值得做**：Bindless 解决不了 15 个顶点插值槽上限、解决不了 138 字段扁平大结构体的维护泥潭，也减轻不了巨型 Ubershader 在 Dawn/Tint 里的编译压力。反过来，先把 `MaterialKind` 和贴图角色理干净，将来一旦浏览器支持 Bindless，切换成表内索引反而水到渠成。

## 二、改造前卡在哪里？

以 Step 1 之后的 `a14eadd` 为基线，所有材质“合租一间房”的代价集中在四处：

1. **14 张材质贴图堵死了整个片元预算**：唯一的 `@group(1)` 一口气声明了 14 张贴图，叠加 `@group(3)` 的 `surface_overlay_texture` 后，**`fs_main` 一上来就占满 `15 / 16` 张采样纹理**——哪怕画一根只需要 2 张贴图的光柱，也要把水晶环境球、面妆和装备 Tile 数组全绑上去。
2. **同一个贴图槽轮流扮演四五个角色**：`secondary_normal_texture` 会随材质类型变成“皱纹法线 / 水面第二波 / BG 第二层法线 / 丝袜底层皮肤法线”；`multi_map_texture` 轮流充当“丝袜遮罩 / 皱纹遮罩 / Toon 坡道 / 滚动贴图 / 原 Multi”。单看槽位名根本猜不到里面装的是谁。
3. **顶点 `flow0 / flow1` 被五路劫持**：因为所有材质共用同一个 14 槽 `VertexOutput`，丝袜第二副切线与顶点色、水晶发光与增益、皮肤 6 路皱纹权重与面妆 UV、水体深度全都硬塞进 `flow0 / flow1`，还得在前面写一堆 `if !debug_flow` 防护分支以免弄坏调试视图 26/27。
4. **138 字段扁平结构体 + 1,520 B 巨型 Uniform**：`ModelMaterial` 平铺了 138 个公开字段，上传成 95 个 `vec4`（Naga 实测基线 `Material.span = 1,520 B`）的大杂烩 Uniform，靠魔法 `-1`、负 `w` 和浮点枚举在着色器里到处 `if`，每加一个小特性就要横穿八个文件。

#audit.pipeline_compare(r#"""
{"title":"材质绑定与着色架构对比","subtitle":"基线 a14eadd vs Step 2A（a07b22d）","rows":[
  {"name":"改造前（a14eadd）","tone":"warn","badge":"单布局 15/16 贴顶","steps":[
    ["hack","1. ModelMaterial 138 扁平字段","靠布尔与魔法哨兵 -1 / 负 w 拼凑材质语义"],
    ["hack","2. 单一 @group(1) 塞 14 张贴图","画光柱也要绑面妆与环境球；同槽最多一槽五用"],
    ["hack","3. 单一 14 槽 VertexOutput","丝袜/水晶/皱纹/面妆/水深全部劫持 flow0/flow1"],
    ["approx","4. 1,520 B 大 Uniform + 9,587 表达式巨型片元","所有分支揉在同一入口，没有给硬件纹理留任何余地"]
  ]},
  {"name":"改造后（Step 2A · a07b22d）","tone":"info","badge":"五族独立布局，最多 9/16 槽","steps":[
    ["good","1. 顶层瘦至 40 字段 + MaterialKind 强类型视图","按包名派生互斥借用视图，保持平铺 JSON 兼容"],
    ["good","2. 五族展开为 16 个零借用绑定配置 + 独立雾通道","35 个显式绑定号各司其职，默认 WebGPU 峰值 2～9 槽"],
    ["good","3. 按族声明 4～12 槽干净 VertexOutput","生产路径零 flow 劫持，调试 26/27 走独立按需模块"],
    ["good","4. build.rs 自动同步 WGSL 与 Rust Uniform ABI","Uniform 缩至 848～1,024 B（雾 112 B），单装备仅编译 1 模块"]
  ]}
]}
"""#)

## 三、FFXIV 客户端原包是怎么做的？

反汇编国服 `sqpack/ffxiv/050000` 可以非常清楚地看到，**FFXIV 客户端（DX11，同样没有用 Bindless）从一开始就是按材质族彻底拆开的**：

- 游戏划分了 60 个独立 `.shpk` 着色器包：`character` / `characterlegacy` 管装备、`characterstockings` 管丝袜、`characterglass` 管折射玻璃、`skin` / `hair` / `iris` 管有机体、`bg` / `bgprop` 管建筑植被、`water` / `river` 管水体、`crystal` 管水晶、`lightshaft` 与 `verticalfog` 管环境特效。
- 每个 `.shpk` 只声明自己真正用到的采样纹理、常量表和顶点语义，常见入口只占用 **6～7 张贴图和 4 个采样器**，从不存在把面妆贴图绑进家具、或者把水深塞进 `flow1.w` 的现象。

## 四、Step 2A 的实现设计

### 1. 五族逻辑拆分与零借用绑定配置

为了在**任何材质里都绝不把两种语义塞进同一个 binding**，我们在五大逻辑材质族（`MaterialKind`）下进一步把 `CharacterPbr`、`CharacterOrganic`、`EnvironmentBg` 与 `Optical` 的专用贴图各自分槽（如 `underlay_base/normal/mask`、`wrinkle_normal/mask`、`whitecap_texture`、`toon_ramp`、`scroll_catchlight`、`aura_auxiliary`、`iris_reflection`、`housing_crest`、`reflection_catchlight` 全部拥有唯一绑定号），最终映射为 **16 个编译配置 + 1 个独立的 `VerticalFog` 通道**。

#pele.diagram(r#"""
flowchart TB
    shpk["17 种 FFXIV MaterialShaderFamily"]

    f1["1. CharacterPbr（6 配置 + Stockings）<br/>Multi / Toon / Scroll / Tattoo / Aura / Reflection / Stockings"]
    f2["2. CharacterOrganic（3 配置）<br/>Paint（面妆+皱纹）/ Aura / Iris（虹膜反射）"]
    f3["3. EnvironmentBg（2 配置）<br/>Secondary（双层 BG）/ Crest（房屋纹章）"]
    f4["4. Optical（3 配置）<br/>Water（含白浪）/ Glass（含色表）/ Crystal（含环境立方）"]
    f5["5. Special（2 通道）<br/>LightShaft（2 槽）/ VerticalFog（独立通道）"]

    shared["共享公共 WESL 库 + build.rs 同步生成的 Rust Uniform ABI<br/>运行时 OnceLock 按需懒编译，纯装备 #30690 仅创建 1 个模块"]

    shpk --> f1 & f2 & f3 & f4 & f5
    f1 & f2 & f3 & f4 --> shared
"""#)

实现中抓到了两处比设计初稿更精细的原包实情：
- **`water` / `river` 的原包白浪贴图**：单独给了显式 `binding 28`（`whitecap_texture`），使 `OpticalWater` 在 2A 为 `4 + 1 = 5` 槽，Step 2B 满配也只需 `11 / 16` 槽；
- **`iris` 的虹膜反射**：保留原包的固定层反射查找，单列 `binding 32`（`iris_reflection`），让 `skin` 和 `hair` 完全不碰反射缓冲，整个 `CharacterOrganic` 彻底摆脱 `color_table`、`crest_words` 与 `sphere_pixels`。

### 2. `build.rs` 自动生成配对的 WESL 配置与 Rust Uniform 打包器

以前手工维护一套 1,520 B 的大 Uniform 已经很容易漂移，拆成十几个按族精简的 Uniform 后，如果手写对齐必然灾难频发。因此 Step 2A 在 `build.rs` 中统一驱动生成 **WESL 布局变体与对应的 Rust Uniform 打包代码**，保证每个字段的字节偏移在编译期天然一致。

运行时由 `OnceLock` 按需创建 `wgpu::ShaderModule`，`PipelineCache` 按 `MaterialLayoutKind` 懒编译管线——实测渲染纯装备 `#30690`（`1×` 与 `4×` 两个采样档）时，全程只创建了 **`CharacterPbr(Aura)` 这 1 个生产着色器模块和 1 条模型管线**，没有任何 BG / 水体 / 水晶 / 光柱模块被触碰。

### 3. `ModelMaterial` 瘦身与 `MaterialKind` 强类型视图

- `ModelMaterial` 顶层公开字段从 **138 个压到 40 个**（通用基础字段 + 1 个 `package: MaterialPackageFields` 承载 99 个包专用参数）；
- 渲染绑定层统一通过 `material.kind()` 读取按包名派生的**互斥强类型借用视图 `MaterialKind`**，不再用 `-1` / 负 `w` 猜材质类型；
- 对外资产 JSON 序列化保持原有平铺 `camelCase` 兼容，单字段读写通过 `Deref / DerefMut` 保留兼容（仅整体结构体字面量构造迁移至显式 `package`）。

### 4. 生产 `VertexOutput` 彻底告别 `flow0 / flow1` 劫持

所有生产入口的 `VertexOutput` 不再包含 `flow0 / flow1`，全部换成了名副其实的语义插值量（例如 `underlay_frame` / `underlay_color`、`wrinkle_weights` / `face_paint_uv`、`water_column`、`crystal_emission` / `crystal_gain`），`SpecialLightShaft` 精简到仅 **4** 个插值量。调试视图（含模式 26/27 `debug_flow`）抽离到独立按需编译的调试模块，通过 `debug_attribute` 读取原始顶点输入，生产代码零分支污染。

## 五、实测收益与 46 帧零差异验收

全部数据在 **RTX 4070 Ti SUPER（Vulkan，驱动 `620.85.02`，`384 × 384 Rgba8UnormSrgb`，`1×` 与 `4× MSAA`）** 上对照基线 `a14eadd` 独立采集。

### 1. 各材质布局资源、Uniform 与 Naga 复杂度实测总表

| 材质布局配置 | 主入口 | `@group(1)` 纹理 | FS 总纹理 | 采样器 | 插值槽 | Uniform 体积（较 1,520 B） | Naga 函数 / 表达式 | Step 2B 上界 |
| --- | --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| *基线 `a14eadd`* | *`fs_main` / `fs_refract`* | *14* | *15* | *6* | *14* | *1,520 B* | *98 / 9,587（折射 10,101）* | *—* |
| `CharacterPbr` (Multi / Toon / Aura / Reflection) | `fs_main` | 8 | **9** | 5 | **10** | **848 B**（−44%） | 82 / 6,294–6,359 | **16 / 16** |
| `CharacterPbr` (Scroll / Tattoo) | `fs_main` | 8 | **9** | 5–6 | **10** | **880 B**（−42%） | 82–84 / 6,469–6,552 | **16 / 16** |
| `CharacterStockings` | `fs_main` | 8 | **9** | 5 | **11** | **864 B**（−43%） | 79 / 6,411 | **16 / 16** |
| `CharacterOrganic` (Paint / Aura) | `fs_main` | 8 | **9** | 5–6 | **12** | **1,024 B**（−33%） | 76 / 6,019–6,057 | **15 / 16** |
| `CharacterOrganic` (Iris) | `fs_main` | 5 | **6** | 5 | **12** | **1,024 B**（−33%） | 77 / 6,099 | **13 / 16** |
| `EnvironmentBg` (Secondary / Crest) | `fs_main` | 8 | **9** | 5 | **12** | **976 B**（−36%） | 81 / 6,180 | **15 / 16** |
| `OpticalWater` | `fs_refract` | 4 | **5** | 3 | **11** | **1,008 B**（−34%） | 76 / 6,810 | **11 / 16** |
| `OpticalGlass` | `fs_refract` | 6 | **7** | 5 | **9** | **864 B**（−43%） | 81 / 6,691 | **15 / 16** |
| `OpticalCrystal` | `fs_main` | 6 | **7** | 3 | **11** | **864 B**（−43%） | 73 / 5,460 | **12 / 16** |
| `SpecialLightShaft` | `fs_lightshaft` | 2 | **2** | 2 | **4** | **912 B**（−40%） | 5 / **151** | **8 / 16** |
| `VerticalFog` | `fs_vertical_fog` | 1 | **2** | 1 | **4** | **112 B**（−93%） | 4 / **519** | 独立 |

#audit.score_bars(r#"""
{"title":"Step 2A 代表材质片元表达式数削减幅度（对比基线 fs_main 9,587）","subtitle":"Naga 入口静态可达表达式统计","rows":[
  ["OpticalCrystal（9,587 → 5,460）",43,"green","削减"],
  ["CharacterOrganic（9,587 → 6,019）",37,"green","削减"],
  ["EnvironmentBg（9,587 → 6,180）",35,"blue","削减"],
  ["CharacterPbr（9,587 → 6,294）",34,"blue","削减"],
  ["OpticalWater（10,101 → 6,810）",33,"blue","削减"]
]}
"""#)

### 2. 全家族 46 张 RGBA 逐字节零差异验收

本次覆盖了 19 组国服原包及调试场景（装备 `#30690` / `e6220` / `d1015`、丝袜 `c1401 e0170`、维斯纳皮肤 `c0801f0209` + Dissolve + SSS、头发 `h0001`、虹膜 `f0001`、双层 BG `tree` / `bgprop 0117` / `detail 0072 & 0105`、水面 `0289`、角色玻璃 `e6259`、水晶 `0022`、光柱 `s1d4_u2_shaf1`、垂直雾 `r2d1 0098`、以及 `flow26` / `flow27` 调试视图）在 `1×` 与 `4× MSAA` 下的全部最终输出与首帧，共计 **46 张 `384 × 384` RGBA8 图像**：

> **46 / 46 张最终图像全部 `max = 0, mean = 0`，前后 SHA-256 逐字节完全一致。**

*(附加诊断：在 8 张 `RGBA16Float` 的皮肤 SSS 中间浮点缓冲中，全部 4 张 `guide` 缓冲逐字节零差异；4 张 `horizontal` 中间缓冲仅在 589,824 个分量里的单个蓝色分量出现 1 个半精度舍入单位差异 `0.246338 → 0.246216`，对最终 sRGB 画面零影响。)*

### 3. 全量门禁与 2A 暂留边界

- **全量门禁全绿**：Native / `assembly-audit` / `wasm32` 三项检查通过；workspace 单测 **1,909 过 0 败**；RTX Vulkan GPU 测试 **802 过 0 败**；**Chromium 真实 WebGPU（Dawn/Tint）全量 77 个 WGSL 模块（16 配置 × 生产/调试 × 双轨 Dissolve = 64 模型模块 + 13 其余模块）0 错误 0 警告**；能力树与 Notist 检查全过。
- **留待 [Step 2B](02b-hardware-textures.md) 清算的尾巴**：本步按约定保留了既有的双轨 Dissolve（桌面原生硬件 Dissolve 变体此时为 `11` 槽）、`visibility_words`、`sphere_pixels`、`tile/detail` 2D 拼图与折射 `StorageTexture`；进入 Step 2B 统一硬件纹理后，64 个模型模块也将同步减半为 32 个，彻底终结全部软件采样 Hack。

---

## 附录：关键代码索引与复现命令（提交 `a07b22d`）

- **资产与强类型枚举**：`src/assets/model.rs`（`ModelMaterial`、`MaterialPackageFields`、`MaterialKind`、`kind()` 与 `flat_material_json_roundtrips_with_one_active_kind`）
- **布局与绑定生成**：`src/render/model/material/layout.rs`（`MaterialLayoutKind` 与 35 个显式绑定号）、`src/render/model/material/bind_groups.rs`、`build.rs`（自动同步生成 WESL 变体与 Rust Uniform 打包器）
- **着色器与懒编译**：`shaders/bindings.wesl`、`shaders/main.wesl`、`shaders/shading.wesl`、`shaders/surface.wesl`、`src/render/model/context/pipeline_cache.rs`
- **新增审计与 GPU 回归**：
  - `render::model::wgsl_audit::material_layout_budgets_and_semantic_varyings`
  - `render::model::tests::material_optics_tests::frame_tests::retail_material_families_1x_4x`
  - `assets::model::tests::flat_material_json_roundtrips_with_one_active_kind`

```sh
cargo check --locked --workspace
cargo check --locked --features assembly-audit
cargo check --locked --target wasm32-unknown-unknown
cargo test --locked --workspace
node scripts/check-webgpu-wgsl.mjs --deny-warnings
XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests -- --test-threads=3
```
