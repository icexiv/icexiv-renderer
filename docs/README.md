#import "./_components/pele/lib.not" as pele;

# 从物品到画面

IceXIV Renderer 读取 FFXIV 的模型、材质、骨架、动作和特效资源，在 Rust 或 WebGPU 中完成装配与绘制。输入是从 SqPack 提取的逻辑文件；网页宿主通过 `source.read` 提供字节，不需要直接访问游戏安装目录。

#pele.diagram(r#"""
flowchart TB
    item["DB 物品与预览配方"] --> scene["场景与实体"]
    scene --> loaders["模型、材质、骨架、动作与特效"]
    loaders --> batches["CPU 绘制批次"]
    batches --> gpu["GPU 提交与画面"]
"""#)

## 从这里开始

- 接入 Web 或 Native：[宿主集成](integration.md)
- 构建场景、挂载实体和播放动作：[场景接口](preview-scene.md)
- 查看物品实际装到哪一步：[物品装配审计](render-inventory.md)
- 按渲染链路查看已支持能力、缺口与待调研项：[能力覆盖统计](capabilities.md)
- 理解资源如何变成画面：[加载链路](renderer.md)

## 常用能力

- [骨骼动作与动态挂点](motion.md)
- [从 Action ID 播放动作与特效](action.md)
- [副手与双持](offhand.md)
- [常驻特效与动作特效](effects.md)
- [AVFX 能力与诊断](avfx-capabilities.md)

## 开发与排查

- [发版前测试规范与检查清单](release-checklist.md)
- [各分支装配详图](assembly/details.md)
- [AVFX 资源扫描](avfx-audit.md)
- [历史研究与验收记录](archive/README.md)
- [技术债审计与冻结前重构方案](_logs/2026-12-04-renderer-tech-debt-audit.md)
