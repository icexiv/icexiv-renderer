#import "../_components/audit/lib.not" as audit;
#import "../_components/pele/lib.not" as pele;

# Step 2B · 硬件纹理全面归位与消灭软件采样 Hack

[Step 2A](02a-material-families.md) 把全游戏 17 种着色器按家族拆成 16 个零借用布局后，每个材质的片元纹理占用从 `15 / 16` 骤降到了 `2～9 / 16`，在 WebGPU 的 16 槽预算里凭空腾出了 **7～13 个硬件纹理槽**。

Step 2B 把这笔空间红利一次性兑现到底：**连根拔掉渲染器里最后 5 个因为没槽位而被迫手写的软件采样 Hack，让方向光/点光阴影、SSAO、植被波纹、球面环境图、Tile/Detail 多层数组、屏幕折射/镜像和 Dissolve 全部回归 GPU 硬件原生纹理单元——同时把桌面原生与浏览器 WebGPU 彻底统一成同一套着色器，并净删了 206 行代码。**

#audit.kpi_row(r#"""
[
  ["10 → 0", "全部旧软件采样 Hack 符号彻底清零"],
  ["10.1 MiB → 0 B", "384² 全开每帧纹理→Buffer 回拷归零"],
  ["77 → 45 模块", "退役原生双轨 Dissolve，WebGPU 与原生合一"],
  ["≤ 16 / 16", "481 入口与全部布局严守标准 WebGPU 上限"]
]
"""#)

## 一、核心概念：为什么把“手写数组采样”换回硬件纹理这么值？

显卡里本来就有一整块专职贴图的硬件纹理单元（TMU）。之前因为 16 个纹理槽被大杂烩 `@group(1)` 占满，我们被迫把阴影、球面图、纹理数组和溶解贴图塞进一维 `array<f32>` / `array<u32>` 或 2D 拼图里，在着色器里用算术指令手工山寨硬件功能。把它们还给 GPU 硬件纹理之后，立刻拿回四笔白送的红利：

1. **硬件双线性 / 三线性过滤 + Mipmap**：一条 `textureSample` 自动完成导数计算、Mip 选层与插值，彻底告别手写 4 次 `unpack4x8unorm` 且无 Mipmap 的锯齿与闪烁。
2. **硬件深度比较 PCF（`texture_depth_2d_array` + `sampler_comparison`）**：阴影图直接作为深度数组绑定，硬件原生完成深度对比，不再把阴影深度先拷进一维浮点数组再自己写比较循环。
3. **原生多层纹理数组（`texture_2d_array<f32>`）**：每一层天然隔离，各自享受硬件 `linear_repeat` 与独立 Mip 链，不再把 4 张数组硬拼成 2 张 2D 大图集再手算梯度偏移。
4. **彻底消灭每帧纹理→Buffer 回拷**：阴影与 SSAO 渲染完直接绑定给片元采样，不再每帧跑 `copy_texture_to_buffer` 把十兆数据从纹理搬进 Storage Buffer。

## 二、被彻底清除的 5 个软件替代 Hack

#audit.pipeline_compare(r#"""
{"title":"渲染器资源采样方式对比","subtitle":"基线 7617ad3（Step 2A）vs Step 2B（460d041）","rows":[
  {"name":"改造前（7617ad3）","tone":"warn","badge":"5 处软件手写采样","steps":[
    ["hack","1. visibility_words 一维大数组","CSM + 点光四面体阴影 + SSAO + 波纹场全拷进 array<f32> 手算"],
    ["hack","2. sphere_pixels / iris 手写双线性","球面环境图塞进 array<u32>，4 次 unpack + 手算插值，无 Mipmap"],
    ["hack","3. tile / detail 2D 大图集","4 张数组硬拼成 2 张 2D 拼图，手算梯度且被迫用 nearest_repeat"],
    ["hack","4. refraction_color 只读 StorageTexture","折射与水面平面镜像全部手写 4 次 textureLoad 双线性插值"],
    ["hack","5. 双轨 Dissolve（软件循环 + 原生特供版）","WebGPU 借槽或跑 85 行软件循环；原生另编 32 个 17 纹理变体"]
  ]},
  {"name":"改造后（Step 2B · 460d041）","tone":"info","badge":"全链路硬件纹理归位","steps":[
    ["good","1. 原生深度阴影数组 + SSAO 纹理 + 顶点波纹图","零 Buffer 回拷，硬件深度比较 PCF，波纹仅绑顶点（0 片元槽）"],
    ["good","2. 原生 sphere / iris 硬件纹理数组","一行 textureSample 硬件过滤 + Mipmap，彻底删除 sphere_pixels"],
    ["good","3. 拆回 4 张原生 tile / detail 纹理数组","硬件独立每层 linear_repeat 与 Mipmap，删掉全部拼图换算"],
    ["good","4. refraction_color 升级采样 texture_2d_array","平面镜像 1 次硬件采样，折射边缘保留精确深度防渗色"],
    ["good","5. 统一 @group(2) 硬件 Dissolve","模型 WGSL 64 → 32，删光 dissolve_texels、dissolve_slots 与双轨开关"]
  ]}
]}
"""#)

## 三、FFXIV 客户端原包对照

国服 `ffxiv_dx11.exe` 与 `050000` 着色器包里，上述五项本来就全部是标准 DX11 硬件纹理：级联阴影与全向点光阴影走深度纹理硬件比较，Tile / Detail / Sphere 全部是原生多层纹理与硬件过滤，折射与平面反射直接采纹理，Dissolve 噪声和扭曲也是普通的硬件 2D 采样。Step 2B 本质上是**拆掉之前因为槽位爆满而套上的软件山寨层，回归最朴素的 GPU 原生实现**。

## 四、Step 2B 实现与四组绑定全景

#pele.diagram(r#"""
flowchart TB
    g0["@group(0) 场景全局（片元 3 槽 / 折射版 4 槽）<br/>camera · bg_noise_table · dir_shadow_array (depth)<br/>point_shadow_array (depth) · ssao_tex (rg16float) · cmp_sampler<br/>[仅顶点] bg_wave_tex (rg16float, 0 片元槽)<br/>[仅折射] refraction_color (2d_array) + refraction_depth (rg32uint)"]
    g1["@group(1) 五族 16 配置材质（每配置严格 ≤ 10 槽）<br/>原生 tile_normal/orb_array · sphere_array · iris_reflection<br/>detail_diffuse/normal_array · environment_cube · whitecap"]
    g2["@group(2) 实例与统一硬件 Dissolve（片元 2 槽）<br/>joint_data · dissolve_uniform (384 B)<br/>dissolve_noise (2d) · dissolve_distortion (2d) · dissolve_sampler"]
    g3["@group(3) 表面覆层 Overlay（片元 1 槽）<br/>surface_overlay · surface_overlay_texture (2d_array) · sampler"]

    out["全部 45 模块 / 481 入口峰值：16 采样纹理 / 10 采样器 / 1 存储纹理 / 4 组 / 14 插值 / 2 存储缓冲"]

    g0 & g1 & g2 & g3 --> out
