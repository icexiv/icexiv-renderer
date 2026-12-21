#import "../_components/audit/lib.not" as audit;
#import "pele" as pele;

# Phase 1 · IBL 粗糙度封顶、Legacy 双路高光与 Sheen 对齐

完成 Step 0 → Step 3 的去 Hack 架构清洗后，`icexiv-renderer` 已经拥有清爽的前向 WebGPU 底座。从本篇起，重构进入**第二阶段「1:1 复刻 FFXIV 7.x 渲染管线」**——先不推倒重做双几何遍 5-MRT，而是把眼下肉眼最刺眼的「头发/皮肤/布料边缘发油泛白」「Legacy 装备大片过爆死白」「7.x 现代装备暗布料边缘三重泛白」全部按国服 `050000` DXBC 精确对齐。

**Phase 1 聚焦四项纯前向着色公式对齐**：零新增绑定、零插值增加、完整保留硬件 `4× MSAA` 与 WebGPU 16 槽上限，直接把黑发油光点显示亮度压回深黑自然质感，并把 Legacy 盔甲/皮衣 `> 1.0` 过爆像素彻底清零。

#audit.kpi_row(r#"""
[
  ["122 → 63", "黑发油光点 (313,210) 显示 RGB 压回深黑"],
  ["1,672 → 0", "银甲 e0160 Legacy 过爆 (>1.0) 像素清零"],
  ["180 → 67", "现代衣摆 e0900 (296,260) 暗区白边消除"],
  ["45 / 45 零警", "Dawn/Tint 全量通过，零新增绑定与插值"]
]
"""#)

## 一、实测根因：油腻与泛白不是色调映射的锅，而是光照公式四处偏差

对照国服 `050000` DXBC 与 RTX 4070 Ti SUPER 逐分量能量拆解，基线 `v0.3.3`（`02d0d9b`）中肉眼最显眼的泛白与油光在线性 HDR 阶段就已形成（黑发亮斑在 `PBR Neutral` 里的去饱和因子为 `0%`）：

#audit.pipeline_compare(r#"""
{"title":"光照与环境反射公式对照","subtitle":"基线 v0.3.3（02d0d9b）vs Phase 1（a4b750f · 对齐 050000 DXBC）","rows":[
  {"name":"改造前（02d0d9b）","tone":"warn","badge":"油腻白边 + 相机瓣爆白","steps":[
    ["hack","1. 裸 Schlick 冲向 1.0 + 硬编码冷白 Rim","粗糙头发/皮肤/布料掠射角飙向 100% 反射，黑发近景 45.1% 亮度来自 env + rim"],
    ["hack","2. Studio 程序灯未做立体角能量守恒","粗糙度升高光斑变宽时峰值不降，直接把亚光表面洗灰洗白"],
    ["hack","3. Legacy 相机瓣 × 满额 F0 × 1.45·key","正对镜头即接近峰值，#30690 与 e0160 线性值冲到 1.16–1.57 爆白"],
    ["approx","4. 现代 Sheen 无辐照度调制、负球图作用不全","暗色衣摆掠射处出现 45.7% 自发光白边，与 env/rim 三重叠加"]
  ]},
  {"name":"改造后（Phase 1 · a4b750f）","tone":"info","badge":"对齐 050000 DXBC 数学","steps":[
    ["good","1. 粗糙度封顶 Fresnel + 移除假 Rim","采用 hair.3/character.3 的 max(F0, 1−r) 上限与漫反射光缓冲衰减，删除冷白 Rim"],
    ["good","2. Studio 环境灯按 (n+1)/(n₀+1) 积分归一","光滑金属保持锐利反射，粗糙头发与布料不再被程序假灯洗白"],
    ["good","3. 拆解 Legacy 真实方向光与相机辅助瓣","主光走 directionallighting.1 真实 R·L 与指数，相机瓣走 characterlegacy.3 受控补光"],
    ["good","4. Sheen 受辐照度调制 + 负球图覆及双镜面","对齐 character.3:554–605，暗区布料零自发光，保留现代金属 GGX 峰值"]
  ]}
]}
"""#)

## 二、FFXIV 7.x 原包对照与 Phase 1 精确实现

#pele.diagram(r#"""
flowchart TB
    env["1. 环境镜面与 Studio 校准<br/>F_env = F0 + (max(F0, 1−r) − F0)·(1 − |N·V|)⁵<br/>乘漫反射可见度衰减 · 删硬编码冷白 Rim<br/>Studio 双灯按 (n+1)/(n₀+1) 保半球积分"]
    leg["2. Legacy 双路镜面分离<br/>主光：directionallighting.1 真实 R·L + 湿度指数<br/>补光：characterlegacy.3 相机上移 +0.2 柔和瓣<br/>完整保留 #11 的 _s.rgb² 通道权重"]
    sheen["3. 现代装备 Sheen 与 SphereMap<br/>Sheen 归入 (1−metal) 并受直接光 + 0.6×AO 间接光调制<br/>负 SphereMap 1−mask·(map²−1) 同时调制直接与环境镜面"]

    out["单遍前向零新增绑定 · 保留 4× MSAA · 45/45 Dawn/Tint 零警告"]

    env & leg & sheen --> out
