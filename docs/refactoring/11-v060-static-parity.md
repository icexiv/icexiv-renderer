#import "../_components/audit/lib.not" as audit;
#import "pele" as pele;

# `v0.6.0` · 十项纯静态客户端对齐修复与能力目录同步

在 `v0.5.0` 落地 W0–W3 全套管线骨架之后，我们借助 REA 离线证据链（国服 `2026.11.25.0000.0000` `ffxiv_dx11.exe` + `050000` DXBC 反汇编与 `000000`/`040000` 原包解包）对 `v0.5.0` 的全部新通道做了一次逐行对照复审。这轮审查没有引入任何抓帧黑盒猜测，而是精准定位了 **10 项纯静态、零抓帧即可直接修准的高 ROI 偏差**（含 4 项肉眼立竿见影的 P0 视觉硬伤、5 项 P1/P2 光学/阴影/GTAO/动态自发光补齐，以及 `tools/capabilities/catalog/` 中 12 处滞后条目）。

全部分支提交在严守 **双 WGSL 绑定表 `[16T, 10S, 3SB, 1ST, 14]` 硬上限**、**零 Compute 依赖** 与 **`1080p ≤ 256 MiB` 显存账本** 的前提下完成，并在逐图视觉复检中顺手揪出并根治了 `GameSqrtUnorm` 模式下的四重连锁起雾根因。

