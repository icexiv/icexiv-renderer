#import "pele" as pele;

# 去 Hack 架构重构

在前期补齐 FFXIV 材质、特效与动作能力的过程中，为了快速跑通二十来种游戏着色器，`icexiv-renderer` 把几乎所有材质族都塞进了同一套 34 绑定的前向 Ubershader。在 WebGPU 的 `16 纹理 / 16 采样器 / 15 插值槽` 硬上限下，这套共享布局逐渐衍生出一连串不得不为之的 Hack——把阴影和 SSAO 拷进 Storage Buffer 手算过滤、把不同材质的贴图轮流塞进同一个槽位、把皱纹和面妆 UV 劫持进顶点 `flow` 插值槽、在 1,200 行的主函数里反复开关 RenderPass。

在[2026-12-13 还原度与渲染架构审查](../_logs/2026-12-13-ffxiv-parity-and-architecture-audit.md)中，我们已经摸清了这些结构性债务的全貌。现在 133 项能力覆盖已经全部完成实证，本系列专门记录**按依赖顺序逐一拆掉这些 Hack** 的设计方案、前后实测与像素级回归验收。

> **核心原则**：先拔掉吃掉最多资源槽位的源头，再理顺上下文与帧编排，然后按材质族拆开管线让硬件能力归位，最后收拾大文件与历史命名。每一步都独立验证、量化前后收益，且不引入肉眼回退。

## 为什么必须按这个顺序推进

很多看起来彼此独立的 Hack，背后其实连在同一条因果链上。如果不先解决上游的槽位危机，直接去拆管线或改帧编排，往往会事倍功半：

#pele.diagram(r#"""
flowchart TB
    s0["Step 0 · GPU ColorTable 与共享采样器<br/>取消 CPU 烘焙大图，压缩采样器 16 → 6"]
    s1["Step 1 · 上下文拆分与帧编排瘦身<br/>拆分 68 字段上下文与 1,200 行主函数，瘦身 fs_skin_guide"]
    s2a["Step 2A · 五族材质拆分与强类型化<br/>拆分独立 BindGroupLayout 与 VertexOutput，零像素差解耦"]
    s2b["Step 2B · 硬件纹理全面归位<br/>消灭 visibility_words / sphere_pixels / 2D 拼图 / 双轨 Dissolve"]
    s3["Step 3 · 文件、API 与历史命名收尾<br/>拆分巨型测试文件，收敛 VfxFrameInputs，统一穿搭核与命名"]
    p1["Phase 1 · IBL 粗糙度封顶、Legacy 双路与 Sheen<br/>删假 Rim、环境灯能量归一、去油去白边、消 Legacy 爆白"]
    p2["Phase 2 · Hair Marschner 三瓣与材质类型表<br/>解析 .spm 常数、修复 hair.1 解码、对齐现代 PBR/Skin/多点光"]
    p3["Phase 3 · 按需 3-MRT 乘反照率前 SSS 与 ToneMapLut<br/>单遍分离 Diffuse/Albedo/Spec 保 4× MSAA + 原包色调与星芒"]
    w0["W0 · 显存账本、三档分档与演进 ABI 冻结<br/>256 MiB 确定性账本、TAA/4× 互斥、双表审计收紧"]
    w1["Wave 1 · 零槽位画质对齐与头盔 /visor<br/>P8 双瓣/拉拉菲尔/双状态湿身、游戏 sqrt/星芒、GMP 机关"]
    w2["Wave 2 · 索引腾槽、双层 CubeArray 探针与 Fur/SSS<br/>Index 改 Storage 释放 1 槽、66 张原包探针、218 叠层逐像素分流"]
    w3["Wave 3 · 多级 CSM、片元 GTAO、16 多灯与速度 TAA<br/>3+1 聚焦影、省显存时域 GTAO、1× 速度预遍抗重影与战斗预览"]
    v6["v0.6.0 · 十项纯静态客户端对齐与能力目录同步<br/>修毛绒 G2.a、探针 6.0/去 hack、o0.w 星芒、虹膜 10×、双线性 SSS 与 GTAO 金字塔"]
    v7["v0.7.0 · 热试衣、WASM 瘦身、大世界纵深与 ENVB/阴影/Aura 对齐<br/>WASM 4.03 MiB 确定性构建、原地换染/单槽/park、地形水面与 Track 9/10 色彩分级"]

    s0 -->|"先释放 10 个采样器槽，清掉人造烘焙大图"| s1
    s1 -->|"先理清 Pass 边界与资源生命周期"| s2a
    s2a -->|"腾出 7～13 个硬件纹理槽"| s2b
    s2b -->|"硬件归位、材质枚举化后清扫残余债务"| s3
    s3 -->|"底座清爽后进入 1:1 复刻 FFXIV 7.x 管线"| p1
    p1 --> p2 --> p3
    p3 -->|"先立显存账本与冻结接口再推进演进"| w0 --> w1 --> w2 --> w3 --> v6 --> v7
