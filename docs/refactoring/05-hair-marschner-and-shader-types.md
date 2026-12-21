#import "../_components/audit/lib.not" as audit;
#import "pele" as pele;

# Phase 2 · Hair Marschner 三瓣、`.spm` 类型表与现代 PBR / 皮肤 / 点光对齐

Phase 1 清除了边缘发油、假 Rim 和 Legacy 过爆之后，肉眼最显眼的差距收敛到了四件事上：**头发正面仍残留圆形塑料光斑**、**挑染通道误读粗糙度导致整头染棕**、**缺少原包 `chara_shader_param.spm` 类型参数表**，以及**技能与场景点光源只有漫反射而没有高光**。

**Phase 2 全部在单遍前向框架内落地**：完整逆向并解析国服 `common/graphics/chara_shader_param.spm`、核实 `hair.shpk` 顶点流与 `hair.1` 四处解码、实装原包 Marschner `R + TT + TRT` 各向异性发丝三瓣（主光 + 相机辅助瓣），同步对齐现代 `character.shpk` / `skin.shpk` 表面参数与点光源直接镜面——**零新增纹理、零新增采样器、零新增 Storage Buffer**，WebGPU 全局插值上限维持 `14 / 15`。

#audit.kpi_row(r#"""
[
  ["117 → 68", "黑发额前圆形塑料光斑消退，化作横向天使环丝带"],
  ["Normal.b 独立", "头发挑染与粗糙度 Mask.g 彻底解耦，恢复渐变发梢"],
  ["121 → 248", "点光源补齐直接镜面，金属胸针与发丝重现暖色反光"],
  ["0 新增槽位", "45 / 45 Dawn/Tint 零警告，1,925 + 833 项测试全绿"]
]
"""#)

## 一、原包取证：`chara_shader_param.spm` 与 `hair` 顶点流

动手改着色器之前，先从国服客户端只读核实了此前未确认的两处硬参数，拒绝拍脑袋填魔术数：

### 1. `chara_shader_param.spm`（2,464 B）与 GPU 128 B 类型表

`common/graphics/chara_shader_param.spm` 的文件头占 32 字节，内含 `16 列 × 32 行`（每源行 64 B，末尾 15 行为空）。结合 `ffxiv_dx11.exe` 加载逻辑（`0x14027bb00–0x14027bcce`），客户端通过初始值为 `0`、无末尾取反的 CRC32 列哈希将源行重排到 GPU 端 `g_ShaderTypeParameter`（`t3`，stride = `128 B`，槽位按 `(group << 5) + id` 编址，`CHARA` 组号为 `1`，即 `ID = 32..63`），并把 `P36 / P40 / P44` 三个角度偏移现场乘以 `π / 180` 转为弧度：

| 类型 ID | `P0` 光照模型 | `P4` SSS 编号 | `P8` 扩散宽 | `P12` 背光权 | `P28` 开关 | `P48` 毛长 | `P60` SSS 强度 | 对应材质用途 |
| :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: | --- |
| `32` | `0` (DEFAULT) | `0` | `0` | `0` | `0` | `0` | `0` | 默认现代角色装备 |
| `33` | `0` (DEFAULT) | `0` | `0.5` | `1.0` | `0` | `0` | `1.0` | 角色身体与面部皮肤（`skin.0`） |
| `35` | **`1` (HAIR)** | `5` | `0` | `1.0` | `0` | `0` | `0` | **唯一头发类型**（`hair.1/.3`） |
| `36 / 37 / 38 / 40 / 45 / 46` | `0` (DEFAULT) | `5` | `0` | `0.5` | `0` | `0.6–15` | `0` | 毛绒与绒面梯度类型 |
| `41 / 42 / 43` | `0` (DEFAULT) | `0 / 0 / 6` | `1.0` | `0 / 0 / 1.0` | `1 / 0 / 0` | `0` | `1.0` | 次表面与双瓣扩展材质 |
| `44` | `2` (LEGACY) | `0` | `0` | `0` | `0` | `0` | `0` | 旧版 `characterlegacy` |
| `47` | `3` (HALF) | `0` | `0.5` | `1.0` | `0` | `0` | `1.3` | 虹膜（`iris.1` 固定写入 `47`） |

其中所有发丝 Marschner 常数均来自实测原包表：`P32 = 0.8`（散射着色偏移）、`P36 / P40 / P44 = 13° / 14° / 15°`（`0.22689 / 0.24435 / 0.26180 rad`）、`P52 = 0.7`、`P56 = 0.3`。

### 2. `hair.shpk` 顶点流与 UV 通道核查

反汇编 `hair.shpk` 的 192 个顶点着色器（如 `VS101` / 蒙皮 `VS185`）确认：
- `hair.1:88–98` 用于重构发丝切线 `normalize((N × v7) × N)` 的输入 `v7`，正是 MDL 的 `TANGENT0`（`usage 5, index 0`，即 `flow0`），按 `2x - 1` 解码并经模型矩阵线性部分变换后传入片元；缺失时安全回退到 `N`；
- `v2.xy` 与 `v2.zw` 分别对应 `TEXCOORD0` 的前后两对 UV（`uv0` / `uv1`）；扫描 `c0201` 128 款发型首 LOD0 子网格显示：127 件 Hair MTRL 的 `g_DiffuseColor` 均覆写为 `1.4`，125 件带有 `flow0`，5 件存在 `uv0 ≠ uv1`（如 `h0144`）。

## 二、改造前后对照与着色架构

#audit.pipeline_compare(r#"""
{"title":"材质解码、头发与点光渲染对照","subtitle":"Phase 1（0845df6）vs Phase 2（2e29abb · 接入 .spm 与 Marschner 三瓣）","rows":[
  {"name":"改造前（0845df6）","tone":"warn","badge":"各向同性 GGX + 错通道挑染 + 点光无高光","steps":[
    ["hack","1. 头发沿用通用各向同性 GGX","正面额前出现生硬圆点，没有横向丝绸光带；忽略 MDL flow0 方向流"],
    ["hack","2. hair.1 四处解码错位","o1.x 线性读 M.r；挑染误复用 Mask.g（粗糙度），一开挑染整头变棕；漏 M.a²·vertex·1.4²"],
    ["approx","3. 缺 .spm 类型表，皮肤用经验 wrap","皮肤靠手调三通道 wrap 半径与双 GGX 常数，未读原包 ID33/ID35 参数与透射核"],
    ["hack","4. Effector / 点光源只有 diffuse / π","技能光与场景点光打在金属甲胄和发丝上完全没有镜面反光"]
  ]},
  {"name":"改造后（Phase 2 · 2e29abb）","tone":"info","badge":"原包 .spm + Marschner 三瓣 + 全族点光镜面","steps":[
    ["good","1. 运行时解析 .spm + 静态兜底表","原生与 WASM 共用 spm.rs，按 CRC32 重排 128B 类型表，零新增纹理与 Storage Buffer"],
    ["good","2. hair.1 解码归位 + Marschner R/TT/TRT","Normal.b(UVzw) 独立挑染、flow0 构造世界空间发丝切线，主光与相机灯双路三瓣"],
    ["good","3. 现代 PBR 与皮肤接入 .spm 与色彩 AO","对齐 F0、GGX α/k、character.3 色彩 AO 幂及 ID33 皮肤背光（采样原包 -sss_kernel_ssst.tex）"],
    ["good","4. 点光源按材质族补齐直接镜面高光","复用阴影衰减与灯色，按 Modern GGX / Legacy / Hair Marschner 分流计算点光高光"]
  ]}
]}
"""#)

#pele.diagram(r#"""
flowchart TB
    spm["common/graphics/chara_shader_param.spm<br/>CRC32 列哈希重排 → 128 B 类型表（附静态兜底）"]
    hair["Hair (ID 35 · P0 = 1)<br/>M.r² · Normal.b(UVzw) 挑染 · M.a²·1.4² 发色<br/>flow0 → (N × v7) × N 发丝切线<br/>主光 + 相机灯 Marschner R / TT / TRT"]
    pbr["Modern PBR & Skin (ID 32 / 33 / 47)<br/>character.3 色彩感知 AO 幂 · P28 双瓣 · HALF(ID47)<br/>Skin ID33 解码 + 原包 ssst 核背光透射"]
    pt["多点光 / Effector 直接镜面<br/>按材质族分流 GGX / Legacy / Marschner<br/>复用距离衰减与点光阴影"]

    out["WebGPU 预算：16 纹理 · 10 采样器 · 2 Storage · 14 插值<br/>Dawn/Tint 45/45 零错误零警告"]

    spm --> hair & pbr
    hair & pbr & pt --> out
