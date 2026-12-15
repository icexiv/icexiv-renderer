#import "../_components/pele/lib.not" as pele;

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
    next["后续可选画质升级<br/>Marschner 头发 · Pre-Albedo SSS · ToneMapLut · 延迟光照"]

    s0 -->|"先释放 10 个采样器槽，清掉人造烘焙大图"| s1
    s1 -->|"先理清 Pass 边界与资源生命周期"| s2a
    s2a -->|"腾出 7～13 个硬件纹理槽"| s2b
    s2b -->|"硬件归位、材质枚举化后清扫残余债务"| s3
    s2b -.->|"架构清爽后再做高阶画质演进"| next
"""#)

## 重构步骤一览

| 步骤 | 解决的核心痛点 | 关键动作 | 当前状态 |
| --- | --- | --- | --- |
| [Step 0 · GPU ColorTable 与共享采样器](00-gpu-color-table.md) | 2 KiB 色表被 CPU 展开成 7～8 张大图，吃爆显存与槽位 | 4 KiB GPU Uniform 查表、共享采样器收拢、纹章与借槽解耦 | 已完成，20 帧原色零差异 |
| [Step 1 · 上下文拆分与帧编排瘦身](01-context-and-frame-orchestration.md) | `context.rs` 68 字段泥球、每帧建组与白拷贝、`fs_skin_guide` 重跑着色 | 按生命周期拆为 4 层、`FramePlan + FrameTarget` 编排、独立裁剪引导路径 | 已完成，40 份输出零差异 |
| [Step 2A · 五族材质拆分与强类型化](02a-material-families.md) | 17 种着色器挤在同一 `@group(1)`、138 字段扁平表、`flow0/1` 五路劫持 | 拆五族独立布局与精简 `VertexOutput`、`MaterialKind` 强类型视图、零槽位借用 | 已完成，46 张输出零差异 |
| [Step 2B · 硬件纹理全面归位](02b-hardware-textures.md) | 阴影/SSAO/波纹塞进一维数组、球图与图集软件采样、双轨 Dissolve | 全面切回原生硬件纹理与 `texture_2d_array`，统一原生与 WebGPU 着色器 | 已完成，76 组目验通过，回拷归零 |
| [Step 3 · 大文件拆分、API 收敛与命名收尾](03-code-hygiene-and-api-cleanup.md) | 巨型文件测试混放、推进入口组合爆炸、双轨装配与 `weapon_*` 残留 | 拆分 53.7k 行测试、收敛 `VfxFrameInputs`、统一穿搭遮蔽核、清理旧命名 | 已完成，全量零回归通过 |

> **系列状态**：Step 0 → Step 3 共五个阶段已全部实施并完成全量门禁验收，GPU 侧结构性 Hack 与工程债务全部清零，已具备进入下一阶段高阶画质演进的清爽底座。

## 每步文档的归档约定

每一篇重构文档都独立归档在本目录，统一按三个层次来写，方便先快速看懂全貌、需要时再下钻细节：

- **背景与原包对照**：讲清楚旧实现卡在哪里、FFXIV 客户端原包又是怎么处理的。
- **新设计与实测对比**：交代关键取舍，并给出同一组国服原包样本在改动前后的显存、耗时、WebGPU 槽位与逐像素差异。
- **边界与复现附录**：明确本步尚未触碰的遗留项，把普查明细、代码位置与一键复现命令统一收在文末。