"""#)

## 重构步骤一览

### 第一阶段：去 Hack 架构清洗（Step 0 → Step 3，已全部完成）

| 步骤 | 解决的核心痛点 | 关键动作 | 当前状态 |
| --- | --- | --- | --- |
| [Step 0 · GPU ColorTable 与共享采样器](00-gpu-color-table.md) | 2 KiB 色表被 CPU 展开成 7～8 张大图，吃爆显存与槽位 | 4 KiB GPU Uniform 查表、共享采样器收拢、纹章与借槽解耦 | 已完成，20 帧原色零差异 |
| [Step 1 · 上下文拆分与帧编排瘦身](01-context-and-frame-orchestration.md) | `context.rs` 68 字段泥球、每帧建组与白拷贝、`fs_skin_guide` 重跑着色 | 按生命周期拆为 4 层、`FramePlan + FrameTarget` 编排、独立裁剪引导路径 | 已完成，40 份输出零差异 |
| [Step 2A · 五族材质拆分与强类型化](02a-material-families.md) | 17 种着色器挤在同一 `@group(1)`、138 字段扁平表、`flow0/1` 五路劫持 | 拆五族独立布局与精简 `VertexOutput`、`MaterialKind` 强类型视图、零槽位借用 | 已完成，46 张输出零差异 |
| [Step 2B · 硬件纹理全面归位](02b-hardware-textures.md) | 阴影/SSAO/波纹塞进一维数组、球图与图集软件采样、双轨 Dissolve | 全面切回原生硬件纹理与 `texture_2d_array`，统一原生与 WebGPU 着色器 | 已完成，76 组目验通过，回拷归零 |
| [Step 3 · 大文件拆分、API 收敛与命名收尾](03-code-hygiene-and-api-cleanup.md) | 巨型文件测试混放、推进入口组合爆炸、双轨装配与 `weapon_*` 残留 | 拆分 53.7k 行测试、收敛 `VfxFrameInputs`、统一穿搭遮蔽核、清理旧命名 | 已完成，全量零回归通过 |

### 第二阶段：1:1 复刻 FFXIV 7.x 渲染管线（前向对齐 + 按需 3-MRT，已全部完成）

| 阶段 | 解决的核心画质差距 | 关键动作 | 当前状态 |
| --- | --- | --- | --- |
| [Phase 1 · IBL 粗糙度封顶、Legacy 双路高光与 Sheen 对齐](04-ffxiv-lighting-and-ibl-parity.md) | 黑发/皮肤/布料边缘油腻发白、Legacy 装备死白过爆、暗布料 Sheen 自发光 | `max(F0, 1−r)` 封顶、删假 Rim、Studio 灯归一、拆 Legacy 双路、Sheen 辐照度调制 | 已完成，5 组目验通过，过爆清零 |
| [Phase 2 · Hair Marschner 三瓣与材质类型表对齐](05-hair-marschner-and-shader-types.md) | 头发正面各向同性塑料反光、`hair.1` 4 处解码错位、缺少 `.spm` 类型表与点光高光 | 解析 `chara_shader_param.spm`、Marschner `R+TT+TRT` + 相机灯瓣、现代 PBR/Skin/点光对齐 | 已完成，9 组目验通过，零新增槽位 |
| [Phase 3 · 按需 3-MRT 乘反照率前 SSS 与 `ToneMapLut`](06-pre-albedo-sss-and-tonemap-parity.md) | 事后 SSS 糊软雀斑与高光、`PBR Neutral` 金属高光去饱和、缺少星芒与逐像素辉光 | 含皮肤时按需 `24 B/sample` 3-MRT 仅模糊 `Diffuse`（保 `4× MSAA`）、原包 `ToneMapLut` 与四轴星芒 | 已完成，10 组目验通过，雀斑锐度保留 93% |

### 第三阶段：架构预算治理与全管线深度演进（W0 → v0.7.0，已全部完成）

| 阶段 | 解决的核心痛点 | 关键动作 | 当前状态 |
| --- | --- | --- | --- |
| [W0 · 显存账本、三档分档、TAA/MSAA 互斥与演进 ABI 冻结](07-w0-budget-tiers-and-abi.md) | 1080p 4× 与 4-MRT 共驻爆显存（`506.25 MiB`）、TAA 与 4× 未互斥、`wgsl_audit` 断言偏宽 | 落地 `High/Medium/Low/Auto` 降级链与保守帧账本、TAA 强制 `1×`、冻结共享 ABI 与双表审计 | 已完成，12 对实拍零差异 |
| [Wave 1 · P8 双瓣湿身、游戏 `sqrt` 输出、四向彩虹星芒与头盔 `/visor`](08-w1-optics-output-starblur-and-visor.md) | `P8/P28` 误判与缺湿身/拉拉菲尔分支、缺少游戏 `sqrt`/Gamma 50 绕过与真星芒、不支持头盔机关 | 零新增主槽位补齐材质光学与湿身、独立游戏输出曲线与 4×3×8 彩虹星芒、GMP 解析与原地 `/visor` 切换 | 已完成，45 模块零警，31 项零回归 |
| [Wave 2 · 索引腾槽、原包双层 `CubeArray` 探针与 218 叠层 Fur/SSS](09-w2-index-storage-cubearray-and-fur-sss.md) | PBR 16 纹理槽满顶无法接探针、缺真实离屏/主城反射、218 份 Fur+SSS 共存材质不可粗分 | `binding 13` 改只读 Storage Buffer 腾 1 槽、接 `offscreen_reflection` 与 66 张 `evl*.tex`、单套 32 B MRT 逐像素分流 Fur 与 SSS | 已完成，48 模块零警，0 交叉串染 |
| [Wave 3 · 多级 CSM、片元 GTAO、16 多灯、逐物体速度 TAA 与战斗预览](10-w3-csm-gtao-lights-velocity-taa-and-combat.md) | 2 级阴影远处糊、旧 SSAO 占显存且脏面、点光锁 2 槽、无速度 TAA 动画拖影严重 | 2–4/Focus CSM 数组与裁剪统一、零 Compute 时域 GTAO、16 盏点/聚光与 4 独立阴影槽、1× 速度预遍抗重影与 5 战斗预览 | 已完成，1080p 全开 219.71 MiB |
| [`v0.6.0` · 十项纯静态客户端对齐修复与能力目录同步](11-v060-static-parity.md) | 不透明毛绒误触 `furblur.1`、探针 `7.0` 过糊与压暗 hack、星芒空间起雾、`iris` 眼圈暗淡、SSS/GTAO/局部光静态偏差 | 修 `G2.a`、探针 `6.0`/全支路、全材质 `o0.w`+`GlareSource`、`iris` 10× 与平方、双线性 SSS、5 级深度金字塔 GTAO 与 12 处目录同步 | 已完成，48 模块零警，High+TAA 185.89 MiB |
| [`v0.7.0` · 热试衣引擎、WASM 瘦身、大世界纵深与 ENVB/阴影/Aura 对齐](12-v070-hot-wardrobe-wasm-world-and-static-parity.md) | 12 MB WASM 臃肿与构建非确定、换染/换装重跑整场、跨页重初始化 WebGPU、缺地形多层/多水面及 ENVB 色彩分级/全族 Aura | 4.03 MiB 确定性 WASM 与 21 管线常驻、原地换染/单槽/`keepAlive`+`park`、独立面饰与双戒、大世界四项纵深、ENVB Track 9/10 `007V`、阴影偏置表与全 12 角色 Aura | 已完成，3× 逐字节一致，48 模块零警 |

## 每步文档的归档约定

每一篇重构文档都独立归档在本目录，统一按三个层次来写，方便先快速看懂全貌、需要时再下钻细节：

- **背景与原包对照**：讲清楚旧实现卡在哪里、FFXIV 客户端原包又是怎么处理的。
- **新设计与实测对比**：交代关键取舍，并给出同一组国服原包样本在改动前后的显存、耗时、WebGPU 槽位与逐像素差异。
- **边界与复现附录**：明确本步尚未触碰的遗留项，把普查明细、代码位置与一键复现命令统一收在文末。