"""#)

## 三、RTX 4070 Ti SUPER 九组实机前后对比与门禁

在 `512 × 512`、`4× MSAA`、完全一致的 Vulkan 探针下，对比 Phase 1（`0845df6`）与 Phase 2（`2e29abb`）：

| 代表场景与测点 | 显示 sRGB（前 → 后） | 直接镜面线性 RGB（前 → 后） | 目检与像素结论 |
| --- | :---: | :---: | --- |
| **黑发额前光斑** `hair-black (186, 237)` | `117/114/110` → **`68/66/64`** | `0.171` → **`0.023`** | 额前生硬圆形塑料亮斑消退，高光沿横向发丝重新分布 |
| **黑发天使环带** `hair-black (270, 191)` | `28/26/25` → **`44/43/41`** | `0.002` → **`0.011`** | 发箍下方浮现柔和的 FFXIV 7.x 横向丝绸天使环光带 |
| **银发高光带** `hair-silver (270, 191)` | `196/193/190` → **`244/241/237`** | `0.001` → **`0.126`** | 银发发丝走向与横向高光层次清晰分离 |
| **头发挑染** `hair-highlight (329, 240)` | 整头误染棕 → **黑根渐变红棕发梢** | `0.00011` → `0.00027` | 彻底修复错用 `Mask.g` 的老 Bug；双 UV 发型 `h0144` 额外验证 3,003 像素独立受 `Normal.b` 控制 |
| **面部与皮肤** `face-skin (160, 294 / 181, 363)` | 脸颊 `186/151/132 → 189/161/146`<br/>下唇 `143/99/94 → 228/235/243` | 脸颊 `0.018 → 0.063`<br/>下唇 `0.068 → 0.719` | 摆脱哑光泥塑感，呈现 7.x 嘴唇水润高光与细腻鼻梁/脸颊光影 |
| **暖色点光镜面** `point-light (290, 173)` | `121/98/60` → **`248/141/92`** | `0.103/0.067/0.030` → **`1.339/0.277/0.056`** | 胸口金属徽章与刘海发丝首次反射出鲜明的暖橙色点光高光 |
| **现代装备** `chara-modern (237, 315 / 296, 260)` | 金属 `247/235/222 → 254/248/241`<br/>衣摆 `67/49/26 → 54/35/3` | 金属 `1.19 → 7.06` | 织物色彩 AO 层次更深沉扎实，金属饰品更锐利 |
| **Legacy 回归** `chara-black / chara-silver` | `108/106/104` / `126/120/114` | `0.002` / `0.007` | Phase 1 成果完全无漂移，皮衣与银甲采样点逐字节不变 |
| **迷你阿尔菲诺** `#10074` 回归 | `128/124/121` → **`128/124/121`** | `0.156` → **`0.156`** | 全幅 `MAE = 0.000`，零变化像素，Issue #11 零回归 |

**WebGPU 槽位预算（45 模块 512 入口 Naga 审计 + Chromium Dawn/Tint 实编）**：
- **全部模块峰值**：纹理 `16 → 16`、采样器 `10 → 10`、存储纹理 `1 → 1`、存储缓冲 `2 → 2`、绑定组 `4 → 4`、插值变量 `14 → 14`（仅 `Organic` 新增 1 个发丝方向插值量于 `location 13`，正式模型 `12 → 13`）；
- **内存增量**：PBR 材质 Uniform `+1,536 B`、Organic `+48 B`；
- **全量门禁**：`cargo check --locked`（`workspace --all-targets` / `gpu-tests` / `assembly-audit` / `wasm32-unknown-unknown`）全过；Dawn/Tint **45 / 45 零错零警**；`workspace` **`1,925` 过 / `0` 败**；RTX Vulkan `gpu-tests` **`833` 过 / `0` 败**；能力树校验与 `notist check docs` 全绿。

## 四、边界说明与 Phase 3 衔接

1. **皮肤明暗交界与现代金属/唇彩峰值**：本阶段刻意未改渲染通道数，皮肤仍沿用事后屏幕空间扩散，而现代金属局部直接镜面峰值（`7.06`）与唇部高光仍经 `PBR Neutral` 压缩；**Phase 3** 将通过**按需轻量 3-MRT 乘反照率前 SSS**（只模糊 `LightDiffuse`，保留 `4× MSAA` 与皮肤细节锐度）与原包 `tonemaplut.0` / `tonemapping.0` 色调曲线及 `o0.w` 逐像素星芒辉光统一收口。
2. **尚未抓取游戏运行时帧常量**：`hair.3` 相机辅助瓣当前沿用 Studio 补光系数 `0.12` 与干燥态 `w = 0`，点光分支优先覆及常规 GGX、Legacy 与 Marschner 三瓣（未单拆点光 HALF / P28 双瓣），后续若接入实机抓帧数据可进一步微调常量。

---

## 附录：关键改动索引与复现命令（提交 `2e29abb`）

- **`.spm` 解析与材质加载**：`src/assets/formats/spm.rs`、`src/assets/loaders/material.rs`、`src/assets/loaders/texture.rs`、`src/assets/model.rs`
- **Uniform 与渲染绑定**：`src/render/model/material/bind_groups.rs`、`src/render/model/material/params.rs`、`src/render/model/material/uniforms.rs`
- **WESL 着色器**：`shaders/bindings.wesl`、`shaders/main.wesl`、`shaders/surface.wesl`、`shaders/lighting.wesl`、`shaders/shading.wesl`
- **新增测试**：`spm_offsets_hashes_and_truncation`、`retail_character_types`、`hair_highlight_uses_normal_blue_independently_of_roughness`、`point_specular_uses_shadowed_attenuation_and_material_lobes`、`retail_hair_highlights_and_strand_direction_are_independent`、`retail_point_light_reflects_on_metal_without_diffuse`、`retail_shader_types_match_fallback_and_marschner_stays_finite`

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
