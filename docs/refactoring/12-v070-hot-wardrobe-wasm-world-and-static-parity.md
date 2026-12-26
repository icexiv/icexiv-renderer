#import "../_components/audit/lib.not" as audit;
#import "pele" as pele;

# `v0.7.0` · 热试衣引擎、WASM 瘦身、大世界纵深与 ENVB/阴影/Aura 对齐

在 `v0.6.0`–`v0.6.3` 夯实了静态光学对齐、透明合批（`#50745` 稳态 60 FPS）与软渲染降档之后，我们围绕「Web 端交互秒开」「大世界场景纵深」和「静态客户端对齐补齐」四条主线并行推进了 `v0.7.0` 周期，并完成了跨轨道生命周期统合。

全量改动继续严守三条架构红线：**双 WGSL 绑定表 `[16T, 10S, 3SB, 1ST, 14]` 硬上限**、**零 Compute Shader 依赖** 与 **`1080p ≤ 256 MiB` 确定性显存账本**，同时将 WASM 产物压缩超过三分之二，并根治了 `wesl 0.4.4` 长期存在的构建非确定性问题。

#audit.kpi_row(r#"""
[
  ["4.03 MiB (-65.2%)", "WASM 裸体积自 11.57 MiB 压降（gzip 1.49 MiB · 3× 构建逐字节一致）"],
  ["0.3–4.8 ms · 104×", "原地热换染 setEquipmentStain 端到端耗时与零像素差加速比"],
  ["48 / 48 · 0 警", "真实无头 Chromium Dawn/Tint 双路径 WGSL 编译零错误零警告"],
  ["1,986 + 940", "Workspace 单元测试与 RTX 4070 Ti SUPER Vulkan 实机回归全绿"]
]
"""#)

#pele.diagram(r#"""
flowchart LR
    tb["Track B · 瘦身与确定性<br/>WESL 规范化 + 77.7 KB 着色器包<br/>WASM 4.03 MiB · 21 条管线常驻"]
    ta["Track A · 热试衣与保活<br/>原地换染/单槽换装 · keepAlive/park<br/>独立面饰 100 · 双戒 rir/ril"]
    td["Track D · 大世界纵深<br/>Top-3 探针 · 4/8 层地形<br/>双帧风摆 · 4 平面水面反射"]
    tc["Track C · 静态红利<br/>ENVB Track 9/10 007V 色彩分级<br/>阴影偏置/sSpShadowMap · 12 角色 Aura"]
    int["统一生命周期收口<br/>park() 释放至 0 B · 21 管线 0 重编译<br/>双表峰值 16T/10S · 1080p ≤ 256 MiB"]

    tb --> int
    ta --> int
    td --> int
    tc --> int
