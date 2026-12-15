#import "../_components/audit/lib.not" as audit;
#import "../_components/pele/lib.not" as pele;

# Step 2B · 硬件纹理归位与消灭软件采样 Hack（设计方案）

> **当前状态**：设计评审中（依赖 [Step 2A](02a-material-families.md) 腾出的纹理槽位；实测收益与视觉对照图将在实施完成后补齐）。

[Step 2A](02a-material-families.md) 把全游戏 17 种着色器按家族拆开之后，每个材质布局的采样纹理从 `15 / 16` 骤降到了 `2～9 / 16`，WebGPU 16 槽预算里一下子空出了 **7～13 个硬件纹理槽**。

Step 2B 就是把这笔辛苦腾出来的红利彻底兑现：**一口气删掉渲染器里最后 5 个因为没槽位而被迫手写的软件采样 Hack，让阴影、SSAO、植被波纹、球面环境图、Tile/Detail 多层数组、屏幕折射/镜像和 Dissolve 全部回归 GPU 硬件原生纹理单元——并顺手把原生和 WebGPU 统一为同一套着色器。**

#audit.kpi_row(r#"""
[
  ["5 → 0", "软件手写纹理采样 Hack 全部清零"],
  ["0 B", "彻底删除阴影 / SSAO / 波纹每帧回拷 Buffer"],
  ["双轨 → 单轨", "退役 17 纹理原生 Dissolve 变体，WebGPU 与原生合一"],
  ["≤ 16 / 16", "满配硬件纹理下全族严格守住 WebGPU 上限"]
]
"""#)

## 一、核心概念：GPU 硬件纹理单元比“手写数组采样”强在哪？

现代显卡里有一整块专门用来伺候贴图的硬件电路（Texture Mapping Unit，TMU）。我们之前因为 16 个槽位爆满，被迫把贴图数据塞进 `array<f32>` / `array<u32>` / `StorageTexture` 里在着色器里手写采样，相当于**自己用 ALU 算术指令去山寨显卡白送的专用硬件**：

1. **硬件双线性 / 三线性过滤 + Mipmap**：显卡一条 `textureSample` 指令就能自动算屏幕导数、选 Mip 层级并完成三线性插值，既快又抗锯齿；手写 `array<u32>` 读取不仅要四次访存 + 手动解包，还没有 Mipmap，远处和斜视角容易闪烁。
2. **硬件深度比较 PCF（`texture_depth_2d_array` + `sampler_comparison`）**：阴影图直接以深度纹理绑定，一条 `textureSampleCompare` 交给硬件完成深度对比和插值，不用先把深度图拷成浮点数组再自己写比较逻辑。
3. **原生多层纹理数组（`texture_2d_array<f32>`）**：硬件天然把每一层隔离开，每层各自享受完整的 `repeat` 寻址、Mipmap 和各向异性过滤——再也不用把几十张小图强拼成一张 2D 大图集，然后为了防止层与层之间渗色而手算梯度的导数偏移。
4. **零纹理→Buffer 回拷**：以前渲染完阴影和 SSAO，还要多一步 `copy_texture_to_buffer` 把它们搬进一维 Storage Buffer；硬件纹理归位后，渲染出来的纹理下一秒直接绑给片元采样，省掉整段拷贝与同步。

## 二、现状清点：要连根拔掉的 5 个软件替代 Hack

#audit.pipeline_compare(r#"""
{"title":"渲染器资源采样方式对比","subtitle":"改造前（软件模拟 Hack）vs Step 2B（GPU 硬件原生纹理）","rows":[
  {"name":"改造前（Step 2A 基线）","tone":"warn","badge":"5 处软件手写采样","steps":[
    ["hack","1. visibility_words 一维大数组","方向光阴影 + 点光四面体阴影 + SSAO + 波纹场全拷进 array<f32> 手算"],
    ["hack","2. sphere_pixels 手写双线性","球面环境数组塞进 array<u32>，每次 4 次 unpack + 手写插值，无 Mipmap"],
    ["hack","3. tile / detail 2D 大图集","4 张数组硬拼成 2 张 2D 拼图，手算梯度且被迫用 nearest_repeat"],
    ["hack","4. refraction_color 只读 StorageTexture","折射与水面平面镜像全部手写 4 点 textureLoad 双线性插值"],
    ["hack","5. 双轨 Dissolve（软件循环 + 原生特供版）","WebGPU 借槽或手写各向异性循环；原生额外编译 17 纹理变体"]
  ]},
  {"name":"改造后（Step 2B）","tone":"info","badge":"全链路硬件纹理归位","steps":[
    ["good","1. 原生深度阴影数组 + SSAO 纹理 + 顶点波纹图","零 Buffer 回拷，硬件深度比较 PCF，波纹仅绑顶点（0 片元槽）"],
    ["good","2. 原生 sphere_array（texture_2d_array）","一行 textureSample 硬件过滤 + Mipmap，彻底删除 sphere_pixels"],
    ["good","3. 拆回 4 张原生 tile / detail 纹理数组","硬件独立每层 repeat 与 Mipmap，删掉拼图和 pair_atlas_coordinates"],
    ["good","4. refraction_color 升级采样 texture_2d_array","平面镜像 1 次硬件采样，折射保留精确深度防渗色"],
    ["good","5. 统一 @group(2) 硬件 Dissolve","彻底删除 dissolve_texels、dissolve_slots 与多余原生变体"]
  ]}
]}
"""#)

五个 Hack 的现状代码位置与具体包袱如下：

1. **`visibility_words`（`shaders/visibility.wesl`、`shaders/point_shadow.wesl`、`shaders/main.wesl:35–62`）**
   - 方向光 2-CSM、2 盏点光的 4 层四面体阴影图、SSAO 遮蔽+深度，以及 `bgprop` 植被动态波纹场，全部拼在 `@group(0) @binding(2)` 的一维 `array<f32>` 里，靠 `camera.visibility_layout` 和 `camera.material_optics.z` 里的浮点字偏移手工寻址。每帧渲染完阴影和 SSAO 都必须额外拷贝进 Buffer，修改任意一段都要三端同步改偏移。
2. **`sphere_pixels`（`shaders/shading.wesl:125–135`、`shaders/surface.wesl:282–300`）**
   - 装备与丝袜的球面反射数组存成 `array<u32>`，两处着色代码分别手写 4 次 `unpack4x8unorm` + 双线性插值（一处 clamp、一处 wrap），缺少硬件 Mipmap。
3. **`tile_array_pair` / `detail_array_pair`（`shaders/arrays.wesl:73–104`、`src/render/model/material/bind_groups.rs:168–176`）**
   - 把原本独立的 Tile（Normal + ORB）和 Detail（Diffuse + Normal）4 张多层数组硬拼成 2 张“左右分栏、纵向堆层”的 2D 图集。为了防止相邻层串色，着色器被迫用 `nearest_repeat` 搭配手写 `pair_atlas_coordinates` 与 `textureSampleGrad`。
4. **`refraction_color` 只读 `StorageTexture`（`shaders/refraction.wesl:10–90, 270–276`）**
   - 屏幕折射和平面镜像被塞进了 `@group(0) @binding(3)` 的只读 `texture_storage_2d_array<rgba16float, read>`，导致连**本来完全不需要深度拒绝的水面平面镜像（第 1 层）**都得自己写 4 次 `textureLoad` 手算双线性插值。
5. **双轨 Dissolve（`shaders/dissolve_texture.wesl:11–113`、`src/render/model/dissolve.rs`）**
   - WebGPU 路径下，Dissolve 先尝试偷借材质空闲的 Tile / Detail / Multi 槽，借不到就退化为读取 `dissolve_texels: array<u32>` 在着色器里跑手写各向异性采样循环；桌面原生端则为了避免软件循环，又额外编译和维护了一套 17 纹理的 `model_hardware_dissolve.wgsl` 变体。

## 三、FFXIV 客户端原包是怎么做的？

国服 `ffxiv_dx11.exe` 与 `050000` 着色器包里，上述五项全部走标准 DX11 硬件纹理：
- 级联阴影和全向点光阴影直接以深度纹理硬件比较采样；
- Tile、Detail 和 Sphere 全部使用原生多层纹理/硬件过滤与 Mipmap；
- 折射背景与平面反射直接走硬件采样纹理；
- Dissolve 的噪声图与扭曲图直接绑定为两张普通 2D 纹理，用硬件 `SampleBias` 完成过滤。

也就是说，Step 2B 做的不是发明新算法，而是**把之前迫于槽位压力写的“软件山寨层”全部拆掉，还原回最朴素的 GPU 原生用法**。

## 四、Step 2B 改造方案与严密的 WebGPU 16 槽核验

### 1. 全局与四组绑定全景

#pele.diagram(r#"""
flowchart TB
    g0["@group(0) 场景全局（片元 3 槽 / 折射版 4 槽）<br/>camera · bg_noise_table · dir_shadow_array (depth)<br/>point_shadow_array (depth) · ssao_tex · cmp_sampler<br/>[仅顶点] bg_wave_tex (0 片元槽)<br/>[仅折射] refraction_color (2d_array) + refraction_depth (rg32uint)"]
    g1["@group(1) 五族材质（每族严格 ≤ 10 槽）<br/>各自绑定原生 tile_normal/orb_array、sphere_array、<br/>detail_diffuse/normal_array、environment_cube 等"]
    g2["@group(2) 实例与统一硬件 Dissolve（片元 2 槽）<br/>joint_data · dissolve_uniform<br/>dissolve_noise (2d) · dissolve_distortion (2d) · dissolve_sampler"]
    g3["@group(3) 表面覆层 Overlay（片元 1 槽）<br/>surface_overlay · surface_overlay_texture (2d_array) · sampler"]

    out["单阶段总计严格 ≤ 16 采样纹理 / ≤ 8 采样器 / ≤ 2 存储纹理"]

    g0 --> out
    g1 --> out
    g2 --> out
    g3 --> out
