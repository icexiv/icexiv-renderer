#import "../_components/audit/lib.not" as audit;
#import "../_components/pele/lib.not" as pele;

# Step 2A · 五族材质拆分与强类型化（设计方案）

> **当前状态**：设计评审中（尚未实施）。本篇先敲定拆分边界、WebGPU 槽位账本与强类型结构，待评审确认后派工实施，并在完成后补回前后实测与逐像素回归结果。

[Step 0](00-gpu-color-table.md) 拆掉了 CPU 烘焙大图，[Step 1](01-context-and-frame-orchestration.md) 把 68 字段上下文和 1,199 行帧主函数理成了 `FramePlan + FrameTarget`。现在，整座渲染器里最后、也是最扭曲架构的一块硬骨头浮到了水面：**全游戏 17 种着色器依然合租在同一个 `@group(1)`、同一个大一统着色器（Ubershader）和同一个 138 字段的 `ModelMaterial` 里。**

Step 2 原本包含“按材质族拆分”和“硬件纹理归位”两大动作。为了控制改动风险并把结构重构与采样算法变化解耦，我们把它拆成两步：

- **本篇（Step 2A）**：只做**纯结构拆分**——按材质族拆开 `@group(1)` 布局、着色器入口、精简 `VertexOutput` 和 `MaterialKind` 强类型枚举，消灭同槽借用和 `flow0/1` 劫持；**不改底层采样算法**，验收红线是全族样本逐像素 `max = 0, mean = 0`。
- **下篇（[Step 2B](02b-hardware-textures.md)）**：吃掉 Step 2A 腾出来的 6～10 个采样纹理槽，把阴影、SSAO、波纹、球图、Tile/Detail 数组、折射和 Dissolve 全部切回 GPU 硬件原生纹理。