#audit.kpi_row(r#"""
[
  ["48 / 48 · 0 警", "真实 Chromium WebGPU（Dawn/Tint）全量 WGSL 编译零错误零警告"],
  ["185.89 MiB", "1080p High+TAA 显存账本（新增 5 级 GTAO 深度金字塔仅 +1.32 MiB）"],
  ["0 新增槽位", "双 WGSL 绑定表峰值牢牢保持 16T / 10S / 3SB / 1ST / 14 位置"],
  ["864 / 864", "RTX 4070 Ti SUPER Vulkan GPU 回归与 1,958 项 Workspace 单测全绿"]
]
"""#)

## 一、四项 P0 级视觉核心静态修复（`a22598c` + `1b2ce28`）

这 4 项偏差每一条都有客户端 DXBC/EXE 的逐指令锚点，且在同机位前后对比中直接肉眼可见：

| 编号 | 修复项 | 旧实现（`v0.5.0`）的问题 | 客户端静态实证与 `v0.6.0` 修复 | 实机对照变化 |
| :---: | --- | --- | --- | --- |
| **P0-1** | **不透明毛绒误触 `furblur.1` 过糊** | `shaders/main.wesl` 将 `g2_alpha` 写死为 `0.0`，导致所有不透明毛绒都多走了一遍 `3×3` 模糊 | 几何阶段全写 `G2.a = cb3[0].w`（正常角色为 `1.0`），`furblur.1:14-21` 遇 `mean > 0.999` 直接 `discard`（它实为**淡出角色 Dither 去抖动**）。改为 `saturate(input.modulation.a * fur_composite_alpha)` 且默认 `1.0` | 冬季护耳帽 `hat-4-fur` `MaxDiff 41`，毛簇锐度回归；淡出角色（`0.5`）仍正常平滑 |
| **P0-2** | **探针 Mip 多糊 1 级 & 拆摄影棚压暗 hack** | `reflection.wesl` 粗糙度 Mip 误用 `7.0`（上限 L7），且 `shading.wesl` 残留 `mix(0.82, 0.24, r)` 与 `mix(0.95, 0.28, r)` 压暗 | 全客户端（含 `characterreflection.3`）均为 `6.0 * (1 - (1 - r)²)`（上限 **`L6`**）且无粗糙度压暗；同步补全 `AmbientParam[5]`（`B5.x/y/z` 与 `3π/4` 混合支路） | `r=0.45` 试衣间探针球 `MaxDiff 51`，室内反射清晰恢复；粗糙 PBR 金属 `MaxDiff 48` |
| **P0-3** | **`GameSqrtUnorm` 星芒空间与 `o0.w` 辉光对齐** | `bloom_tap` 产出 `sqrt` 值被直接加进线性 HDR（暗底偏亮 ~2.2×），且有 `peak - 1` 截断与漏写 `glare_delta` | 补齐全部光照材质（含 `characterlegacy` 与天空）无条件写纯高光+自发光 `o0.w`、SSS `rate > 0` 守卫、`brightpassfilterupdate.0` + `glaresource.0:31` 平方回 `sqrt` 空间、实证 `cMergeWeight.z = 10.0`（`0x1428aa298`）及直通 4×4 `BrightPass` 星芒源 | 暗底 `g=0.2` 输出由 `0.529` 校准至 `0.198`；实装/蓝底 `game_solid` 像素零泛白起雾 |
| **P0-4** | **`iris.3` 眼圈 10× 发光与眼白/环色平方** | 裸加 `ring_emission`，`white_eye` 与材质覆写环色未平方，缺 `SkinColor` 眼白调制与 `OptionColor` 虹膜混色 | 按 `iris.3:505-554` 补齐 `1 + 9·sat((luma(amb)-0.02)*3.5714)` × `max(luma(diff), 1.0)` × `dynamic_emissive` 三乘子；按 `iris.1:93-110` 平方 `0x11C90091`/`0x58DE06E2` 并接入 `0x1A60F60E`/`0x29253809` | 敖龙发光眼圈 `MaxDiff 134` 通透发亮；夕雾金环 `MaxDiff 38` 还原饱和琥珀金 |

> **视觉复检记录（`1b2ce28`）**：首轮移除 `peak - 1` 门限后，逐图检查 `P0-3` 对比图时暴露出整片中蓝背景泛白起雾。回溯客户端 `character.3:607-620`、`brightpassfilterupdate.0:17-26` 与 `glaresource.0:30-31` 才确认：`o0.w` 是**仅含高光+自发光的辉光权重**（绝非表面不透明度），且客户端在 `BrightPass` 后会经 `GlareSource` 平方回 `sqrt` 空间并配合 `cMergeWeight.z = 10.0` 合成。四项连锁根因一并修复后，蓝底 `[71, 104, 140]`、黑皮大衣与实机武器全部做到零起雾。

#pele.diagram(r#"""
flowchart LR
    lit["全材质着色（含 Legacy 与天空）<br/>无条件写出仅高光+自发光 o0.w"]
    bp["BrightPass (GameSqrtUnorm)<br/>L^0.25 × o0.w × mask ≥ 2.5/255"]
    gs["GlareSource 平方还原<br/>sqrt(L) × (o0.w × mask)²"]
    star["直通 4×4 降采样 → 4 向彩虹 StarBlur<br/>GlareMerge (cMergeWeight.z = 10.0)"]
    tm["sqrt 空间合成 → 平方回线性 HDR<br/>ToneMapLut → 末级 sqrt 输出"]

    lit --> bp --> gs --> star --> tm
