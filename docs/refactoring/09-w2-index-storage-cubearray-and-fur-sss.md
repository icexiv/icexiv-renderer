#import "../_components/audit/lib.not" as audit;
#import "pele" as pele;

# Wave 2 · 索引缓冲腾槽、原包双层 `CubeArray` 探针与 218 叠层感知的 `FurBlur` / 非皮肤 SSS

完成 [W0 显存账本](07-w0-budget-tiers-and-abi.md) 与 [Wave 1 零槽位画质对齐](08-w1-optics-output-starblur-and-visor.md) 之后，渲染器面临两道必须正面攻克的架构硬墙：
1. **片元 `16 / 16` 纹理槽满顶**：PBR、Legacy 与 Stockings 的 `group(1)` 占满 `10` 个采样纹理，叠加 `group(0)`（`3`）、`group(2)` 双图溶解（`2`）与 `group(3)` 叠层（`1`）恰好 `16 / 16`，导致 `group(0)` 无法在不牺牲溶解或丝袜的前提下挂载客户端原包 `CubeArray` 环境探针；
2. **218 份原包材质同时包含毛绒（`P48 > 0`）与扩散（`P8 > 0`）行**：静态内连接证实像 `e0840/v0001` 这样的服装在同一材质内既有 `ID 37` 毛绒又有 `ID 33` 次表面散射，按材质或子网格二选一必丢路径；且客户端实测 `FurBlur` 在 `SSS` **之前**执行，输入 `G3` 是**场景色临时快照**而非 `LightDiffuse`。

**Wave 2 通过三笔递进提交（`W2-0` `607900e` → `W2-A` `c276c9a` → `W2-B` `5369330`）干净拆解了这两道硬墙**：先将索引贴图迁移为只读 Storage Buffer 腾出永久 1 槽，再接通 `offscreen_reflection.tex` 与 6 大主城 66 张 `evl*.tex` 双层探针，最后以单套共享 `32 B/sample` MRT 按像素主行同时驾驭 `FurBlur` 与非皮肤扩展 SSS——**全库双表峰值稳守 `16T / 10S / 3SB / 1ST / 14 位置`，48 个 WGSL 模块在真实 NVIDIA Chromium Dawn/Tint 下零错误零警告**。

#audit.kpi_row(r#"""
[
  ["16 → 15 → 16 T", "W2-0 迁 Index 改 Storage 腾 1 槽，W2-A 接双层 CubeArray 且与溶解/丝袜全共存"],
  ["66 张原包探针", "offscreen_reflection 保留原 8 级 mip，BC7 与软件 RGBA8 15 球 + 16 资产零差异"],
  ["0 交叉串染", "e0840 共存材质 1×/4× 普通像素、混合边缘与 Fur/SSS 单开交叉变化全为 0"],
  ["134.47 MiB", "1080p Auto 全开 Fur+SSS 自动降 1× 严守 256 MiB，独立 #30690 0 增量零差异"]
]
"""#)

## 一、W2-0 · 将 `group(1) binding 13` 迁为只读 Storage Buffer 释放 1 槽（`607900e`）

- **精准拆槽而不牺牲任何特性**：保留 `binding 13` 槽号，将其资源类型由 `texture_2d<f32>` 改为只读 Storage Buffer（独立按纹理缓存，头部 `2 × u32` 宽高 + 每 `u32` 打包 2 组 `RG` 字节，奇数尾补齐 4 字节对齐，超设备限额自动诊断回退至 `12 B` 中性缓冲）；同时移除专供 Index 使用的 nearest repeat 采样器 `20`，跨组主采样器从 `7 → 6`、`debug.wesl:51` 统一显式读取 `L0`；绝不与仅 PBR 拥有的 `binding 16`（Crest）强耦合。
- **逐位还原 `Rgba8Unorm` 硬件采样**：实测直接乘倒数在 `126` 个字节值上高 `1 ULP`，改用 `n / 256` 加显式 `fma` 累加余项后，全量 **`65,536` 对 `R/G` 字节**、`17 × 15` 奇尺寸及负 UV / 跨周期采样错误计数全部归 **`0`**。
- **15 槽实机限额正反验证与跨组缓冲记账**：在独立 15 槽设备夹具中，基线按预期报 `Limit 15 / Actual 16` 失败，而 `W2-0` 在完整角色 + `Stockings` + 双独立来源 `dissolve` 1×/4× 下全部通过，44 对实拍图像 `max = 0, mean = 0`。同时如实记录：**因 W1-A 已开放 `group(2) binding 0` 关节/实例缓冲的片元可见性，PBR 跨组片元 Storage Buffer 由 `2 → 3 / 4`（仅余 1 槽）**，这一账本结论直接指导了 Wave 3 将 16 盏局部光放进 Uniform 而非额外双缓冲的设计。

## 二、W2-A · 原包双层 `CubeArray` 探针与独立可微调标定口（`c276c9a`）

#pele.diagram(r#"""
flowchart LR
    src["原包探针源（仅驻留活跃 1–2 张）<br/>offscreen_reflection.tex (8 mip)<br/>6 大主城/住宅区 66 张 evl*.tex (L0–7)"]
    up["BC7 硬件透传 (1 MiB) / 无 BC 软件解压 RGBA8 (4 MiB)<br/>原样保留原 mip 与原始 A 通道，禁止重算或 CPU 预解码"]
    g0["group(0) binding 11 · texture_cube_array (2 × 6 面)<br/>复用 group(1) 线性采样器 (+0 S · 主着色回到 16/16 T)"]
    samp["textureSampleLevel 先硬件三线性滤波<br/>再按 RGB²/(A + 0.0001) 解码 + 近零 Alpha 边缘保护"]
    sh["与局部探针 SH9 漫反射解耦协作<br/>高频镜面走双层 CubeArray，支持热调标定开关"]

    src --> up --> g0 --> samp --> sh