#audit.kpi_row(r#"""
[
  ["15 → 2～9", "2A 阶段各材质族采样纹理峰值"],
  ["138 → 枚举", "ModelMaterial 扁平字段收归 MaterialKind"],
  ["14 → 4～12", "按族精简 VertexOutput 插值槽（零 flow 劫持）"],
  ["0 像素差", "2A 验收红线（纯结构解耦，采样语义不变）"]
]
"""#)

## 一、核心概念：为什么 WebGPU 下不能搞“大锅饭材质组”？

WebGPU 采用传统的 **Bindful** 绑定模型：在创建 `PipelineLayout` 时，系统会把所有对片元阶段可见的 `BindGroupLayout` 里的采样纹理加在一起，严格卡死 **`≤ 16` 张采样纹理、`≤ 16` 个采样器、`≤ 15` 个顶点→片元插值槽**。

有人可能会问：**能不能直接用现代图形学的 Bindless（全局纹理大表 + 整数下标采样）一步绕开 16 槽上限？**

现阶段不行，有两个硬现实：
1. **浏览器 WebGPU 正式版尚未开放 Bindless**：虽然 `wgpu` 桌面原生端支持 `TEXTURE_BINDING_ARRAY`，但 W3C 的 `GPUResourceTable` / `bindless` 仍处于规范草案和实验标志阶段，Chrome、Safari、Firefox 正式版都没有向普通网页开放，`wgpu` 编译到 `wasm32` 时明确禁用；而我们的核心宿主是 `icexiv-db` 网页预览。
2. **即便将来有了 Bindless，拆分材质族本身依然值得做**：Bindless 解决不了 15 个顶点插值槽上限、解决不了 138 字段扁平大结构体的维护泥潭，也减轻不了巨型 Ubershader 在 Dawn/Tint 里的编译压力。反过来，先把 `MaterialKind` 和贴图角色理干净，将来一旦浏览器支持 Bindless，切换成表内索引反而水到渠成。

## 二、当前实现卡在哪里？

打开 Step 1 收尾后的代码，所有材质“合租一间房”的代价一目了然：

1. **14 张材质贴图堵死了整个片元预算**：`shaders/bindings.wesl:164–177` 在唯一的 `@group(1)` 里一口气声明了 14 张贴图（通用 5 张 + 次层 3 张 + 面妆 + Multi + Tile 拼图 + Detail 拼图 + 色表索引 + 水晶环境立方），叠加 `@group(3)` 的 `surface_overlay_texture` 后，**`fs_main` 一上来就占满 `15 / 16` 张采样纹理**——哪怕画一根只需要 2 张贴图的光柱，也得把水晶环境球、面妆和装备 Tile 数组全绑上去。
2. **同一个贴图槽轮流扮演四五个角色**：在 `src/render/model/material/bind_groups.rs:985–1145` 里，`secondary_normal_texture` 会随材质类型变成“皱纹法线 / 水面第二波 / BG 第二层法线 / 丝袜底层皮肤法线”；`multi_map_texture` 则轮流充当“丝袜遮罩 / 皱纹遮罩 / Toon 坡道 / 滚动贴图 / 原 Multi”。读代码时单看槽位名根本猜不到里面装的是谁。
3. **顶点 `flow0 / flow1` 被五路劫持**：因为所有材质共用同一个 14 槽的 `VertexOutput`，`shaders/main.wesl:116–147` 不得不把丝袜第二副切线与顶点色、水晶发光与增益、皮肤 6 路皱纹权重与面妆 UV、水体深度全都硬塞进 `flow0 / flow1`，还得在前面写一堆 `if !debug_flow` 防护分支以免弄坏调试视图 26/27。
4. **138 字段扁平结构体 + 1,552 B 巨型 Uniform**：`src/assets/model.rs:746–1035` 的 `ModelMaterial` 堆了 138 个公开扁平字段，上传成 97 个 `vec4`（`1,552 B`）的大杂烩 Uniform，靠负 `w`、`-1` 和浮点枚举在着色器里到处 `if`。不仅容易构造出“既是水晶又是丝袜”的非法状态，每加一个小特性还要横穿加载器、模型、默认值、绑定、WGSL 布局、顶点、采样、着色整整八个文件。

#audit.pipeline_compare(r#"""
{"title":"材质绑定与着色架构对比","subtitle":"现状（大一统 Ubershader）vs Step 2A（五族强类型拆分）","rows":[
  {"name":"改造前（Step 1 基线）","tone":"warn","badge":"单布局 15/16 贴顶","steps":[
    ["hack","1. ModelMaterial 138 扁平字段","靠布尔与魔法哨兵 -1 / 负 w 拼凑材质语义"],
    ["hack","2. 单一 @group(1) 塞 14 张贴图","画光柱也要绑面妆与环境球；同槽最多一槽五用"],
    ["hack","3. 单一 14 槽 VertexOutput","丝袜/水晶/皱纹/面妆/水深全部劫持 flow0/flow1"],
    ["approx","4. 单一 1,552 B 大 Uniform + 巨型片元","所有分支揉在同一入口，没有给硬件纹理留任何余地"]
  ]},
  {"name":"改造后（Step 2A）","tone":"info","badge":"五族独立布局，6～9 槽余量","steps":[
    ["good","1. 强类型 MaterialKind 枚举","公共基础字段 + 按族专用参数，编译期杜绝互斥状态"],
    ["good","2. 按族独立 @group(1) 与精简 Uniform","每张贴图名副其实，零同槽借用，2A 阶段仅用 2～9 槽"],
    ["good","3. 按族声明干净的 VertexOutput","各族只传自己要的 4～12 个插值量，彻底删掉 flow 劫持"],
    ["good","4. 共享公共光照/阴影/裁剪库","着色器按族分入口但不复制核心光照公式，保持按需懒编译"]
  ]}
]}
"""#)

## 三、FFXIV 客户端原包是怎么做的？

反汇编国服 `sqpack/ffxiv/050000` 可以非常清楚地看到，**FFXIV 客户端（DX11，同样没有用 Bindless）从一开始就是按材质族彻底拆开的**：

- 游戏一共划分了 60 个独立 `.shpk` 着色器包：`character.shpk` / `characterlegacy.shpk` 管装备、`characterstockings.shpk` 管丝袜、`characterglass.shpk` 管折射玻璃、`skin.shpk` / `hair.shpk` / `iris.shpk` 管有机体、`bg.shpk` / `bgprop.shpk` 管建筑植被、`water.shpk` / `river.shpk` 管水体、`crystal.shpk` 管水晶、`lightshaft.shpk` 与 `verticalfog.shpk` 管环境特效。
- 每个 `.shpk` 只声明自己真正用到的采样纹理、常量表和顶点语义，常见入口只占用 **6～7 张贴图和 4 个采样器**，从不存在把面妆贴图绑进家具、或者把水深塞进 `flow1.w` 的现象。

我们的目标是把渲染器的材质分层对齐到这种自然的家族边界，同时通过共享公共 WESL 函数库（光照、阴影、覆盖裁剪、ColorTable 解码）避免维护几十份重复着色器。

## 四、Step 2A 改造方案

### 1. 五大材质族映射（以及两个必须单列的子布局）

我们将现有的 17 种 `MaterialShaderFamily` 收归到五大逻辑材质族（`MaterialKind`）。在逐槽核对 WebGPU `16` 纹理硬上限（并提前为 Step 2B 的 6～7 个全局/Dissolve/Overlay 硬件纹理留足位置）时，我们发现**两个很关键的细节**：

- **`CharacterStockings`（丝袜）** 需要 3 张底层皮肤贴图（`underlay_skin_base / normal / mask`），但从不使用 `emissive / specular / multi_map`；
- **`CharacterGlass`（角色玻璃）** 既消费装备的 ColorTable + Tile + Sphere，又要走屏幕折射 `fs_refract`，但从不使用 `specular / multi_map`。如果把 `CharacterGlass`、`Water`、`Crystal` 硬揉进同一个 `@group(1)`，Step 2B 时合计贴图会飙到 `18 > 16` 直接爆仓。

因此，逻辑上保持清晰的**五大材质族**，GPU 绑定布局层面给 `Stockings` 和 `CharacterGlass` 各自配一个极轻的专用子布局，从而同时实现 **“零同槽借用”** 与 **“为 Step 2B 精确预留 100% 合法预算”**：

#pele.diagram(r#"""
flowchart TB
    shpk["17 种 FFXIV MaterialShaderFamily"]

    f1["1. CharacterPbr<br/>character / legacy / inc / scroll /<br/>reflection / transparency / tattoo / occlusion / unknown"]
    f1s["1b. Stockings 子布局<br/>characterstockings（底层皮肤 3 图显式独立）"]
    f2["2. CharacterOrganic<br/>skin / hair / iris"]
    f3["3. EnvironmentBg<br/>bg / bgcolorchange / bgprop / bgcrestchange / bguvscroll"]
    f4w["4a. Optical · Water<br/>water / river（折射 + 镜像）"]
    f4g["4b. Optical · CharacterGlass<br/>characterglass（ColorTable + 折射）"]
    f4c["4c. Optical · Crystal<br/>crystal（环境立方图）"]
    f5["5. Special<br/>lightshaft / verticalfog"]

    shared["共享公共 WESL 库（零代码复制）<br/>lighting / shading / visibility / color_table / dissolve / clip"]

    shpk --> f1
    shpk --> f1s
    shpk --> f2
    shpk --> f3
    shpk --> f4w
    shpk --> f4g
    shpk --> f4c
    shpk --> f5

    f1 & f1s & f2 & f3 & f4w & f4g & f4c --> shared
