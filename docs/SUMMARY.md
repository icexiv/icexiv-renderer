# IceXIV Renderer

- [从物品到画面](README.md)
- [接入与场景](integration.md)
  - [`0.1.0` 迁移指南](migration-0.1.md)
  - [场景：实体、挂载与姿势](preview-scene.md)
  - [骨骼动作与动态挂点](motion.md)
  - [从 Action ID 播放动作与特效](action.md)
  - [副手与双持](offhand.md)
- [理解渲染流程](renderer.md)
  - [各阶段装配详图](assembly/details.md)
  - [物品装配审计](render-inventory.md)
  - [Renderer 能力覆盖审计](capabilities.md)
    - [八项能力整合与全库回归](verification/integrated/README.md)
    - [模型 LOD 的绘制与自动切换](verification/model-lod/README.md)
    - [面部 C010 重叠窗口](verification/facial-overlap/README.md)
    - [垂直雾的颜色和深度绘制](verification/model-vertical-fog/README.md)
    - [晶体材质的环境立方图验证](verification/model-cube/README.md)
    - [河流白浪与地形板块顶点输入验证](verification/mdl-extra-uv/README.md)
- [特效](effects.md)
  - [AVFX 能力与诊断](avfx-capabilities.md)
  - [AVFX 资源扫描](avfx-audit.md)
- [文档归档](archive/README.md)

---

- [Logs](_logs/README.md)
  - [`v0.1.0` 就绪度审计与内部收敛路线图](_logs/2026-12-05-v0.1.0-readiness-audit.md)
  - [技术债审计与冻结前重构方案](_logs/2026-12-04-renderer-tech-debt-audit.md)
