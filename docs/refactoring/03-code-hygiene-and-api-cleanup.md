#import "../_components/audit/lib.not" as audit;
#import "../_components/pele/lib.not" as pele;

# Step 3 · 大文件拆分、API 收敛与命名收尾（设计方案）

> **当前状态**：进行中（已依此方案派工实施，完成后将补齐前后行数量化、符号清点与全量回归数据）。

经过 [Step 0](00-gpu-color-table.md)、[Step 1](01-context-and-frame-orchestration.md)、[Step 2A](02a-material-families.md) 与 [Step 2B](02b-hardware-textures.md)，GPU 侧与渲染管线里的结构性 Hack 已经全部连根拔除。

**Step 3 是「去 Hack 架构重构」的最后一步收尾**：不改动着色器算法、不动 GPU 绑定布局，专门清理四块长期拖慢日常开发与代码阅读体验的工程债务——巨型文件里的内联测试、组合爆炸的 `VfxPlayback` 推进入口、`outfit.rs` 双轨穿搭遮蔽逻辑，以及通用渲染/资产层残留的 `weapon_*` 历史命名。

#audit.kpi_row(r#"""
[
  ["~50k 行", "拟从核心生产文件剥离的内联测试体量"],
  ["16 → 2+2", "VfxPlayback 推进入口收敛为 VfxFrameInputs"],
  ["2 → 1 核", "outfit.rs 合并/逐件穿搭共用唯一遮蔽规划核"],
  ["697 处清点", "将通用渲染/资产层 weapon_* 还原为准确命名"]
]
"""#)

## 一、为什么要专门用一步做“纯代码卫生”？

架构审查里有一半痛点在 GPU 管线上，另一半痛点藏在日常工程摩擦里。过去为了聚焦核心渲染改动，我们刻意没在 Step 0–2B 中夹带大规模文件拆移和重命名（避免 diff 噪声淹没关键逻辑）。现在 GPU 主线已经稳定，专门用 Step 3 做一次**行为完全等价、零渲染语义变更**的整洁化清洗，既安全、又方便一次性审查。

## 二、当前存在的四块工程债务

#audit.pipeline_compare(r#"""
{"title":"代码组织与 API 表面对比","subtitle":"改造前（Step 2B 基线）vs Step 3（设计目标）","rows":[
  {"name":"改造前（0d696fd）","tone":"warn","badge":"巨文件 + 组合爆炸 + 双轨漂移","steps":[
    ["hack","1. 生产文件拖着数万行内联测试","playback.rs 34.4k 行中 26k 行是测试；7 个核心文件混放近 5 万行测试"],
    ["hack","2. VfxPlayback 16 个推进入口","advance_with_* / update_to_with_* 按参数排列组合膨胀"],
    ["hack","3. outfit.rs 两套穿搭显隐实现","apply_dressed_visibility 与 plan_dressed_concealment 各自维护规则"],
    ["approx","4. 697 处 weapon_* 历史命名","WeaponVfxAttachments / WeaponStainingTemplates 早已通用化却仍叫 weapon"]
  ]},
  {"name":"改造后（Step 3）","tone":"info","badge":"清爽边界 + 单一真源","steps":[
    ["good","1. 核心生产文件与测试文件物理分离","playback.rs / sim.rs / parser.rs / model.rs / vfx_attachments.rs 均瘦身 40%–76%"],
    ["good","2. 统一 VfxFrameInputs 组合结构","advance_with / update_to_with 收拢全部可选上下文，调用方零猜测"],
    ["good","3. 单一穿搭遮蔽与默认槽规划核","合并与逐件装配消费同一份计划，消除规则漂移隐患"],
    ["good","4. 区分“真正武器逻辑”与“通用模型逻辑”","通用层全面正名，保留真实武器槽位与路径加载的 weapon 语义"]
  ]}
]}
"""#)

逐项看清现状：

1. **巨型生产文件被内联测试拖垮可读性**：
   - `crates/avfx/src/sim/playback.rs` 总计 **34,432 行**，前 8,348 行是模拟推进逻辑，后面拖着 **26,084 行**内联 `mod tests`；
   - `crates/avfx/src/sim.rs`（17,097 行，尾部 ~10.2k 行测试）、`crates/avfx/src/parser.rs`（12,295 行，注意尾部 `L12116–12295` 仍是生产代码，不能在首个 `#[cfg(test)]` 处一刀切）、`src/assets/model.rs`（7,603 行，尾部 ~3k 行测试）、`src/render/model/vfx_attachments.rs`（7,512 行，尾部 ~5.3k 行测试）、`crates/avfx/src/sim/trace.rs`（4,913 行）和 `src/render/model/vfx.rs`（4,288 行）同样如此。
2. **`VfxPlayback` 入口按参数排列组合爆炸**：
   - `playback.rs` 目前挂了 **16 个**公开的 `advance*` / `update*` 方法（如 `advance_with_document_matrix`、`advance_with_camera_binder_snapshot`、`update_to_with_binder_target_and_camera_snapshot`、`update_preview_camera_binder_to` 等）。每当 AVFX 播放新增一种宿主输入（骨架、相机、目标对象或文档矩阵），就会多出两三个冗长函数名。
3. **`outfit.rs` 双轨穿搭显隐规则存在漂移风险**：
   - 合并模型路径走 `load_dressed_model` → `apply_dressed_visibility`，逐件场景路径走 `load_dressed_character_scene_from_async_resource` → `plan_dressed_concealment`。早先 `#30690` 男模腹部默认躯干残留穿模就是因为两套路径各自判断默认槽与遮蔽条件，稍不留神就会一边修了、另一边漏掉。
4. **通用渲染与资产层残留 697 处 `weapon_*` 命名**：
   - 项目早年从武器快照工具起步，导致如今负责整套角色、家具、坐骑和场景的通用类型依然叫 `WeaponVfxAttachments`、`WeaponVfxAuraResource`、`WeaponVfxData`、`WeaponStainingTemplates`、`WeaponTextureSet`、`WeaponModelLoadRequest`、`WeaponCatalogItem` 等（共 697 处分布于 58 个文件；好在 `web/` JS/WASM 公共边界并无此命名泄漏）。

## 三、Step 3 改造方案

#pele.diagram(r#"""
flowchart TB
    t1["1. 剥离内联测试<br/>7 个核心巨文件拆出独立 *_tests.rs<br/>保留 parser.rs 尾部生产代码"]
    t2["2. 收敛 VfxFrameInputs<br/>16 个 advance/update 排列组合<br/>收敛为 advance_with / update_to_with"]
    t3["3. 统一 outfit.rs 遮蔽核<br/>合并版与逐件版共用单一<br/>DressedConcealmentPlan 规划内核"]
    t4["4. 清理通用层 weapon_* 命名<br/>通用类型改名 ModelVfx* / Staining*<br/>保留真实武器槽位与路径命名"]

    gate["全量零回归验收<br/>三端编译 · 1,900+ 单测 · 810+ GPU · Dawn/Tint 45 模块"]

    t1 & t2 & t3 & t4 --> gate