"""#)

## 一、WASM 极致瘦身、确定性构建与持久管线缓存（Track B，`e7eb80b` / `d78999b`）

### 1. 根治 `wesl 0.4.4` 构建非确定性
此前连续两次执行 `just build` 会产出不同哈希的 `.wgsl` 与 `.wasm`。根因在于 `wesl 0.4.4`（`wgsl-parse 0.4.4`）中的 `Ident(Arc<RwLock<String>>)` 按堆指针地址实现 `Hash`/`Eq`，导入模块声明顺序随 ASLR 随机漂移。我们在 `build.rs` 中扫描 `shaders/**/*.wesl` 记录源顺序索引，对全部 48 个编译模块执行 `canonicalize_translation_unit`（按固定模块序 + 源码声明序重排顶层声明并排序去重指令），使 **3 次独立干净构建（变更 `PYTHONHASHSEED`）的 48 份 WGSL、`shader_pack.bin` 与 `.wasm` 达成 100% 逐字节 SHA-256 一致**。

### 2. AST 声明去重打包与 `[profile.wasm-release]` 三维最优配比
对 `v0.6.3` `12.13 MB` WASM 的分节解剖显示，`data` 段中 48 份逐字嵌入的 `include_str!` WGSL 独占 `4.05 MB`（32 份 `model_*` 变体重复率 ~95%），`code` 段（`6.09 MB`）和未剥离符号名（`1.64 MB`）次之。

- **零新增依赖着色器打包**：将 48 份 WGSL 拆分顶层声明去重、按标识符排序后以单一 raw DEFLATE 压入 `shader_pack.bin`（`4,051,668 B → 77,663 B`，压缩 **`-98.08%`**），运行时复用 `icexiv-data` 已链接的 `flate2` 一次性解包至 `OnceLock` 缓存。
- **依赖裁剪与 `wasm-opt -O1` 实证**：将 `sha2` 移出 `wasm32`，`wgpu` 在 Web 目标改为 `default-features = false, features = ["std", "webgpu", "wgsl"]` 移除单线程无用的 `parking_lot`；新增独立 `[profile.wasm-release]`（`opt-level = "z"`, `lto = true`, `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"`）。实测发现 Binaryen `wasm-opt -Os/-Oz` 会抬高指令流熵值导致 HTTP `gzip` 反增 `+121 KB`、`brotli` 反增 `+87 KB`，而 **`opt-level = "z"` + `wasm-opt -O1`** 在裸体积、gzip、brotli 与稳态帧率上同时达到最优。

| 产物 | `v0.6.3` 基线 (`dfd3f68`) | **`v0.7.0` 最终统合 (`bc2712e`)** | 降幅 |
| --- | ---: | ---: | ---: |
| `icexiv_renderer_bg.wasm`（raw） | `12,128,005 B` (`11.57 MiB`) | **`4,221,645 B` (`4.03 MiB`)** | **`-65.19%`** |
| `icexiv_renderer_bg.wasm`（`gzip -9`） | `3,229,230 B` (`3.08 MiB`) | **`1,557,352 B` (`1.49 MiB`)** | **`-51.77%`** |
| `icexiv_renderer_bg.wasm`（`brotli -11`） | `1,624,002 B` (`1.55 MiB`) | **`1,196,386 B` (`1.14 MiB`)** | **`-26.33%`** |
| SDK `.tgz` 整包 | `3,303,405 B` (`3.15 MiB`) | **`1,634,609 B` (`1.56 MiB`)** | **`-50.52%`** |
| 嵌入着色器载荷 | `4,051,668 B`（48 份原文） | **`77,663 B`**（`shader_pack.bin`） | **`-98.08%`** |

### 3. 21 条管线常驻与按需懒编译
受 `wgpu 29.0.4` WebGPU 后端仅暴露同步 `create_render_pipeline` 的限制，本轮把 `sss`、`oit`、`visibility`（含 `TemporalAo`）、`motion`、`lens`、`mirror`、`refraction` 与 `grading` 的全部 `RenderPipeline` 统一上移至持久 `PipelineCache`（仅切 MSAA 采样数时重建），同时将 GTAO 深度金字塔、`TwoPass FurFinish`、阴影正反剔除变体和 TAA/DoF 改为严格按需懒编译。实测 WASM 初始化提速 **3.4–3.8×**（`~186 ms → 16–50 ms`），**视口 resize 管线重编译由 `5` 降至 `0`**，`#50745` 稳态帧耗无任何回退。

---

## 二、热试衣引擎、原生跨页保活与 7.0 新槽位协议（Track A，`1cd7144` / `d015ad7` / `e663fed`）

为了支撑 `icexiv-db` 全站单实例 WebGPU 架构与高频试衣间交互，本轮在不破坏任何既有 API 的前提下补齐了三块核心运行时能力：

1. **7.0 独立面饰槽（`facewear`, `100`）与左右双戒槽（`rir` `12` + `ril` `24`）**：
   - `EquipmentPiece` 新增可选 `slotVariant?: "rir" | "ril" | "facewear"`；
   - 面饰槽 `100` 与头盔 `met`（槽 `3`）完全解耦，不再互相顶替，也不触发错误的头部 EQP 遮蔽或 `/visor` 冲突；左右戒 `rir` / `ril` 分别挂载双手 `_rir.mdl` / `_ril.mdl`。
2. **原地增量换染 `setEquipmentStain` 与单槽增量换装 `setActorEquipmentSlot`**：
   - `setEquipmentStain` 仅在 GPU 侧就地重算对应材质色表 Uniform，不重建网格/骨骼、不重复读取 VFS。真机无头 Lovelace WebGPU 实测热路径命令耗时 **`0.3–1.1 ms`**（端到端 **`0.4–4.8 ms`**，较完整 `loadScene` 提速 **104×**），新增 VFS 读取 `0` 次、GPU 上传 `0 B`，与整场重建逐像素差异 **`0 px`**。
   - `setActorEquipmentSlot` 原地替换或脱下单个装备槽，复用已加载骨架、素体/脸/发、其他未动槽位网格与当前动画时间轴相位，并自动重算 EQP、PartialRig 与 `/visor`。实测 WebGPU 提速 **4.8–24.1×**，逐像素差异 **`0 px`**。
3. **原生跨页保活 `keepAlive` / `park()` / `resume()` 与有界 LRU 缓存治理**：
   - `<icexiv-viewport>` 新增 `keepAlive`（映射 `keep-alive` 属性，默认 `false` 保持旧销毁语义）、`park()`、`resume()`、`detach()`、`attach()` 与 `setCacheBudgets()`。
   - 跨轨道集成提交 `60eed1c` 将 Track D 的 `prev_wave`、多高度水面反射目标以及 Track C 的 `GradeTargets` 全部纳入 `park()` 瞬态回收，实测挂起态瞬态显存从 `48–65 MiB` 归零至 **`0 B`**，同时保留 **`21/21` 条持久管线零重编译**，恢复首帧逐像素差异 **`0 px`**；100 次连续混合换装/换染/切页/停靠浸泡测试下 GPU 与 JS VFS LRU 均稳定收敛，零 OOM、零 `uncapturedError`。

---

## 三、大世界渲染纵深（Track D，`32e7907` / `4aef60e` / `41099e8` / `366dd50`）

针对完整地图/主城场景与单件预览的不同负载，全部大世界增强均按需启用，**单件装备与无水面预览零额外显存分配**：

- **逐像素 Top-3 `EnvLocation` 体积探针混合（`32e7907`）**：突破全局单/双探针边界，支持每个受光表面按空间体积权重混合最多 3 组环境探针（`max_err = 0.0`）。
- **`terrain.shpk` 4/8 层 splat 与 RNM 宏观法线（`4aef60e`）**：将地形材质正式路由至 `Bg` 管线，接入 `TEXCOORD5` 权重混合 4/8 层地表漫反射与法线，并以 Reoriented Normal Mapping 叠加宏观法线细节。
- **双帧 `bg_wave_field` 修复 `prop_wave` TAA 速度（`41099e8`）**：在 `MotionPass` 记录上一帧动态波场参数，使随风摆动的植物/旗帜产出精确逐顶点屏幕速度，运动区 TAA 残影误差由 `3.962` 降至 **`0.861`（`-78.3%`）**。
- **多高度聚类平面水面反射与对齐焦散（`366dd50`）**：自动按水面高度聚类（最多 4 平面），复用 `refraction_color` 2D 纹理数组完成分平面镜像渲染并对齐水下焦散；1080p 4 平面全开仍严控在 **`250.58 MiB ≤ 256 MiB`**。

---

## 四、Track C 三项零抓帧静态客户端对齐红利（`dda57c5` / `e17f98f` / `bc2712e`）

在整理 RenderDoc 双帧抓帧工具包期间，对国服 `ffxiv_dx11.exe` 与 `050000` 全部 319+ 着色器包做二次深度反汇编时，挖出 3 项无需任何动态抓帧即可 1:1 闭合的高收益对齐项，已一并纳入 `v0.7.0`：

| 项 | 客户端静态实证依据 | `v0.7.0` 落地改动 | 实机验证结果 |
| :---: | --- | --- | --- |
| **R3 · 真实 `ENVB` 色彩分级与色调映射** (`dda57c5`) | 全扫 `050000` 证伪「32³ 3D 色彩分级 LUT」猜想（仅 `toneadjust.shcd` 有 16³ 色盲辅助 LUT）；客户端实际使用 **`ENVB Track 9` → 1024×1 `ToneMapLut`**（`exposure²`、`10^(rate-1)`、`range = 4.0`）与 **`ENVB Track 10`（92 B/key + Dawntrail `"007V"`）→ 256×1 CPU 曲线 + 8 矩阵 `M_main` + 2 矩阵 `M_dark` `ColorFilter_DarkBlend`** | 在 `src/scene/world_environment/color_filter.rs` 自包含实现 Track 9/10 解析、8 矩阵精确乘序与 256×1 曲线，在 `shaders/postprocess.wesl` 落地 `color_filter_fs`（仅占 `[6T, 1S]`，Studio 恒等零开销绕过） | 国服 `genv_s1t1.envb` 利姆萨夜晚关键帧（`sat = -0.3`）实测色度由 `27.71` 压至 **`12.43`**（`25,585 px` 准确生效）；Studio 保持 `0 B` / `0 diff`；`park/resume` 0 重编译 |
| **R6 · 阴影偏置默认表与 `sSpShadowMap` 跟随** (`e17f98f`) | `ffxiv_dx11.exe` `2c3713` / `2d3ba0` 提取 `g_ShadowBiasParameter` 默认值（`Chara 0.0 / BG 0.05 / Hair&Fur 0.025 / Angle cos 1.0`、正交 `0.007`、透视级联 `0.01/0.01/0.02/0.04`）；`2bc390` 证实 `sSpShadowMap` 为跟随阴影档位的方图 `W × W`（`512²/1024²/2048²`） | 无损复用 `CameraUniform` / `GpuLight` 空闲填充位保持 3232 B 冻结 ABI；新增 `ShadowResolution` 与 `ShadowBiasParams` 标定入口，接入 `visibility.wesl` / `point_shadow.wesl` / `shading.wesl` | `512² / 1024² / 2048²` 三档全覆盖，无阴影痤疮或悬浮偏移回归；全档含 4 平面水面 1080p 显存严格 `≤ 246.58 MiB` |
| **R5 · 全 12 角色 SHPK `ApplyAuraColor` 覆盖** (`bc2712e`) | `050000` 全扫确认 `ApplyAuraColor` 覆盖全部 12 个角色 SHPK（+ `crystal`），而原 `instance.rs:221` 仅放行 `skin`/`character`/`characterlegacy` 3 个，导致头发、瞳孔、眼镜缺失冰冻/石化/Aura 覆层 | 将 `material_accepts_aura` 补全至全族 12 个角色 SHPK + `crystal.shpk`，打通 `OrganicParams::Hair → Aura` 与 `refraction.wesl` 玻璃件战斗状态着色 | `hair`/`iris`/`characterglass` 在 `Frozen`、`Petrified`、`Metallize` 与 `g_AuraParam` 下均完整生效；非 Aura 默认态 `0 px` diff |

---

## 五、剩余实机抓帧边界与附录

### 仍需 2 帧（+1 可选帧）RenderDoc 抓帧标定的运行时黑盒
以下 4 项无法从静态反汇编唯一确定（数值由运行期 UI/区域脚本/VFX 表动态灌入），相关双帧操作卡与自动化解析脚本已归档备齐，后续拿到实机 `.rdc` 即可直接回填标定常量：
1. **R1**：试衣间 / 捏脸 / 美容师各自激活 `offscreen_reflection` 8 槽表中的 Preset 0 还是 Preset 1，以及运行期 `g_CameraLight` 与方向主光覆写值；
2. **R2 / R4**：`Post+4090` 逐像素星芒遮蔽实时值与雨天/入水湿身 CPU 权重曲线；
3. **R5（数据面）**：5 类战斗状态各自的 256 B `g_AuraParam` / 368 B `g_DissolveParam` 浮点向量与动态绑定贴图内容；
4. **R6 / R7（交叉复核）**：大世界运行期 `sSpShadowMap` 包裹半径、各向异性切线旋转及 R3 色彩矩阵运行期零误差对账。

### 附录：统合后全量门禁与 1080p 显存账本（HEAD `bc2712e`）

| 验证维度 | 实测结果 |
| --- | --- |
| `cargo check --locked` 全矩阵 | `5/5` 通过（native / wasm32 / gpu-tests / assembly-audit / inspector，0 warning） |
| `cargo test --locked --workspace` | `1,986 passed, 0 failed`（`icexiv-avfx` 1,176 + `icexiv-renderer` 810） |
| RTX 4070 Ti SUPER Vulkan 实机回归 | `940 passed, 0 failed`（全量 933 + `hot_wardrobe` 6 + `eye_rendering` 1） |
| 无头 Chromium WebGPU（Dawn/Tint） | `48 / 48` WGSL 模块 `0 error, 0 warning`（`OUT_DIR` 与 `shader_pack.bin` 解包双路径） |
| Web SDK 与能力目录单测 | `web/*.test.mjs` `32/32` + `tools/capabilities` `9+7` 全绿 |
| 双 WGSL 绑定表峰值 | Naga Reachable 与 Pipeline Layout 均为 `[16T, 10S, 3SB, 1ST, 14]`，Compute `0` |
| 3× 干净构建确定性 | `48 WGSL` + `shader_pack.bin` + `.wasm` 3/3 逐字节 SHA-256 一致 |
| 1080p 显存账本（硬顶 `256 MiB`） | Low `39.55 MiB` · Medium `120.63 MiB` · High+TAA `185.89 MiB` · `High2048` 阴影 `203.74 MiB` · `Low512`+4 平面水面 `246.58 MiB` · `park()` 挂起 **`0 B`** |
| Nix Flake 复现检查 | `nix flake check --no-update-lock-file`（`native`/`inspector`/`sdk`/`site`/`action-import`）全绿 |