"""#)

## 二、五项 P1 / P2 光学、阴影、GTAO 与自发光对齐（`e11d7f7`）

1. **`sss.wesl` 硬件双线性采样与 X/Y 两遍混回**：将 `textureLoad(..., round(...))` 替换为浮点 UV `textureSampleLevel(..., linear_clamp, uv, 0.)`，消除中远景半径 `< 16 px` 时的散射阶梯跳变；同时按 `subsurfaceblur.0:355` / `.2:351` 在 X、Y 两遍末尾分别混回 `mix(center, blurred, weight)`，精确对齐非皮肤行（`w < 1`）的交叉轴权重（实包对照 `actor`/`mixed`/`hood` `MaxDiff 27–34`）。
2. **局部点/聚光 `-attenuation.tex` + `1/d^p`、线性聚光锥与接收面法线偏置**：在 `shaders/camera.wesl` 内置国服 `common/graphics/texture/-attenuation.tex` 完整 128 字节尾表（`u ≤ 0.5` 恒 `1.0`，**0 新增纹理槽**）；聚光锥角按 `spotlighting.shpk` PS32 原始 DXBC 改为线性斜坡 `saturate((cos - outer) / max(inner - outer, 1e-5))`；`shaders/point_shadow.wesl` 补齐接收面角度自适应法线偏置（毛发/毛绒减半），消除掠射面阴影痤疮。
3. **`characterlegacy` 专属环境高光与 `HALF` 阴影 `0.04` 下限**：Legacy 路径拆回 `characterlegacy.3:228-277` 专属公式（`pow(1 - |N·V|, 4)`、常数 `0.679061115`、`mad_sat` 亮度调制与 `mean(spec_tint)²`）；`P0 == 3`（`HALF`）补齐 `directionallighting.1:126-128` 的 `max(key_visibility, 0.04)` 下限。
4. **GTAO 5 级线性深度金字塔 + Hilbert/R2 时域旋转噪声 + High 6×3 切片**：在 **0 Compute Shader** 前提下，以纯片元通道构建 5 级 `R16Float` 加权线性深度 Mip（1080p High 仅增 **`1.32 MiB`**、Medium 仅 **`0.33 MiB`**）；引入纯 WGSL 64×64 Hilbert 索引 + `288 * (frame & 63)` + R2 准随机 + 黄金比例步长抖动，彻底消除静态 2×2 Bayer 空间条纹，并补充厚度启发衰减与 High 档 `6 切片 × 3 步` 升级。
5. **`g_MaterialParameterDynamic` 统一覆盖**：`shaders/shading.wesl` 在启用动态自发光标记时同步作用于 `source_emissive`、`unscaled_emissive` 与 `ring_emission`（`iris` 避免重复乘算），覆盖 11 个角色着色包。

## 三、能力目录同步与剩余边界（`33cc9b5`）

- **能力目录 12 处过时条目全部刷新**：同步更新 `tools/capabilities/catalog/{01,03,06,07}-*.json`（补齐 `GMP`/`SPM`、Marschner 三瓣、`CubeArray` 双层探针、16 盏局部点/聚光、4 级 CSM + PCSS + 5 级深度 Mip GTAO、逐物体速度 TAA、W0 三档预算与 `G_IRIS_RING_OVERRIDE_COLOR` `0x58DE06E2`，并将 `material.shpk.skin` 升级为 `supported`）。
- **本轮未触碰的 7 项运行时黑盒（需极简 2 帧实机抓帧锁死）**：试衣间/美容师实机探针与 `AmbientParam[5]`/`CameraLight` 常量、`Post+4090` 逐像素遮蔽与最终 RTV 格式、`ENVB` 3D LUT 实值、天气/入水湿身权重曲线、5 类战斗状态真实覆盖贴图、`sSpShadowMap` 角色专影触发边界，以及各向异性切线旋转与室内默认衰减档。

## 附录：实测门禁与量化对照总览

| 验证维度 | 实测结果 |
| --- | --- |
| `cargo check` 全矩阵 | `5/5` 通过（native / wasm32 / gpu-tests / assembly-audit / inspector） |
| `cargo test --locked --workspace` | `1,958 passed, 0 failed` |
| RTX 4070 Ti SUPER Vulkan `gpu-tests` | `864 passed, 0 failed`（863 lib + 1 眼部专项回归） |
| 真实 Chromium WebGPU（Dawn/Tint） | `48 / 48` WGSL 模块 `0 error, 0 warning` |
| 能力树与 Web 协议单测 | `34 / 34` 通过 |
| 双 WGSL 绑定表峰值 | `[16T, 10S, 3SB, 1ST, 14]`（严格满足硬上限） |
| 1080p 显存账本 | High+TAA `185.89 MiB` / Medium `120.63 MiB` / Low `39.55 MiB`（全档 `≤ 256 MiB`） |