"""#)

五项迁移的关键工程细节：

1. **`visibility_words` 彻底下线**：
   - 方向光 2-CSM 改为 2 层 `texture_depth_2d_array` + `sampler_comparison`，保留接收平面斜率/法线偏移防自阴影痤疮；
   - 点光四面体阴影改为 4 层 `Depth32Float` 的 `texture_depth_2d_array`（2 盏灯 × 地图/角色 2 类），直接砍掉原本多余的 `R32Float` 颜色附件与 Buffer 回拷，片元保留原包四面体选面公式并用硬件 `textureSampleCompareLevel`；
   - SSAO 滤波后直接以 `rg16float`（`R` 遮蔽、`G` 视图深度）绑定给片元；
   - BG 植被波纹场上传为 `rg16float` 的 `texture_2d<f32>`（WebGPU 标准下原生支持线性过滤，无需 `float32-filterable`），**仅对 `VERTEX` 阶段可见（0 片元槽）**，每帧 CPU 上传量在 `S = 8` 时也从 `540 B` 降到 `256 B`。
2. **`sphere_pixels` 与 `iris_reflection` 归位硬件纹理**：装备/丝袜/玻璃的球面图全部升级为带完整 Mipmap 的原生 `texture_2d_array<f32>`，保留 clamp / wrap 两种寻址差异；虹膜反射也同步升级为原生硬件纹理，全库不再有任何手写 `unpack4x8unorm` 纹理双线性代码。
3. **`tile` / `detail` 拆回 4 张原生 `texture_2d_array<f32>`**：拆为独立的 `tile_normal_array`、`tile_orb_array`、`detail_diffuse_array`、`detail_normal_array`，恢复硬件 `linear_repeat` 与每层独立 Mipmap，删除 2D 图集拼装器和 `pair_atlas_coordinates`。
4. **`refraction_color` 升级采样 `texture_2d_array<f32>`**：水面平面镜像（图层 1）改为单次硬件 `textureSampleLevel`；屏幕背景折射（图层 0）在深度测试全过时走硬件过滤、跨前景遮挡边缘仍保留精确逐样本深度拒绝防渗色；位打包的 `refraction_depth`（`rg32uint`）本身不可过滤，务实保留为 1 个只读 StorageTexture（0 采样槽、1/4 存储槽）。
5. **统一 `@group(2)` 硬件 Dissolve**：固定使用 `dissolve_noise` + `dissolve_distortion` + `dissolve_sampler`，彻底删光 `dissolve_texels`、`dissolve_slots` 借槽逻辑、85 行软件循环以及全部 32 个 `*_hardware_dissolve.wgsl` 变体。`DissolveUniform` 同步从 `416 B` 瘦到 `384 B`，全库产出 WGSL 模块直接从 **77 降到 45**（32 模型 + 13 其余）。

## 五、实测收益、WebGPU 硬预算与 76 组目验结果

### 1. 每帧纹理→Buffer 回拷：全开直降 10.1 MiB → 0 B

在 `384 × 384` 分辨率下（`1×` 与 `4× MSAA` 相同），主路径曾经每帧执行的 `copy_texture_to_buffer` 全部归零：

| 回拷通道 | 改造前（字节 / 帧） | 改造后（Step 2B） |
| --- | ---: | ---: |
| 方向光 CSM（`2 × 1024² × 4`） | 8,388,608 B | **0 B** |
| 点光四面体阴影（4 层上限，`4 × 256² × 4`） | 1,048,576 B | **0 B** |
| SSAO（`384² × 8`） | 1,179,648 B | **0 B** |
| **全开合计** | **10,616,832 B（10.13 MiB）** | **0 B（−100%）** |

### 2. 全族 WebGPU 硬预算实测总表（同时核验 `PipelineLayout` 与 Naga）

每一项都严格落在标准 WebGPU 上限（**16 采样纹理 / 16 采样器 / 4 存储纹理 / 8 存储缓冲 / 4 绑定组 / 15 插值**）之内，且无需 `float32-filterable` 或 `TEXTURE_BINDING_ARRAY`：

| 材质布局配置 | 主入口 | 布局 VS 纹理 | 布局 FS 纹理（g0+g1+g2+g3） | 布局 FS 采样器 | 存储纹理 / 缓冲 | 插值槽 | Uniform | FS 函数 / 表达式 |
| --- | --- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| `CharacterPbr` (Multi / Toon / Aura / Reflection) | `fs_main` | 1 | **16** (3+10+2+1) | 7 | 0 / 1 | 10 | 832 B | 77 / 5,785–5,850 |
| `CharacterPbr` (Scroll / Tattoo) | `fs_main` | 1 | **16** (3+10+2+1) | 7 | 0 / 1 | 10 | 864 B | 77–78 / 5,967–5,972 |
| `CharacterStockings` | `fs_main` | 1 | **16** (3+10+2+1) | 7 | 0 / 0 | 11 | 848 B | 74 / 5,909 |
| `CharacterOrganic` (Paint / Aura) | `fs_main` | 1 | **15** (3+9+2+1) | 7 | 0 / 0 | 12 | 1,008 B | 71 / 5,598–5,636 |
| `CharacterOrganic` (Iris) | `fs_main` | 1 | **13** (3+7+2+1) | 7 | 0 / 0 | 12 | 1,008 B | 72 / 5,604 |
| `EnvironmentBg` (Secondary / Crest) | `fs_main` | 1 *(波纹)* | **15** (3+9+2+1) | 7 | 0 / 0 | 12 | 960 B | 76 / 5,785 |
| `OpticalWater` | `fs_refract` | 1 | **11** (4+4+2+1) | 7 | 1 / 0 | 11 | 992 B | 72 / 6,442 |
| `OpticalGlass` | `fs_refract` | 1 | **15** (4+8+2+1) | 7 | 1 / 0 | 9 | 848 B | 76 / 6,205 |
| `OpticalCrystal` | `fs_main` | 1 | **12** (3+6+2+1) | 7 | 0 / 0 | 11 | 848 B | 69 / 5,107 |
| `SpecialLightShaft` | `fs_lightshaft` | 1 | **8** *(Naga 实读 2)* | 7 *(实读 2)* | 0 / 0 | 4 | 896 B | 5 / 151 |
| `VerticalFog` | `fs_vertical_fog` | 1 | **7** *(Naga 实读 2)* | 3 *(实读 1)* | 0 / 0 | 4 | 112 B | 4 / 519 |

同时，**代码残留搜索清点全部归零**：`visibility_words`、`visibility_buffer`、`visibility_layout`、`sphere_pixels`、`pair_atlas_coordinates`、`tile_array_pair`、`detail_array_pair`、`dissolve_texels`、`dissolve_slots`、`hardware_dissolve` 在 `src/`、`shaders/`、`tests/`、`scripts/`、`build.rs` 中的出现次数全部为 **0**，纯装备 `#30690` 首帧依然只懒编译 **1 个模型模块与 1 条管线**。

### 3. 76 组 RTX Vulkan 视觉对照与逐图目验结论

我们在 RTX 4070 Ti SUPER（Vulkan 620.85.02，`384 × 384`，`1×` 与 `4× MSAA`）上对照 Step 2A（`7617ad3`）生成了 **76 组 `before / after / 16× diff` 对照图**，并重点目验了所有存在差值的代表场景：

| 迁移域 | 代表样本 | `4×` 最大差 / 均值差 | 目验与归因结论 |
| --- | --- | :---: | --- |
| **完全零差异组** | `shadow`、`bgprop`、`crystal`、`d1015`、`hair`、`shaft`、`fog`、`flow26/27` | **0 / 0.0000** | 严格逐字节一致 |
| **CSM + SSAO + 点光阴影** | `shadow-ssao`、`point-shadow`、`character-contact` | `1 / 0.0002` · `1 / 0.0001` · `7 / 0.0026` | 地板接触阴影紧贴脚底、无阴影痤疮、点光四面体无接缝漏光；`±1` 来自 SSAO `rg16float` 半精度与点光硬件比较舍入 |
| **BG 植被动态波纹** | `wave-0117` 两相位 | `66–73 / 0.0029` | 肉眼完全一致；`16×` diff 仅见细花茎 Alpha 裁剪轮廓的零星亚像素覆盖翻转（`RG16Float` 硬件插值微移），两相位形变幅度与基线吻合（34,394 → 34,393 px） |
| **Tile / Sphere / Detail 数组** | `e6220`、`#30690`、`stockings`、`detail105`、`detail72`、`tree` | `19 / 0.179` · `17 / 0.042` · `18 / 0.024` · `5 / 0.021` · `1 / 0.0005` | 肉眼几乎不可辨；`16×` diff 均匀分布在金属扣、毛领与铁艺高频纹路上，体现原生 `linear_repeat` + 硬件 Mipmap 的正向平滑，零跨层串色 |
| **折射与平面镜像** | `water-0289`、`glass-e6259`、`glass-edge`、`water-checker` | `6 / 0.103` · `1 / 0.00002` · `1 / 0.0003` · `1 / 0.0035` | 水面镜像硬件双线性平滑过渡，前景绿挡板与水下棋盘零前景渗色 |
| **统一硬件 Dissolve & Iris** | `dissolve-textured`、`face-c0801f0209`、`iris` | `14 / 0.0015` · `15 / 0.0019` · `11 / 0.0012` | 维斯纳面部雀斑与纹理溶解轮廓锐利无误，微差主要来自虹膜反射升级硬件过滤与硬件 `SampleBias` 替代软件循环 |

### 4. 全量门禁验收

- **三端编译**：`cargo check --locked --workspace` / `--features assembly-audit` / `--target wasm32-unknown-unknown` 全部通过；
- **单测与 GPU 套件**：workspace **1,909 过 0 败**，RTX Vulkan GPU 套件 **810 过 0 败**（另运行 4 项专项 ignored 用例全过）；
- **真实浏览器 WebGPU（Dawn/Tint）**：`node scripts/check-webgpu-wgsl.mjs --deny-warnings` 校验全部 **45 个 WGSL 模块，0 错误 0 警告**；
- **能力树与文档**：`build.py --check`、Python/Node 测试与 `notist check docs` 全绿。

## 六、去 Hack 阶段小结与下一步

至此，**Step 0 → Step 1 → Step 2A → Step 2B** 已经把架构审查清单里最重的结构性 Hack 全部连根拔除——渲染器彻底摆脱了 CPU 色表烘焙、68 字段上下文泥球、1,200 行面条主函数、单一 Ubershader 槽位借用、`flow0/1` 劫持以及全部 5 个软件纹理采样 Hack，并且全平台严格对齐标准 WebGPU 16 槽硬件规范。

接下来只剩最后一步收尾整洁化：**Step 3（大文件内联测试拆分、`VfxFrameInputs` 收敛、`outfit.rs` 双轨遮蔽核统一与清理 `weapon_*` 历史命名）**。

---

## 附录：关键改动索引与复现命令（提交 `460d041`）

- **硬件阴影、SSAO 与顶点波纹**：`src/render/model/visibility.rs`、`src/render/model/point_shadow.rs`、`shaders/visibility.wesl`、`shaders/point_shadow.wesl`、`shaders/ssao.wesl`、`shaders/main.wesl`（`prop_wave`）
- **原生多层纹理数组**：`src/render/model/material/textures.rs`、`src/render/model/material/texture_cache.rs`、`src/render/model/material/bind_groups.rs`、`shaders/arrays.wesl`、`shaders/shading.wesl`、`shaders/surface.wesl`
- **采样折射与统一硬件 Dissolve**：`src/render/model/refraction.rs`、`shaders/refraction.wesl`、`src/render/model/dissolve.rs`、`shaders/dissolve_texture.wesl`
- **预算审计与核心回归用例**：
  - `render::model::wgsl_audit::material_layout_budgets_and_semantic_varyings`
  - `render::model::tests::model_shader_uses_sampled_arrays_and_independent_dissolve`
  - `render::model::tests::array_mips_preserve_layers_and_packed_normal_payloads`
  - `render::model::tests::material_optics_tests::frame_tests::shadow_ssao_transparent_receiver`
  - `tests/document_color.rs`：`dissolve_at_webgpu_texture_limits`、`simultaneous_aura_and_dissolve_at_webgpu_limits`

```sh
cargo check --locked --workspace
cargo check --locked --features assembly-audit
cargo check --locked --target wasm32-unknown-unknown
cargo test --locked --workspace
node scripts/check-webgpu-wgsl.mjs --deny-warnings
XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests -- --test-threads=3
```
