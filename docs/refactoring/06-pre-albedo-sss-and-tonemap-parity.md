#import "../_components/audit/lib.not" as audit;
#import "pele" as pele;

# Phase 3 · 按需 3-MRT 乘反照率前皮肤 SSS、原包 `ToneMapLut` 与星芒辉光

完成 Phase 1（去油去白边）与 Phase 2（Marschner 发丝三瓣与 `.spm` 类型表）后，画面与 FFXIV 7.x 原包最后两处结构级差异集中在**皮肤次表面散射的介入时机**与**HDR 后处理曲线**：
1. 事后皮肤模糊直接作用在已乘反照率、已混高光的最终场景缓冲上，导致维斯纳雀斑、面妆与嘴唇高光被一起糊软；
2. `PBR Neutral` 色调映射会轻微漂白现代金属高光，且缺少原包 `tonemaplut.0` 的温和肩部滚落、`o0.w` 逐像素辉光权重与 `starblur.0` 四轴星芒。

**Phase 3 在保持单次几何绘制、硬件 `4× MSAA` 与非皮肤零额外分配的前提下完成收口**：为可见皮肤按需启用 `24 B/sample` 轻量 3-MRT，把 17-tap 核模糊前移到乘 `Albedo` 之前、透明/OIT/VFX 之前，并接入国服 `050000` 原包 `ToneMapLut`、`o0.w` 辉光权与 `starblur` 星芒——**WGSL 模块维持 45 / 45、Dawn/Tint 零错零警、全库槽位零增长**。