"""#)

### 1. 剥离七大核心生产文件的内联测试

将 7 个头号大文件里的 `#[cfg(test)]` 模块拆到同级独立测试文件（使用标准 Rust `#[cfg(test)] mod tests;` 外部模块文件，不改变任何测试模块路径和私有项访问能力）：

| 生产文件 | 当前总行 | 拆出目标 | 预期瘦身幅度 |
| --- | ---: | --- | :---: |
| `crates/avfx/src/sim/playback.rs` | 34,432 | `playback/tests.rs`（或 `playback_tests.rs`） | ~76% |
| `crates/avfx/src/sim.rs` | 17,097 | `sim/tests.rs` | ~60% |
| `crates/avfx/src/parser.rs` | 12,295 | `parser/tests.rs`（保留尾部生产函数） | ~50% |
| `src/assets/model.rs` | 7,603 | `model/tests.rs`（或 `model_tests.rs`） | ~39% |
| `src/render/model/vfx_attachments.rs` | 7,512 | `vfx_attachments_tests.rs` | ~71% |
| `crates/avfx/src/sim/trace.rs` | 4,913 | `trace/tests.rs` | ~33% |
| `src/render/model/vfx.rs` | 4,288 | `vfx_tests.rs` | ~27% |

### 2. 收敛 `VfxPlayback` 为单一 `VfxFrameInputs`

在 `crates/avfx` 中定义可组合的 `VfxFrameInputs<'a>`（承载可选的 `document_matrix`、binder `targets` / `sources` / `target_objects`、相机视角与 preview/scene 模式），用简洁的链式方法按需拼装：

- **两个主入口**：`advance_with(&mut self, seconds: f32, inputs: VfxFrameInputs<'_>)` 与 `update_to_with(&mut self, seconds: f32, inputs: VfxFrameInputs<'_>)`；
- **两个无上下文简写**：保留最常用的 `advance(&mut self, seconds: f32)` 与 `update_to(&mut self, seconds: f32)`（直接委托给 `VfxFrameInputs::default()`）；
- **迁移并删光其余 14 个组合方法**：同步更新仓内所有渲染器、场景、示例与测试调用方，让推进入口从 **16 个收敛为 2 个核心入口 + 2 个无参简写**。

### 3. 统一 `outfit.rs` 双轨穿搭遮蔽规划核

将“默认身体槽替换（`BodyTop` / `BodyDwn` 全 LOD 替换与显式 `e0001` / 缺件回退）”、“属性遮蔽（`atr_*`）”、“前臂/小腿闭缝”和“穿戴者肤材解析”统一收进唯一纯函数内核（`plan_dressed_concealment` / `DressedConcealmentPlan`）：

- 合并模型路径（`load_dressed_model`）与逐件加载路径（`load_dressed_character_scene_*` / `load_dressed_piece_model_*`）全部调用同一内核，只做各自的数据结构投影；
- 新增等价性断言测试，对 `#30690` / `#30685`、短/长手套、短裙配凉鞋/膝靴等典型穿搭，直接断言合并与逐件两条路径的显隐、属性隐藏集和默认身体槽替换决策完全一致。

### 4. 有原则地清扫 `weapon_*` 历史命名

不做盲目全局查找替换，而是严格区分两类语义：

- **通用模型/特效/染色基础设施 → 全面正名**：例如 `WeaponVfxAttachments` → `ModelVfxAttachments`、`WeaponVfxData` → `ModelVfxData`、`WeaponVfxAuraResource` / `Bindings` / `Input` / `Instance` → `ModelVfxAura*`、`WeaponVfxParticles` → `ModelVfxParticles`、`WeaponVfxPlayback` → `ModelVfxPlayback`、`WeaponVfxModelTargets` → `ModelVfxModelTargets`、`WeaponStainingTemplates` → `StainingTemplates`、`WeaponTextureSet` → `ModelTextureSet`、`WeaponModelLoadRequest` → `ModelLoadRequest`、`WeaponCatalog*` → `ModelCatalog*`、`prepare_weapon_vfx_aura_inputs` → `prepare_model_vfx_aura_inputs`、`weapon_color_table_rows` → `model_color_table_rows`、`weapon_material_tests.rs` → `material_loader_tests.rs` 等；
- **真正只属于武器本身的逻辑 → 原样保留 `weapon` 语义**：例如 `load_dressed_weapon_piece_from_async_resource`（主/副手武器挂件）、`weapon_imc_path` / `weapon_body_imc_path`（武器 `wXXXX/bXXXX` 游戏路径构造）、游戏内武器槽枚举等，确保语义精确不失真。

## 四、Step 3 验收标准（实施后补齐实测数据）

1. **零渲染回归**：全部现有单元测试（含拆出后的全部 AVFX / 模型 / 渲染用例）计数不减少、零跳过、全部通过；RTX Vulkan 810+ GPU 测试（含 `#30690` / `#30685` / 合并与逐件穿搭一致性和全族渲染回归）全绿；Chromium Dawn/Tint 45 个 WGSL 模块 0 错误 0 警告。
2. **结构量化指标**：记录 7 个核心文件拆分前后的准确行数、`VfxPlayback` 公开推进方法数（`16 → 4`）、`outfit.rs` 双轨合并后的代码精简情况、以及 `src/` 中剩余 `weapon_*` 出现次数及逐类核查（全部确认为真实武器业务）。
3. **三端与工具链全绿**：`cargo check --locked --workspace` / `--features assembly-audit` / `--features inspector` / `--target wasm32-unknown-unknown`、示例编译、能力树与 Notist 全部通过。
