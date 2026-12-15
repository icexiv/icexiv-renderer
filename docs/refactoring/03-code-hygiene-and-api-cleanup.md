#import "../_components/audit/lib.not" as audit;
#import "../_components/pele/lib.not" as pele;

# Step 3 · 大文件拆分、API 收敛与命名收尾

经过 [Step 0](00-gpu-color-table.md)、[Step 1](01-context-and-frame-orchestration.md)、[Step 2A](02a-material-families.md) 与 [Step 2B](02b-hardware-textures.md)，GPU 侧与渲染管线里的结构性 Hack 已经全部连根拔除。

**Step 3 为「去 Hack 架构重构」画上收官句号**：零着色器改动、零 GPU 布局改动、零渲染语义变更，一次性还清四笔长期拖慢日常开发与代码阅读体验的工程债务——**从 7 个核心巨文件剥离 53,658 行内联测试、将 `VfxPlayback` 推进入口从 16 个收敛为 4 个、统一 `outfit.rs` 双轨穿搭遮蔽规划核，以及把通用渲染/资产层残留的 `weapon_*` 历史命名从 697 处精准清理至 161 处真实武器语义。**

#audit.kpi_row(r#"""
[
  ["−53,658 行", "7 个核心生产文件瘦身 60.9%，零测试丢失"],
  ["16 → 4", "VfxPlayback 推进入口收敛为 VfxFrameInputs"],
  ["2 → 1 核", "outfit.rs 双轨合一（1,958 → 1,758 行）"],
  ["697 → 161", "通用层 weapon_* 全部正名，余项逐类核实"]
]
"""#)

## 一、为什么要专门用一步做“纯代码卫生”？

在[2026-12-13 架构审查](../_logs/2026-12-13-ffxiv-parity-and-architecture-audit.md)列出的债务里，一半卡在 GPU 管线上，另一半藏在日常工程摩擦里。前四步为了聚焦核心渲染改动，我们刻意没有夹带大规模文件拆移和符号重命名，避免 diff 噪声淹没关键逻辑。

现在 GPU 主线已经彻底稳定，专门用 Step 3 做一次**行为完全等价、像素与编译全量可审计**的纯工程清洗，既安全、又让整套代码库在进入后续画质升级前保持清爽。

#audit.pipeline_compare(r#"""
{"title":"代码组织与 API 表面对比","subtitle":"基线 fb43cdc（Step 2B 后）vs Step 3（b4b2bd6）","rows":[
  {"name":"改造前（fb43cdc）","tone":"warn","badge":"巨文件 + 组合爆炸 + 双轨漂移","steps":[
    ["hack","1. 7 个核心文件拖着 5.3 万行内联测试","playback.rs 34,432 行里 26k 行是测试，滚动与审查极度困难"],
    ["hack","2. VfxPlayback 16 个排列组合入口","advance_with_* / update_to_with_* 随上下文类型线性膨胀"],
    ["hack","3. outfit.rs 两套穿搭显隐实现","apply_dressed_visibility 与 plan_dressed_concealment 各自维护规则"],
    ["approx","4. 697 处 weapon_* 历史命名（58 文件）","WeaponVfx* / WeaponStaining* 早已通用化却沿用早期武器前缀"]
  ]},
  {"name":"改造后（Step 3 · b4b2bd6）","tone":"info","badge":"清爽边界 + 单一真源","steps":[
    ["good","1. 核心生产与测试文件物理分离","7 个文件从 88,140 行瘦至 34,482 行，1,069 项原测试 100% 保留"],
    ["good","2. 统一 VfxFrameInputs 链式输入","仅保留 advance / advance_with / update_to / update_to_with 4 入口"],
    ["good","3. 单一 plan_visibility 遮蔽核","合并与逐件装配消费同一份 VisibilityPlan，8 组矩阵测试锁死等价"],
    ["good","4. 精确区分通用模型层与真实武器业务","通用基础设施全面改名 Model* / Staining*，161 处余项均为真实武器"]
  ]}
]}
"""#)

## 二、四项清洗的实施细节与实测结果

### 1. 剥离七大核心生产文件的内联测试（`88,140 → 34,482` 行）

所有拆分均采用标准 Rust 外部测试子模块（`#[cfg(test)] #[path = "..."] mod tests;`），**保持原有模块路径与私有符号访问权限不变**，避免为了迁测试而把内部函数被迫暴露为 `pub`：

#audit.score_bars(r#"""
{"title":"7 个核心生产文件瘦身幅度","subtitle":"总行数 88,140 → 34,482（合计剥离 53,658 行内联测试）","rows":[
  ["avfx/sim/playback.rs", 76, "green", "−26,111 行"],
  ["render/model/vfx_attachments.rs", 72, "green", "−5,371 行"],
  ["avfx/sim.rs", 60, "green", "−10,233 行"],
  ["avfx/parser.rs", 47, "blue", "−5,824 行"],
  ["assets/model.rs", 39, "blue", "−2,968 行"],
  ["render/model/vfx.rs", 36, "blue", "−1,552 行"],
  ["avfx/sim/trace.rs", 33, "blue", "−1,599 行"]
]}
"""#)

逐文件对照表：

| 核心生产文件 | 拆分前 | 拆分后 | 缩减幅度 | 迁出的独立测试文件（行数 / `#[test]` 声明数） |
| --- | ---: | ---: | :---: | --- |
| `crates/avfx/src/sim/playback.rs` | 34,432 | **8,321** | −75.8% | `crates/avfx/src/sim/playback_tests.rs`（26,458 行 / 485 项，含新增 1 项） |
| `crates/avfx/src/sim.rs` | 17,097 | **6,864** | −59.9% | `crates/avfx/src/sim_tests.rs`（10,233 行 / 250 项） |
| `crates/avfx/src/parser.rs` | 12,295 | **6,471** | −47.4% | `crates/avfx/src/parser_tests.rs`（5,824 行 / 133 项） |
| `src/render/model/vfx_attachments.rs` | 7,512 | **2,141** | −71.5% | `src/render/model/vfx_attachments_tests.rs`（5,343 行 / 67 项） |
| `src/assets/model.rs` | 7,603 | **4,635** | −39.0% | `src/assets/model_tests.rs`（2,968 行 / 60 项） |
| `src/render/model/vfx.rs` | 4,288 | **2,736** | −36.2% | `vfx_laser_tests.rs`（1,210 行 / 38 项）+ `vfx_aura_array_tests.rs`（335 行 / 2 项） |
| `crates/avfx/src/sim/trace.rs` | 4,913 | **3,314** | −32.5% | `crates/avfx/src/sim/trace_tests.rs`（1,599 行 / 35 项） |
| **合计** | **88,140** | **34,482** | **−60.9%** | **1,070 个 `#[test]` 声明（原有 1,069 项 0 丢失 + 新增 1 项）** |

两处容易踩坑的边界处理也已核实到位：

- **`parser.rs` 尾部生产代码完整保留**：其内联 `mod tests` 实际止于 `L11813`，后面的 `L11814–12295` 仍是 `VfxBindPoint`、纹理结构与 `decode_atex_rgba` 等生产代码；拆分后对尾部生产段做了逐字节后缀比对，确认分毫不差。
- **`vfx.rs` 同步清理测试专用辅助**：`soft_particle_alpha` 随测试迁入测试文件，仅被 `laser_tests` 调用的 `from_quad` 简写同步移除，改为直接调用等价的 `from_quad_with_clip(&quad, 1.0)`。

### 2. `VfxPlayback` 推进入口收敛：`16 → 4`

在 `crates/avfx/src/sim/playback.rs` 引入可组合的 `VfxFrameInputs<'a>`，把原先分散在 14 个冗长函数名里的可选参数统一装进同一个链式输入对象：

#pele.diagram(r#"""
flowchart TB
    in["VfxFrameInputs::default()<br/>.document_matrix(...) · .sources(targets, owner)<br/>.target_objects(list) · .camera(...) / .camera_binder(...) / .view(...)<br/>.preview() / .scene()"]
    step["VfxPlayback 公开推进表面（16 → 4）<br/>advance(dt) / advance_with(dt, inputs)<br/>update_to(t) / update_to_with(t, inputs)"]
    core["内部唯一 step() + last_update_error<br/>写入前校验提供者与时间 · 回跳先更新数据再重建<br/>preview 仅响应相机变化 · scene 同时响应姿态变化"]

    in --> step --> core