"""#)

四处改动对应的原包 DXBC 依据：

1. **粗糙度封顶 Fresnel 与环境衰减（`hair.3:445–458`、`character.3:523–536`）**：
   - 原包在环境镜面阶段以 `max(F0, 1 - r)` 封顶掠射反射率，使用 `abs(N·V)`，并乘以 `.35 + .65 * sat(sum(LightDiffuse))` 避免暗处环境反射喧宾夺主。前向路径用主光与局部漫反射辐照度近似该项，同时覆盖天气天空反射；
   - 彻底删除 `shading.wesl` 中原本附加在所有材质上的通用冷白 Rim（保留独立的 `Toon` 风格描边）；
   - `lighting.wesl` 中两盏 Studio 程序环境灯按 `(n + 1) / (n₀ + 1)` 做半球积分归一，确保高粗糙度展开时不再凭空放大总能量。
2. **Legacy 双路高光分离（`directionallighting.1:133–153`、`characterlegacy.3:118–134`）**：
   - 主光镜面沿真实方向 `L` 计算 `R·L`，指数从未经 `0.06` 下限截断的 `exp2(-Gloss / 15)` 还原并与 `10` 按湿度平方插值（当前前向干燥态取 `w = 0`）；
   - 相机辅助瓣独立于主光阴影，沿相机向上偏移 `0.2` 构造反射向量，使用原始 `Gloss` 与 `.35 + .65 * visibility` 衰减，两瓣均乘 `min(3 - 3(1 - sat(N·L))², 1)`；
   - Studio 下主光采用 `1.45 / π`、中性相机补光采用 `0.12`（随环境亮度缩放），同时完整保留 Issue #11 修复的 `_s.rgb²` 逐通道平方权重。
3. **现代装备 Sheen 与负 SphereMap（`character.3:554–605`）**：
   - 原包 `character.3` 将 Sheen 归一底色并在乘 `1 - metal` 前汇入漫反射项、再乘直接与 `0.6×` 间接辐照度；对齐后，暗色衣摆在无光或掠射边缘不再自发光；
   - 负 `SphereMap` 遮罩 `1 - mask * (map² - 1)` 按原包同时作用于直接与环境镜面，正遮罩仍独立叠加 `.8 * mask * map²`。

## 三、RTX 4070 Ti SUPER 前后逐像素实测与门禁验收

在 `512 × 512`、`4× MSAA`、完全一致的 Studio 默认机位与光照下，对比基线 `02d0d9b` 与 Phase 1 `a4b750f`：

| 代表场景与测点 | 显示 sRGB（前 → 后） | 线性 RGB（前 → 后） | 关键分量变化与目检结论 |
| --- | :---: | :---: | --- |
| **黑发油光点** `hair-black (313, 210)` | `122/120/121` → **`63/59/56`** | `0.233` → **`0.089`** | 环境镜面 `0.177 → 0.071`，假 Rim `0.038 → 0`，头顶与马尾灰白发油光圈消失 |
| **皮肤掠射点** `hair-black (285, 232)` | `189/162/150` → **`169/135/118`** | `0.548/0.400/0.346` → **`0.436/0.284/0.222`** | 环境镜面 `0.153 → 0.078`，假 Rim 归零，脸颊与手臂鬼影白边消失 |
| **Legacy 皮衣** `#30690 (272, 201)` | `244/236/226` → **`108/106/104`** | `1.156` → **`0.190`** | 全衣 `>1.0` 过爆像素 **`6 → 0`**，告别死白塑料条纹，保留细腻皮革反光 |
| **Legacy 银甲** `e0160 (304, 110)` | `249/238/225` → **`126/120/114`** | `1.570` → **`0.250`** | 全甲 `>1.0` 过爆像素 **`1,672 → 0`**，胸甲呈现自然拉丝钢甲渐变，深蓝布袖不再发白 |
| **现代暗衣摆** `e0900 (296, 260)` | `180/165/153` → **`67/49/26`** | `0.494/0.416/0.357` → **`0.087/0.061/0.041`** | Sheen `0.243 → 0.024`、env `0.181 → 0.031`、Rim 归零，恢复暖棕织物质感 |
| **现代金属扣** `e0900 (236, 316)` | `250/228/206` → **`249/227/206`** | `1.749` → **`1.669`** | 金属直接 GGX HDR 峰值完整保留，饰品依然闪亮 |
| **迷你阿尔菲诺** `#10074` 回归 | 边缘泛白进一步收敛 | — | Issue #11 外套布料干净度完全保留，衣摆与刘海冷白边消除 |

**全量门禁**：
- **真实浏览器 WebGPU（Dawn/Tint）**：`node scripts/check-webgpu-wgsl.mjs --deny-warnings` 全部 **45 / 45 WGSL 模块 0 错误 0 警告**；
- **四项编译检查**：`workspace --all-targets`、`assembly-audit`、`inspector`、`wasm32-unknown-unknown` 全过；
- **全量测试**：`cargo test --locked --workspace` **`1,921` 过 / `0` 败**，`XIV_ALLOW_GPU_TESTS=1` RTX Vulkan **`826` 过 / `0` 败**；
- **能力树与文档**：`build.py --check`、Python 9、Node 7 与 `notist check docs` 全绿。

## 四、当前边界与 Phase 2 / Phase 3 预告

1. **留待 Phase 2 的头发正面亮斑**：目检黑发刘海正面可见一处小圆斑，这是因为 Phase 1 刻意未改头发的各向同性 GGX 与 `hair.1` 材质解码；**Phase 2** 将解析 `chara_shader_param.spm` 类型表，修复 `hair.1` 4 处解码错位并落地原包 Marschner `R + TT + TRT` 三瓣与相机灯三瓣。
2. **运行时常数与湿度**：`characterlegacy.3` 中的 `cb4[2].y` 属于客户端运行时帧常量，当前 Studio 以主光 `1.45 / π`、中性补光 `0.12` 与干燥态 `w = 0` 近似，后续可结合实机抓帧进一步校准。
3. **现代金属峰值色相**：`e0900` 金属在 `PBR Neutral` 下仍有约 `10%` 高光去饱和，将在 **Phase 3** 随原包 `ToneMapLut`、乘反照率前按需 3-MRT SSS 与逐像素 `o0.w` 辉光一并收口。

---

## 附录：关键改动索引与复现命令（提交 `a4b750f`）

- **核心着色器与光照契约**：`shaders/lighting.wesl`、`shaders/shading.wesl`、`shaders/world_environment.wesl`
- **单元测试与 GPU 回归**：`src/render/model/tests.rs`、`src/render/model/material_optics_tests.rs`（含 `#30690` v0002 峰值验证、Legacy 双路验证与 Sheen 暗区零贡献断言）

```sh
cargo check --locked --workspace --all-targets
cargo check --locked --features assembly-audit
cargo check --locked --features inspector
cargo check --locked --target wasm32-unknown-unknown
cargo test --locked --workspace
node scripts/check-webgpu-wgsl.mjs --deny-warnings
XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests -- --test-threads=3
python3 tools/capabilities/build.py --check && python3 tools/capabilities/test_build.py && node --test tools/capabilities/test_tree.mjs
notist check docs
```