"""#)

- **严守原包 mip 与原 `A` 通道**：`chara/common/texture/offscreen_reflection.tex`（`256² × 6 × 8 mip`，L0 纯中性方向光、L5–7 为 `128` 灰解码 `0.251939`）与六区 `13/2/2/4/22/23` 共 **66 张** `evl*.tex` 均原样上传原始 mip 与原始 `A` 通道（BC7 两层共 `1,048,704 B`，无 BC 压缩设备自动按原 mip 软件解压为 `RGBA8` `4,194,240 B`）。在硬件 BC7 与软件解压交叉对照中，**15 组浮点球面读回与 16 对装备/角色实拍全部 `max = 0, mean = 0`**。
- **利姆萨 `A == 0` 压缩边缘保护与反射球锁朝向**：针对 `evl2366334.tex` L0 中 `200,198` 个 `A = 0` 像素（含 497 个残余非零 RGB、直接解码单通道高达 `120.57`），着色器先在各层独立按覆盖率与基底融合再跨层混合，光滑利姆萨反射球峰值稳定在 `1.008219`、零 NaN/Inf；双层 6 面编码方向球核验 `+X/−X/+Y/−Y/+Z/−Z` 朝向与手性全部正确。
- **随时可热调的独立标定口**：Native（`SceneEnvironment.probe`）、Scene JSON 与 WASM/JS 同步暴露 `mode`（`procedural` / `retailStudio` / `worldProbe` / `custom`）、`probeSpecularIntensity`、`probeExposureScale`、`probeRotationY`、`probeMipBias` 与 `probeBlend`，不更换源图时仅更新相机 Uniform 热生效；`Procedural` 默认 7 组实拍相对 `W2-0` 逐字节零差异。

## 三、W2-B · 218 叠层感知的 `FurBlur` 场景快照与非皮肤扩展 SSS（`5369330`）

#audit.pipeline_compare(r#"""
{"title":"毛绒模糊与扩展次表面散射管线对照","subtitle":"W2-A（c276c9a）vs W2-B（5369330 · 逐像素主行共享 32 B MRT + 客户端真顺序）","rows":[
  {"name":"改造前（W2-A · c276c9a）","tone":"warn","badge":"仅 Skin 家族 3-MRT，缺 FurBlur 与非皮肤扩散","steps":[
    ["approx","1. 仅 Skin 着色族走 3-MRT 扩散","现代 PBR/装备/武器中 482 份含 P8>0 扩散行未获乘前次表面散射"],
    ["approx","2. 缺 furblur.shpk 屏幕柔化","冬季护耳帽、小小海牛、战熊等 P48 毛绒表面仅靠单向透射，边缘锯齿偏硬"],
    ["hack","3. 无法直接按材质二分 Fur 与 SSS","原包 218 份共存材质（如 e0840）同材质含两类行，粗粒度分流必丢路径"]
  ]},
  {"name":"改造后（W2-B · 5369330）","tone":"info","badge":"单套 32 B/sample 共享 MRT · 客户端真顺序 · 0 交叉串染","steps":[
    ["good","1. 候选批次单遍写共享 32 B 4-MRT","一次输出场景色、Glare（闲置 Alpha 存宽度）、Light/Depth 与逐像素 Guide Tag"],
    ["good","2. 先场景色快照 FurBlur、再乘前 SSS","严格按客户端顺序：单向 11-tap RMS → 主视图四点 RMS → 17-tap H/V 扩散增量写回"],
    ["good","3. 4× 样本级严格防护与零命中零开销","4× 逐样本核对四份 guide/深度，混合边直接保原色；非命中如 #30690 0 额外目标"]
  ]}
]}
"""#)

### 1. 共存材质 `e0840/v0001` 逐像素消融与实包梯度实测

对同一材质内同时含 `ID 37`（11–13 行毛绒）与 `ID 33`（20/24/26/28–30 行扩散）的 `e0840/v0001` 执行四态（`Off / Directional / Fur / SSS / Both`）逐像素掩码核验：

| MSAA | 像素分组 | 像素数 | 双遍 Fur 改变 | 仅 SSS 改变 | Both 改变 | 两单开交叉 | 非预期变化 / Alpha |
| :---: | --- | ---: | ---: | ---: | ---: | ---: | :---: |
| `1×` | `fur` / `sss` | `10,687` / `2,238` | `4,655` / `0` | `0` / `2,026` | `4,655` / `2,026` | **`0`** | **`0 / 0`** |
| `1×` | `ordinary` / `background` | `24,131` / `110,313` | `0` / `0` | `0` / `0` | `0` / `0` | **`0`** | **`0 / 0`** |
| `4×` | `fur` / `sss` | `10,340` / `2,115` | `3,855` / `0` | `0` / `1,579` | `3,855` / `1,579` | **`0`** | **`0 / 0`** |
| `4×` | `mixed_edge` / `ordinary` | `925` / `24,161` | `0` / `0` | `0` / `0` | `0` / `0` | **`0`** | **`0 / 0`** |

毛绒与非皮肤扩散实包相邻像素 RGB8 梯度实测（`1×`）：
- **冬季护耳帽（`e6197`）**：`7.34`（Off）→ `4.80`（单向）→ **`3.57`**（双遍），毛绒耳罩柔和蓬松、帽檐与徽章纹丝不动；
- **小小海牛（`m8462`）**：`3.18 → 2.63 → 1.80`；**战熊（`m0176 v2`）**：`2.88 → 2.01 → 1.33`；
- **兜帽（`e0919` `ID 48` 非皮肤 SSS）**：`10.91 → 8.11`（仅 SSS 生效、Fur 开关零干扰），独立 CPU HDR 参考核对最大误差仅 `0.00027`（半精度舍入）；
- **发丝遮挡对照（8 角度 × 两档）**：移除 `hair.shpk` 核对遮挡，新增黑像素、Alpha 变化与头发未标记像素变化全为 **`0`**；
- **独立 `#30690`（`e0672 v2`）**：`1×` 与 `4×` 下 Fur 拷贝 `0 B`、额外目标 `0`，相对 `W2-A` 逐字节零差异。

### 2. 1080p 账本与全量门禁（截至 `5369330`）

| 1080p 档位策略 | 有效样本 | 峰值逻辑显存 | 散射增量 | Fur 快照写入/帧 | 最大单 Pass 附件 |
| --- | :---: | ---: | ---: | ---: | :---: |
| `High`（放宽上限 `1024 MiB`） | `4×` | `411.33 MiB` | `189.84 MiB` | `31.64 MiB` | `32 B/sample` |
| **`Auto`（默认 `256 MiB` 上限）** | **`1×`** | **`134.47 MiB`** | `63.28 MiB` | `31.64 MiB` | **`32 B/sample`** |
| `Low` | `1×` | **`39.55 MiB`** | **`0 B`** | **`0 B`** | `16 B/sample` |

- **全量门禁**：5 项 `cargo check --locked` 全绿；workspace **`1,947`** + RTX Vulkan **`880`** + 额外 **`43`** 项零失败；Pipeline Layout（`814` 条）与 Naga 可达入口（`553` 条）双表峰值维持 **`16T / 10S / 3SB / 1ST / 14 位置`**；**NVIDIA Chromium Dawn/Tint 全量 `48` 个 WGSL 模块（含新增 `fur.wesl` / `scatter.wesl`）`0` 错误 `0` 警告**；能力树与 Web/WASM 协议 `23` 项全过。
- **诚实保留的边界**：世界探针路由采用场景锚点体积选择策略（未还原客户端逐像素选择器），`AmbientParam` 镜面端点与 Studio 曝光保留独立热调口待后续参考图精调；`furblur.1` 依赖的 `G2.a` 缺少逐件动态采样，默认 `0` 并开放 `fur_composite_alpha` 接口按需覆盖。