"""#)

- **14 个旧排列组合方法全部清除**：`advance_with_document_matrix`、`advance_with_binder_target_snapshot`、`advance_with_binder_sources`、`advance_with_binder_target_objects`、`advance_with_camera_binder_snapshot`、`update_to_with_*` 及 `update_preview_*` / `update_scene_*` 等 14 个方法已从全部受版本跟踪的 Rust 文件中删净，仅余 `advance`、`advance_with`、`update_to`、`update_to_with` 四个入口。
- **错误透传不丢失**：返回 `bool` 的 `update_to*` 通过 `last_update_error` 把底层错误原文保留给场景与挂载诊断，不再吞错。
- **组合语义锁定**：新增 `frame_inputs_commit_target_list_and_owner_pose_together`，验证同一帧同时传入有序 `target_objects` 与宿主姿态的提交行为。

### 3. `outfit.rs` 双轨穿搭遮蔽规划核统一（`1,958 → 1,758` 行）

过去合并装配（`apply_dressed_visibility`）与逐件装配（`plan_dressed_concealment`）各自维护一套遮蔽和默认身体槽替换逻辑，极易在一侧修复穿模后另一侧发生漂移。现在两者共享同一个纯函数规划内核 **`plan_visibility` → `VisibilityPlan`**：

- **统一输入前提**：两条路径都只把已成功加载的装备件借为 `Garment`（缓存件过滤挂接武器），并按身体集合与装备集合分开规划，避免同名属性跨槽误杀。
- **统一核心规则**：默认 `top` / `dwn` 全 LOD 仅在对应装备件成功加载时替换，装备集合中显式穿戴的 `e0001` 原样保留；EQP 位读取、手套长度、袖口、前臂/肘部、小腿/膝部/裤脚、耳饰、头发、尾部及 IMC 变体判断全部收归单一实现。原本仅在逐件路径记录的 `dwn-gear:atr_leg` 诊断也已同步给合并路径。
- **零穿戴者肤材与变形回归**：两条加载链继续保持 `strip_embedded_human_skin = false`，穿戴者肤材绑定、EPBD 跨种族变形与裸肢闭缝逻辑保持原样。
- **8 组矩阵等价测试**：新增 `merged_and_cached_outfits_agree_on_variants_cuffs_and_boots`，覆盖 `#30690`（`0x3fe` / `atr_tv_b`）与 `#30685`（`0x3fd` / `atr_tv_a`）× 短/长手套 × 短裙配凉鞋/膝靴共 `2 × 2 × 2 = 8` 组组合，逐 LOD 断言 6 个默认身体网格、可见属性列表与隐藏诊断在合并和逐件路径上完全相等，并显式跑通国服实包忽略测试（含 RTX Vulkan `gpu_30690`）。

### 4. 有原则地清扫 `weapon_*` 历史命名（`697 → 161` 处）

沿着「**通用基础设施正名，真实武器业务保留**」的原则，使用设计文档口径 `\b(Weapon[A-Z]\w*|weapon_\w+)` 统计，全仓出现次数从 **697 处（58 个文件）** 压降至 **161 处（29 个文件）**（减少 **76.9%**），同时 `web/` JS/WASM 公共边界保持零改动。

**已完成正名的通用渲染与资产层代表项**：

- **模型特效与渲染**：`WeaponVfx*`（`Attachment`、`Attachments`、`AuraBindings`、`AuraInput`、`AuraInstance`、`AuraResource`、`CameraInput`、`Data`、`DiagnosticGroup`、`ModelTargets`、`Particles`、`Playback`）→ `ModelVfx*`；`prepare_weapon_vfx_aura_inputs` → `prepare_model_vfx_aura_inputs`；GPU 调试标签从 `weapon-*` 统一改为 `model-*`（如 `model-bloom-pass`）。
- **材质、染色与通用装载**：`WeaponStainingTemplates` → `StainingTemplates`、`WeaponTextureSet` → `ModelTextureSet`、`WeaponModelLoadRequest` → `ModelLoadRequest`、`WeaponCatalog*` → `ModelCatalog*`、`weapon_color_table_rows` → `model_color_table_rows`；并将通用装载请求、失败诊断与候选路径规范化从 `src/assets/loaders/weapon.rs` 抽离至独立模块 `src/assets/loaders/model_load.rs`。
- **冗余快照入口与环境变量**：删除与 `render_model_snapshot*` 重复的 `render_weapon_model_snapshot*`；快照目录环境变量与默认目录名同步正名为 `XIV_MODEL_RENDER_SNAPSHOT_DIR` / `model-render-snapshots`。

**剩余 161 处的逐类审计（全部为真实武器业务或文档/能力树锚点）**：

| 保留类别 | 典型符号举例 | 保留原因 |
| --- | --- | --- |
| **1. 主/副手挂接与骨骼** | `WeaponAttachInfo`、`WEAPON_ATTACH_BONE_MAIN_HAND`/`OFF_HAND`、`bake_weapon_attach`、`load_dressed_weapon_piece_*` | 角色手部与挂点骨骼绑定的真实武器机制 |
| **2. 武器 `w/b` 路径与共享 IMC** | `load_weapon_model*`（构造 `ModelPathContext::Weapon`）、`weapon_imc_path`、`weapon_body_imc_path`、`ImcSharingWeaponTypes` | FFXIV 原包武器专属 `chara/weapon/wXXXX/obj/body/bXXXX` 路径与共享 IMC |
| **3. 武器专属 VFX 挂点与 `vw`** | `load_weapon_vfx_*`、`weapon_vfx_avfx_candidate_paths`、`primary_weapon_mdl_path`、`loaded_weapon_aura_targets` | 读取武器 IMC / `vw` 特效路径与主/副手目标槽 |
| **4. 武器丝带 / 挥砍拖尾** | `VfxWeaponTrailPoints`、`set_weapon_trail_points`、`uses_weapon_trails`、`weapon_edges` | 刀锋上下缘采样与丝带几何语义 |
| **5. 动作时间轴与过场武器状态** | `WeaponState`、`WeaponAnimation`、`WeaponFrame`、`MainWeaponOrPet` | TMB/CUTB 动画指令与公开协议里的武器持握/收拔状态 |
| **6. 历史文档与能力树锚点（2 处）** | `weapon_material_tests`（文件名）、`weapon_model_load_request_normalizes_stain_ids`（测试名） | 历史文档路径引用与能力树 `assembly.weapon` 锚点绑定；仅留名称，不保留旧 API |

## 三、全量门禁与测试身份核对

为了防止大规模拆测试时误丢任何用例，我们在改前与改后分别运行了全量测试，并按测试全名多重集做了精确差集比对：

| 门禁项 | 改造前（`fb43cdc`） | 改造后（`b4b2bd6`） | 核对结论 |
| --- | :---: | :---: | --- |
| 四项编译检查（workspace / `assembly-audit` / `inspector` / `wasm32`） | 全过 | **全过** | 0 编译错误（仅保留既有 `sha2` 未使用依赖警告） |
| `cargo test --locked --workspace` | `1,909` 过 / `0` 败 / `147` 忽略 | **`1,911` 过 / `0` 败 / `147` 忽略** | 扣除 2 项改名测试后 **0 项丢失或转忽略**，净增 2 项新测试 |
| `XIV_ALLOW_GPU_TESTS=1` RTX Vulkan GPU 套件（3 线程） | `810` 过 / `0` 败 / `116` 忽略 | **`811` 过 / `0` 败 / `116` 忽略** | 净增穿搭 8 组等价测试（GPU 套件不含独立 AVFX 单测） |
| 显式补跑默认忽略专项（国服穿搭 2 + 国服 GPU `#30690` 1 + VFX GPU 3） | — | **6 / 6 全过** | 覆盖国服实包、GPU 穿搭与 VFX 激光/光环数组 |
| Chromium WebGPU Dawn/Tint WGSL 校验（`--deny-warnings`） | 45 模块 0 错 0 警 | **45 模块 0 错 0 警** | 着色器与 WebGPU 兼容性零变动 |
| 能力树与文档检查（`build.py --check` / Python / Node / `notist`） | 全绿 | **全绿** | `assembly.weapon` 等全部测试锚点匹配 |

## 四、去 Hack 架构重构全系列收官小结

随着 Step 3 完成，**Step 0 → Step 1 → Step 2A → Step 2B → Step 3** 五个阶段构成的「去 Hack 架构重构」已全部闭环：

| 阶段 | 核心成效 |
| --- | --- |
| **[Step 0](00-gpu-color-table.md)** | 取消 CPU 展开 7～8 张 ColorTable 大图，切为 4 KiB GPU Uniform 查表，采样器 `16 → 6`，`#30690` 纹理内存 `68 → 8 MiB`（`−88.2%`），20 帧原色零差异 |
| **[Step 1](01-context-and-frame-orchestration.md)** | `ModelRenderContext` `68 → 4` 字段、主帧函数 `1,199 → 87` 行、`FramePlan + FrameTarget` 编排、稳态热建组归零、`fs_skin_guide` 表达式 `−85%`，40 份输出零差异 |
| **[Step 2A](02a-material-families.md)** | 拆分为五族 16 个零借用材质布局、`ModelMaterial` 顶层 `138 → 40` + `MaterialKind`、`flow0/1` 劫持清零，`#30690` 首帧仅编译 1 模块 1 管线，46 张输出零差异 |
| **[Step 2B](02b-hardware-textures.md)** | 彻底清除全部 5 项软件纹理采样 Hack，每帧回拷 `10.1 MiB → 0 B`，原生与 WebGPU 着色器合一（`77 → 45` 模块），76 组 RTX 视觉目验全绿 |
| **Step 3（本篇）** | 7 大巨文件剥离 `53,658` 行测试、`VfxPlayback` `16 → 4`、`outfit.rs` 双轨合一、`weapon_*` 命名 `697 → 161`，零回归全门禁通过 |

渲染器的工程骨架、WebGPU 硬件契约与代码可维护性现已彻底理顺，为下一阶段的高阶画质演进（如乘反照率前 SSS、Marschner 三瓣头发、保色相 `ToneMapLut` 等）扫清了全部结构性障碍。

---

## 附录：关键改动索引与复现命令（提交 `b4b2bd6`）

- **剥离的外部测试模块**：`crates/avfx/src/sim/playback_tests.rs`、`crates/avfx/src/sim_tests.rs`、`crates/avfx/src/parser_tests.rs`、`crates/avfx/src/sim/trace_tests.rs`、`src/assets/model_tests.rs`、`src/render/model/vfx_attachments_tests.rs`、`src/render/model/vfx_laser_tests.rs`、`src/render/model/vfx_aura_array_tests.rs`
- **`VfxFrameInputs` 与推进入口**：`crates/avfx/src/sim/playback.rs`（`VfxFrameInputs`、`advance` / `advance_with` / `update_to` / `update_to_with`）、`src/render/model/vfx_attachments.rs`、`src/scene/timeline.rs`
- **统一穿搭遮蔽规划核**：`src/assets/loaders/outfit.rs`（`plan_visibility`、`VisibilityPlan`、`plan_dressed_concealment`、`apply_dressed_visibility`）、`src/assets/loaders/dressed_scene_tests.rs`（`merged_and_cached_outfits_agree_on_variants_cuffs_and_boots`）
- **通用模型装载与命名正名**：`src/assets/loaders/model_load.rs`、`src/assets/vfx.rs`、`src/render/model/vfx_attachments.rs`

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