#audit.kpi_row(r#"""
[
  ["92.97% 锐度保留", "维斯纳雀斑边界梯度保留 93%（较事后 SSS 提升 +25%）"],
  ["24 B / sample", "3×RGBA16F 严守 WebGPU 32 B 上限，保 4× MSAA 且非皮肤零分配"],
  ["245 → 226", "原包 ToneMapLut 柔和收拢银发亮带，金属色相不漂白"],
  ["45 / 45 零警", "零新增 WGSL 模块与绑定槽，1,925 + 836 项测试全绿"]
]
"""#)

## 一、原包取证：`subsurfaceblur.0`、`ToneMapLut` 与 `brightpass / starblur`

本阶段重新反汇编国服 `050000` 与 `posteffect` 的 8 份核心像素着色器，并核对 `ffxiv_dx11.exe` 初始化常量与国服 ENVB 轨道 9 关键帧：

1. **乘反照率前皮肤扩散（`subsurfaceblur.0` 第 23–51、355 行）**：
   - 从 128 B stride 的 `g_ShaderTypeParameter` 读取 `P4`（Profile）、`P8`（扩散宽）、`P28`（遮罩开关）、`P60`（强度），在 `t4 = LightDiffuse` 上采样 `-sss_kernel_ssst.tex`（`profile / 64`，第 13–21 列，水平与垂直各 17 taps），再与高分辨率 `Albedo` 和高光合成。
   - 国服 `.spm` 中皮肤 `ID 33` 的参数为 `profile = 0`、`width = 0.5`、`power = 1.0`、`P28 = 0`；同时测试覆盖 `profile 0 / 5 / 6` 原始半精度核。
2. **原包色调映射曲线（`tonemaplut.0`、`tonemapping.0` 与 `ffxiv_dx11.exe` `0x14035bb1a–0x140366115`）**：
   - 客户端构造默认值 `+466c / +4670 / +4674 = 4 / 1 / 1`，上传顺序对应 `cb0 = [1, 1, 0.25, 0.5]`；
   - `tonemaplut.0` 计算 `Q = max(1 - max(0, 1 - cX)^(a/c), 0.001·a) / max(0.001, X)`，经 `LUT = mix(1, mix(a, Q, y), x)` 缩放亮度；
   - `tonemapping.0` 按 Rec.601 亮度 `dot(H, [0.29891, 0.58661, 0.11448])` 查表后乘回 `H`；由于预览器场景缓冲本身已在线性 HDR 空间，直接求值可省去互逆的 `sqrt`/`square` 与每帧 CPU LUT，再衔接已有 `color_grade` 3D LUT 与单次 sRGB 编码。
3. **逐像素辉光权重与星芒（`character.3:616–620`、`hair.3:508–512`、`skin.2:506`、`brightpassfilterupdate.0`、`starblur.0`）**：
   - 材质尾部统一以 `max(glare.rgb) / max(0.001, max(scene.rgb))` 写入辉光权重 `o0.w`；
   - `ffxiv_dx11.exe` `0x140361374` 读取 `cBrightPassParam` 首浮点 `2.5 / 255`（`0.00980392`），亮通道结合 `o0.w` 过滤后送入 `starblur.0` 四组双采样滤波。

## 二、改造前后架构对比

#audit.pipeline_compare(r#"""
{"title":"皮肤扩散与 HDR 后处理管线对照","subtitle":"Phase 2（8ab54ea）vs Phase 3（e32ea04 · 按需 3-MRT + 原包 ToneMapLut/StarBlur）","rows":[
  {"name":"改造前（8ab54ea）","tone":"warn","badge":"事后模糊糊雀斑 + PBR Neutral + 无星芒","steps":[
    ["hack","1. 事后屏幕空间 SSS 作用在最终 HDR","把雀斑、唇部水润高光与眼线连同照度一起糊软，唇部高光偏蓝发虚"],
    ["approx","2. 独立 skin_guide 引导通道重绘皮肤深度","只能从已合成像素反推扩散，无法把 Diffuse 与 Specular/Albedo 彻底解耦"],
    ["approx","3. 固定 PBR Neutral 色调映射","强金属扣去饱和漂白，银发亮带临近截顶（245），与 FFXIV 影调肩部不同"],
    ["approx","4. 纯高斯 Bloom 无 o0.w 星芒","发光武器与金属高光只有软模糊，缺乏 FFXIV 标志性的柔和四轴星芒"]
  ]},
  {"name":"改造后（Phase 3 · e32ea04）","tone":"info","badge":"按需 24B 3-MRT + 原包 ToneMapLut + 星芒","steps":[
    ["good","1. 按需 3-MRT 乘反照率前分离扩散","仅含可见皮肤时启用 3×RGBA16F（24 B/sample ≤ 32 B），单遍输出 Residual / Diffuse / √Albedo"],
    ["good","2. 4× MSAA 精确覆盖率还原 + 先合成后透明","逐样本还原 4× 覆盖、先写回皮肤再绘折射/透明/OIT/VFX，902 个轮廓像素无黑边"],
    ["good","3. 接入原包 ToneMapLut 直接求值","零每帧 CPU LUT，银发峰值 245→226 柔和滚落，现代金属饱和度保持不漂白"],
    ["good","4. o0.w 辉光权 + 复用双遍四轴 StarBlur","复用原有 glare delta 与双遍模糊零新增目标，bloom=0 时零模糊分配，透明背景零脏污"]
  ]}
]}
"""#)

#pele.diagram(r#"""
flowchart TB
    op["普通不透明几何<br/>维持原有 2 附件（Scene + Glare Delta）<br/>独立非皮肤场景（如 #30690）直接跳过 3-MRT"]
    sk["可见皮肤批次（按需 3-MRT · 24 B/sample · 4× MSAA）<br/>o0: Residual (Spec/IBL/Emissive) + o0.w 辉光比<br/>o1: LightDiffuse (乘 Albedo 前) + 投影深度<br/>o2: √Albedo (支持 >1 反照率) + 覆盖率/Profile/N·V"]
    sss["乘反照率前 SSS（透明与 VFX 之前）<br/>17-tap H/V 原包 -sss_kernel_ssst.tex 仅模糊 o1<br/>4× 逐样本去预乘写回：o0 + blurred_o1 × o2²"]
    tr["折射快照 · 半透明刘海/纱衣 · OIT · 水面 · AVFX"]
    post["原包 ToneMapLut + o0.w BrightPass + 四轴 StarBlur<br/>衔接 3D Color Grade 与单次 sRGB 编码"]

    op --> tr
    sk --> sss --> tr --> post