"""#)

### 2. 五项具体迁移细节

1. **彻底下线 `visibility_words`（4 块数据各归其位）**
   - **方向光 2-CSM 阴影**：直接绑定 `VisibilityPass` 渲染出的 `texture_depth_2d_array`（2 层）+ 硬件 `sampler_comparison`，删除纹理→Buffer 拷贝。保留现有的接收平面法线/斜率偏移算法，避免斜照平面自阴影痤疮。
   - **点光四面体阴影**：将 `PointShadowPass` 的渲染目标改为 4 层 `Depth32Float` 的 `texture_depth_2d_array`（2 盏灯 × 地图/角色 2 类投射者），顺手**删掉原本多余的 `R32Float` 颜色附件和 `copy_texture_to_buffer`**；片元继续用原包验证过的四面体选面公式，把 4 次手工比较换成硬件 `textureSampleCompareLevel`。
   - **SSAO**：滤波后的 SSAO 结果直接保留为 `rg16float` 的 `texture_2d<f32>`（`R` 存遮蔽、`G` 存视图深度），删除回拷，片元直接读取并维持原有的前景深度防串色过渡。
   - **BG 植被动态波纹场**：把 CPU 模拟出的 RG 偏移场上传为小型 `rg16float` 的 `texture_2d<f32>`，**仅对 `VERTEX` 阶段可见**（顶点阶段有自己独立的 16 槽预算，占 **0 个片元槽**），`prop_wave` 直接一行 `textureSampleLevel` 替代手工双线性。
2. **`sphere_pixels` → 原生 `texture_2d_array<f32>`**
   - 加载时直接生成带 Mipmap 的 `texture_2d_array<f32>`，保留 `shading.wesl` 的 clamp 与 `surface.wesl` 的 wrap 两种寻址差异（直接复用 Step 0 已有的共享 `linear_clamp` 与 `linear_repeat` 采样器），删除 `sphere_pixels: array<u32>` 绑定与两份手写插值函数。
3. **`tile_array_pair` / `detail_array_pair` → 拆回 4 张原生 `texture_2d_array<f32>`**
   - `CharacterPbr` / `Stockings` / `CharacterOrganic` / `CharacterGlass` 绑定独立的 `tile_normal_array` + `tile_orb_array`；
   - `EnvironmentBg` 绑定独立的 `detail_diffuse_array` + `detail_normal_array`；
   - 恢复硬件 `linear_repeat` 过滤与 Mipmap，彻底删除 `bind_groups.rs` 中的 2D 图集拼装器和 `arrays.wesl` 中的 `pair_atlas_coordinates` 手工梯度逻辑。
4. **`refraction_color` 升级采样 `texture_2d_array<f32>`**
   - `refraction_color` 仅挂在折射版 `@group(0)`（只供 `Water` 和 `CharacterGlass` 使用），改为标准采样纹理 `texture_2d_array<f32>`：
     - **第 1 层（水面平面镜像）**：直接用一行硬件 `textureSampleLevel(refraction_color, linear_clamp, uv, 1, 0.0)` 取代 4 次 `textureLoad` 手算双线性；
     - **第 0 层（屏幕背景折射）**：深度测试全部通过时走硬件双线性，遇到前景遮挡边缘仍保留精确的逐纹素深度拒绝，确保前景物体绝不渗色进玻璃和水面。
   - **`refraction_depth` 的务实保留**：它以 `rg32uint` 位打包保存了 `(bitcast<u32>(depth), pack2x16unorm(caustics))`，本身是整数位编码、GPU 硬件无法过滤，必须用 `textureLoad` 逐像素解包；保留为 1 个只读 `texture_storage_2d<rg32uint, read>`（只占 1/4 存储纹理名额、占 **0 个采样纹理槽**）是最合理的选择。
5. **统一 `@group(2)` 硬件 Dissolve，彻底退役原生特供变体**
   - 把 `dissolve_noise`、`dissolve_distortion` 与 `dissolve_sampler` 正式固定为 `@group(2)` 的唯一实现；
   - 彻底删除 `dissolve_texels`、`dissolve_slots` 借槽逻辑、85 行软件各向异性循环，以及整个 `model_hardware_dissolve.wgsl` 额外编译目标——从此 **WebGPU 与桌面原生共用 100% 相同的着色器代码**。

### 3. 全族 WebGPU 硬预算核验总表（Step 2B 满配状态）

WebGPU `PipelineLayout` 硬上限：**16 采样纹理 / 16 采样器 / 4 存储纹理 / 8 存储缓冲 / 4 绑定组 / 15 插值位置**。以下每一行都在施工前逐槽算死，零超限：

| 材质布局 | `@group(0)` 纹理 | `@group(1)` 材质纹理 | `@group(2)` Dissolve | `@group(3)` Overlay | 片元总纹理 | 总采样器 | 存储纹理 |
| --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **`CharacterPbr`** | 3 | 10 *(含 Tile×2 + Sphere)* | 2 | 1 | **16 / 16** | 7 / 16 | 0 / 4 |
| **`CharacterStockings`** | 3 | 10 *(含底层皮肤×3 + Tile×2 + Sphere)* | 2 | 1 | **16 / 16** | 7 / 16 | 0 / 4 |
| **`CharacterOrganic`** | 3 | 9 *(含面妆 + 皱纹×2 + Tile×2)* | 2 | 1 | **15 / 16** | 7 / 16 | 0 / 4 |
| **`EnvironmentBg`** | 3 *(+1 顶点波纹)* | 9 *(含双层 + Detail×2)* | 2 | 1 | **15 / 16** | 7 / 16 | 0 / 4 |
| **`Optical · Water`** | 4 *(含折射颜色)* | 3 | 2 | 1 | **10 / 16** | 7 / 16 | 1 / 4 |
| **`Optical · Glass`** | 4 *(含折射颜色)* | 8 *(含 ColorTable + Tile×2 + Sphere)* | 2 | 1 | **15 / 16** | 7 / 16 | 1 / 4 |
| **`Optical · Crystal`** | 3 | 6 *(含 Cube)* | 2 | 1 | **12 / 16** | 7 / 16 | 0 / 4 |
| **`Special · LightShaft`** | 0 | 2 | 0 | 1 | **3 / 16** | 3 / 16 | 0 / 4 |

*(注：若开启 MaterialDecal Lighting 通道，额外消费 1 个 `projected_material` 只读存储纹理，仍为 `1～2 / 4`，安全落在 WebGPU 上限内。)*

## 五、预期视觉差异与 Step 2B 验收标准

和 Step 2A 要求“绝对逐字节 0 差异”不同，**Step 2B 把软件近似采样换回 GPU 硬件过滤后，画面会出现预期内的亚像素级平滑变化**——而且这些变化在图形学上都是正向改善：

- **Tile / Detail 数组**：从 `nearest_repeat` 拼图切回原生 `linear_repeat` + 硬件 Mipmap，装备布纹和地形细节在斜视角与远景下锯齿会明显收敛；
- **Sphere 球面反射**：补上硬件 Mipmap 与硬件双线性后，金属高光环境反射更顺滑；
- **阴影与点光阴影**：硬件深度比较 PCF 与原有软件比较在半影边缘可能存在 `±1` 级舍入差异，需重点确认**无阴影痤疮、无四面体接缝断裂**；
- **平面镜像与折射**：图层 1 镜像改硬件双线性后更平滑，同时必须严格验证前景遮挡边缘仍无渗色；
- **Dissolve**：统一硬件 `textureSampleBias` 后，消除软件各向异性近似误差。

因此，Step 2B 实施后的验收由三道硬门槛组成：

1. **视觉对照与量化审计**：在 RTX 4070 Ti SUPER Vulkan 上对阴影/SSAO（含点光阴影）、植被波纹（庭具 `0117`）、装备 Tile/Sphere（`#30690` / `e6220`）、双层 BG Detail、水面镜像+折射（`0289`）、角色玻璃与 Dissolve 样本采集 `1× / 4×` 前后对照图，记录 `max / mean` 差值并人工目验确认只有预期硬件过滤平滑，零接缝/渗色/错位回退；
2. **代码与开销清理核验**：确认 `visibility_words`、`sphere_pixels`、`pair_atlas_coordinates`、`dissolve_texels`、`dissolve_slots` 和 `model_hardware_dissolve.wgsl` 全部从代码库中彻底删除，阴影/SSAO 每帧 Buffer 回拷字节归 `0 B`；
3. **真实浏览器 WebGPU 门禁**：全库所有编译出的 WGSL 模块经 **Chromium 真实 WebGPU（Dawn/Tint）** 校验 `0 错误 0 警告`，全部 PipelineLayout 严格满足 `≤ 16` 采样纹理、Native/WASM/GPU 测试全绿。
