#import "../_components/pele/lib.not" as pele;

# 物品装配总图

#pele.diagram(r#"""
---
config:
  flowchart:
    nodeSpacing: 18
    rankSpacing: 35
---
flowchart TB
    recipe["① 物品分流<br/>Item 与关联表 → 预览配方"]
    scene["② 选择预览目标并装配场景<br/>模型选 MDL · 家具展开 SGB<br/>角色试穿套装或播放选中的动作"]
    recipe -->|"有配方"| scene
    recipe -->|"无配方"| stop["物品页不创建 3D 预览"]

    subgraph assembly["③ 按场景需要装配"]
        mesh["几何<br/>MDL → 可见网格"]
        material["材质与染色<br/>材质槽 → MTRL、TEX<br/>染剂与 STM 修改色表"]
        motion["骨架与动作<br/>SKLB 骨架<br/>可选的 PAP 动作"]
        effects["特效<br/>IMC 常驻效果或动作事件<br/>→ AVFX"]
    end
    scene --> mesh
    scene --> material
    scene --> motion
    scene --> effects

    frame["④ 绑定实例，逐帧求值<br/>网格绑定材质，骨姿态驱动蒙皮与挂点<br/>特效按时间与挂点更新"]
    mesh --> frame
    material --> frame
    motion --> frame
    effects --> frame

    frame --> draw["⑤ 绘制与呈现<br/>GPU 绘制模型与特效 → 当前帧"]
"""#)

- [① 物品分流全表 · IceXIV DB](https://db.icexiv.top/docs/renderer/routing.html#物品分流全表)
- [各阶段装配详图](details.md)
- [渲染能力与实测覆盖清单](../render-inventory.md)