"""#)

### 2. 各族显式贴图与 `VertexOutput` 预算设计（Step 2A 阶段）

下表列出 Step 2A 完成后每个布局的显式绑定与插值槽（`2A` 阶段暂保持既有 `visibility_words`、`sphere_pixels`、`tile/detail` 拼图和折射 StorageTexture，因此全局/Dissolve 暂占 `0` 个片元采样纹理，Overlay 占 `1` 个）：

| 材质布局 | `@group(1)` 显式采样纹理（全部名副其实） | 2A 材质槽 / 总槽 | 独立 Uniform & 特殊缓冲 | `VertexOutput` 槽数 |
| --- | --- | :---: | --- | :---: |
| **`CharacterPbr`** | `base`, `normal`, `mask`, `emissive`, `specular`, `multi_map`, `color_table_index`, `tile_pair` | **8 / 9** | `CharacterPbrUniform` + `color_table` (4 KiB) + `crest_words` + `sphere_pixels` *(2B 迁出)* | **9 / 15** |
| **`CharacterStockings`** | `base`, `normal`, `mask`, `color_table_index`, `tile_pair`, `underlay_base`, `underlay_normal`, `underlay_mask` | **8 / 9** | `StockingsUniform` + `color_table` + `sphere_pixels` *(2B 迁出)* | **11 / 15**（显式 `underlay_frame` / `underlay_color`，零 `flow` 劫持） |
| **`CharacterOrganic`** | `base`, `normal`, `mask`, `emissive`, `face_decal`, `wrinkle_normal`, `wrinkle_mask`, `tile_pair` | **8 / 9** | `OrganicUniform`（无 ColorTable、无 Sphere、无 Crest） | **10 / 15**（显式 `face_paint_uv` 与 `wrinkle_weights`，零 `flow` 劫持） |
| **`EnvironmentBg`** | `base`, `normal`, `specular`, `emissive`, `secondary_base`, `secondary_normal`, `secondary_specular`, `detail_pair` | **8 / 9** | `BgUniform`（无 ColorTable、无 Sphere、无面妆） | **12 / 15**（显式双层法线/副切线/顶点色） |
| **`Optical · Water`** | `base`, `normal`, `secondary_normal` | **3 / 4** | `WaterUniform` + 折射快照 *(2B 迁为采样纹理)* | **9 / 15**（显式 `water_column`，零 `flow1.w` 劫持） |
| **`Optical · Glass`** | `base`, `normal`, `mask`, `emissive`, `color_table_index`, `tile_pair` | **6 / 7** | `GlassUniform` + `color_table` + `sphere_pixels` *(2B 迁出)* | **9 / 15** |
| **`Optical · Crystal`** | `base`, `normal`, `mask`, `emissive`, `specular`, `environment_cube` | **6 / 7** | `CrystalUniform` | **9 / 15**（显式 `crystal_emission` / `gain`，零 `flow` 劫持） |
| **`Special · LightShaft`** | `base`, `secondary_base` | **2 / 3** | `LightShaftUniform` | **4 / 15** |

*(注：`verticalfog.shpk` 已有独立的轻量着色器 `vertical_fog.wesl`，在 `MaterialKind::Special(SpecialMaterial::VerticalFog)` 中自然收口即可。)*

### 3. `ModelMaterial` 强类型枚举化（消灭 138 字段大杂烩）

在 Rust 资产与渲染边界，把 `ModelMaterial` 拆成**公共表面基础字段** + **强类型 `MaterialKind` 枚举**：

- **公共基础字段**：材质名、透明/裁剪/双面模式、基础纹理引用（`base_color` / `normal`）、基础 UV 源与滚动掩码、alpha 阈值等真正跨材质通用的属性；
- **按族枚举 `MaterialKind`**：
  - `CharacterPbr(CharacterPbrParams)`（内含 ColorTable、Tile/Sphere 参数、角色子着色器变体、丝袜底层参数等）
  - `CharacterOrganic(OrganicParams)`（区分 `Skin` 皱纹/面妆/SSS、`Hair` 各向异性、`Iris` 眼白/角膜环）
  - `EnvironmentBg(BgParams)`（双层混合、BG 随机噪声层、Detail 数组、风动/波纹模式）
  - `Optical(OpticalParams)`（区分 `Water`、`CharacterGlass`、`Crystal`）
  - `Special(SpecialParams)`（区分 `LightShaft`、`VerticalFog`）

序列化兼容性策略：对外公开资产 JSON/二进制协议如有历史字段依赖，保留兼容反序列化层映射到新的 `MaterialKind`，不破坏外部工具和现有快照。

### 4. 如何保住 Debug 模式 26 / 27（`debug_flow`）与管线懒编译？

- **彻底移除生产路径里的 `!debug_flow` 补丁**：生产材质的 `VertexOutput` 不再携带原始 `flow0 / flow1`。仅当用户显式开启调试模式（`camera.options.w > 0.5`）时，路由到专用的轻量 debug 管线入口（按需懒编译，携带完整 `VertexInput` 调试输出），平时零插值槽开销、零分支污染。
- **管线按族懒编译**：在 Step 1 拆出来的 `PipelineCache` 里，把 `ModelPipelineKey` 扩展为按 `MaterialLayoutKind` 索引；只有当前场景真出现了水体或水晶，才编译对应家族的着色器模块与管线，**纯装备预览首帧不编译任何 BG / 水体 / 水晶管线**。
- **共享 WESL 核心，避免代码膨胀**：通过 WESL 模块化组合，各族只写几十行的“输入解包 + 调用公共光照/输出”薄壳，核心 PBR、阴影、颜色表、裁剪、雾逻辑依然只有一份真源。

## 五、Step 2A 验收标准（实施后补齐实测数据）

Step 2A 落地时必须满足以下硬门槛：

1. **逐像素严格零回退**：在 RTX 4070 Ti SUPER Vulkan 上覆盖全部 8 类材质布局的国服原包样本（装备 `#30690` / `e6220` / `d1015`、丝袜样本、维斯纳皮肤 `c0801f0209` + 头发 + 虹膜、双层 BG 与庭具 `0117`、水体 `0289`、角色玻璃、水晶家具、光柱与垂直雾）在 `1× / 4× MSAA` 下对照 Step 1 基线（`e323945`），全部 **`max = 0, mean = 0`**，SHA-256 逐字节一致。
2. **结构与预算指标**：
   - 确认所有材质布局在 `2A` 阶段总采样纹理 `≤ 9 / 16`、插值槽 `≤ 12 / 15`；
   - 统计各族独立 Uniform 体积（对比旧 `1,552 B`）与首帧按需编译管线数；
   - 确认 `shaders/main.wesl` 中 `flow0/1` 劫持分支与 `bind_groups.rs` 中的同槽多义借用清零。
3. **全量门禁**：Native / `assembly-audit` / `wasm32` 检查、workspace 全部单测、RTX Vulkan GPU 回归全绿、真实 Chromium WebGPU（Dawn/Tint）所有编译产出 WGSL 模块 **0 错误 0 警告**。