"""#)

### 关键工程细节：为什么能做到无黑边、不加模块、非皮肤零开销？

1. **为什么三个附件选 `3 × RGBA16F = 24 B/sample`**：
   - WebGPU 标准 `maxColorAttachmentBytesPerSample` 上限是 `32 B`，`24 B` 留有余量且兼容所有桌面与移动端浏览器 `4× MSAA`；
   - `o2` 使用 `RGBA16F` 存放 `sqrt(max(base, 0))`，不仅避免高亮度反照率被 `UNORM8` 截断，还在 `o2.a` 中编码 `coverage × (1 + (profile + 0.875 × |N·V|) / 32)`——解析后用 `floor(4 × alpha) / 4` 精确还原 `4×` 覆盖率并逐通道去预乘再平方，彻底杜绝皮肤/衣服与皮肤/背景交界处的 MSAA 黑边（实测 `c0801` 全部 `902` 个 1/2/3 采样边缘像素 HDR 覆盖一致，无阴影平面轮廓单通道误差 `< 0.005`）。
2. **非皮肤与零 Bloom 场景零额外开销**：
   - 普通不透明几何沿用原有 2 附件，皮肤批次在原引导阶段位置直接绘制一次（混合场景共两个物理不透明 Pass，每个批次仍只着色一次）；
   - `#30690` 单件独立装备在 `1×/4×` 下断言 `Diffusion` 状态不存在，额外 MRT、模糊管线与皮肤管线均为 `0`；`bloom_strength == 0` 时不创建模糊管线与 ping/pong 目标。

## 三、RTX 4070 Ti SUPER 十组实机前后对比与门禁

在 `512 × 512`、`4× MSAA`、同一探针机位下，对比 Phase 2（`8ab54ea`）与 Phase 3（`e32ea04`）：

| 代表场景与测点 | 显示 sRGB（前 → 后） | 关键量化指标（∇ 锐度 / 峰值 / Bloom 像素） | 目检与像素结论 |
| --- | :---: | --- | --- |
| **维斯纳雀斑脸** `face-freckles (278, 355)` | `184/136/111` → `175/129/106` | 雀斑区水平梯度 **`∇ 1.04 → 1.30`**（`+25%`）；开关对照保留 **`92.97%`** | **核心验证**：每颗雀斑与下唇高光都恢复锐利清晰，底脸漫反射依然温润柔和，轮廓无黑边 |
| **角色面部** `face-skin (182, 363)` | 唇光 `220/222/229` → **`237/219/211`** | 唇区红峰 `228/235/243` → **`250/234/226`**，梯度 `1.63 → 1.71` | 唇部高光不再被 SSS 糊蓝发虚，呈现干净暖润的 7.x 水润高光；睫毛与刘海锐利 |
| **银发近景** `hair-silver (175, 205)` | `154/152/149` → `146/144/141` | 亮带峰值 **`245 → 226`**，标准差 `70.4 → 62.1` | 原包 `ToneMapLut` 温和肩部滚落生效，银发亮部告别刺眼截顶，层次细腻 |
| **黑发近景** `hair-black (175, 205)` | `34/32/30` → `33/32/30` | 梯度 `3.30 → 3.26`，背景保持 `37/44/49` | 深黑发色与横向天使环完整保留，透明刘海叠在额头皮肤上零漏边 |
| **高发光武器** `emissive w2351b0006` | `127/133/240` → `123/130/237` | 峰值 `248 → 255`（`≥250` 像素 `0 → 1,109`），Bloom 调制 **`14,822`** 像素 | 蓝紫发光水晶透出柔和的 FFXIV 辉光与星芒外溢（47 轮廓外溢像素），暗金边框深邃不发灰 |
| **现代装备** `chara-modern e0900` | `146/129/104` → `140/124/100` | 最亮 10% 扣件 HSV 饱和度 **`44.14% → 44.59%`**，Bloom `1,410` 像素 | 金属扣保持色相与细腻星芒闪光，毛呢织物无泛白 |
| **暖色点光** `point-light` | `117/29/0` → `116/29/0` | 峰值 `248 → 255`，Bloom `1,611` 像素 | 胸口徽章暖橙高光获得柔和光晕，整体不糊屏 |
| **Legacy & 回归** `chara-black / chara-silver / #10074` | 背景 `37/44/49` 零漂移 | Bloom 像素 **`0 / 0 / 0`** | 普通暗皮衣、银甲与迷你阿尔菲诺零错误泛光、零回归 |

**WebGPU 槽位预算与全量门禁**：
- **全部 45 个 WGSL 模块峰值**：纹理 `16`、采样器 `10`、存储纹理 `1`、存储缓冲 `2`、绑定组 `4`、插值 `14`（模块数与全部 6 项上限均为 **0 增量**；`fs_skin` 复用 `model_organic` / `model_skinaura`，`fs_y_msaa` 复用 `sss`，`ToneMapLut` / `starblur` 复用 `postprocess`）；
- **真实浏览器 WebGPU（Dawn/Tint）**：`node scripts/check-webgpu-wgsl.mjs --deny-warnings` **45 / 45 模块 0 错误 0 警告**；
- **全量编译与测试**：四项 `cargo check --locked`（`workspace --all-targets` / `gpu-tests` / `assembly-audit` / `wasm32-unknown-unknown`）通过；`workspace` **`1,925` 过 / `0` 败**；RTX Vulkan `gpu-tests` **`836` 过 / `0` 败**；能力树与 `notist check docs` 全绿。

## 四、已知边界与后续演进空间

至此，**1:1 复刻 FFXIV 7.x 管线的 Phase 1 → Phase 3 全部收官**。以下精细项因依赖实机帧捕获或低频材质特性，明确记录为边界而非默认假设：

1. **非 Skin 材质的逐行 `.spm` 扩散**：当前 3-MRT 按需调度覆盖所有 `Skin` 家族不透明与 Alpha-Cutout 批次，暂未把 `ColorTable` 中偶见 `P8 > 0` 的非皮肤服装行强制拉入皮肤三附件通道。
2. **运行时后处理常量与 `-output_lut_p.tex`**：`ToneMapLut` 当前采用 `ffxiv_dx11.exe` 构造默认值与固定 `a = 1`（保留外部 `exposure` 与 3D `color_grade` 入口，未启用跨帧自动曝光反馈）；`starblur` 复用双遍模糊四轴对称采样，未单独抓帧标定游戏实时星芒增益与 HDR 输出表。

---

## 附录：关键改动索引与复现命令（提交 `e32ea04`）

- **3-MRT 与 Pre-Albedo SSS**：`shaders/main.wesl`、`shaders/shading.wesl`、`shaders/sss.wesl`、`src/render/model/sss.rs`、`src/render/model/pipelines.rs`、`src/render/model/context/{mod,frame,frame_plan,frame_target,pipeline_cache,view}.rs`
- **原包 `ToneMapLut` 与 `o0.w` / `starblur`**：`shaders/postprocess.wesl`、`src/render/model/postprocess.rs`
- **新增专项回归测试**：`skin_mrt_budget`、`skin_mrt_preserves_freckles_and_msaa_coverage`、`uniform_skin_energy_survives_partial_msaa_coverage`、`hdr_starblur_preserves_transparent_background_and_neutral_tone`、`brightpass_and_starblur_use_weighted_scene_highlights`、`post_pipeline_uses_hdr_intermediates_and_tone_mapped_compose`、`retail_skin_kernel_matches_profile_zero`（覆盖 profile 0/5/6）

```sh
cargo check --locked --workspace --all-targets
cargo check --locked --features assembly-audit
cargo check --locked --features gpu-tests
cargo check --locked --target wasm32-unknown-unknown
cargo test --locked --workspace
node scripts/check-webgpu-wgsl.mjs --deny-warnings
XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests -- --test-threads=3
python3 tools/capabilities/build.py --check && python3 tools/capabilities/test_build.py && node --test tools/capabilities/test_tree.mjs
notist check docs
```
