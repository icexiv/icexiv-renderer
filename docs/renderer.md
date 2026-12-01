#import "./_components/pele/lib.not" as pele;

# 从物品到渲染资源

`Item.csv` 是导出入口，不是渲染清单。下图合并了各类物品共用的查询、资源和输出；箭头表示引用或解析关系，不代表浏览器逐步查游戏表。

#pele.diagram(r#"""
---
config:
  flowchart:
    nodeSpacing: 16
    rankSpacing: 40
---
flowchart TB
    item["Item.csv"]
    item --> gear["装备模型字段"]
    item --> action["ItemAction"]
    item -->|AdditionalData| glasses["Glasses"]
    item -->|反查| housing["家具 / 庭具表"]
    item -->|反查| customize["CharaMakeCustomize"]

    action -->|"Data[0]"| unlock["坐骑 / 宠物 / 时尚配饰"]
    action -->|"Data[0]"| barding["BuddyEquip：鸟甲"]
    action -->|"Data[2]"| emote["Emote → ActionTimeline"]
    unlock --> model["ModelChara"]
    housing --> sgb["SGB：展开场景引用"]

    gear --> mdl["物品 MDL"]
    glasses --> mdl
    barding --> mdl
    model --> mdl
    sgb --> mdl
    mdl --> standalone["manifests/{item}.json"]

    customize -->|FeatureID| hair["发型 MDL / 面妆 TEX"]
    hair --> appearance["customize/{item}.json"]
    emote --> timeline["TMB / PAP / 可选道具与特效"]
    timeline --> motion["actions/{item}.json"]

    actor["actions/actors/：共享人物"] -.-> appearance
    actor -.-> motion
    standalone --> preview["网页加载清单 → Renderer"]
    appearance --> preview
    motion --> preview
"""#)

- **装备模型字段**：读取 `ModelMain`、`ModelSub`、`EquipSlotCategory`；防具和首饰还要结合预览种族选部件。无装备槽的 `w9901` 手持道具是单独规则。
- **解锁类**：按 `ItemAction.Type` 解读参数。坐骑 `1322` 查 `Mount`、宠物 `853` 查 `Companion`、时尚配饰 `20086` 查 `Ornament`，三表再查 `ModelChara`；鸟甲 `1013` 查 `BuddyEquip`。面部配饰用 `37312` 识别，再用 `Item.AdditionalData` 查 `Glasses`，不把 `Data[0]` 当眼镜 ID。情感动作只取 `2633` 中能解析到 `Emote` 的条目。
- **模型依赖**：`ModelChara` 提供路径参数，模型类型决定走 `chara/monster/` 还是 `chara/demihuman/`。对有 IMC 的模型，外观变体决定材质组、部件显示位与常驻 AVFX；MTRL 引用 TEX。SKLB、PAP 另按模型和动画变体查找，不是 MDL 的直接引用。`HousingFurniture` 和 `HousingYardObject` 按 Item ID 反查 SGB；网页预览展开后的部件，不复现整套家具场景。
- **浏览器边界**：图中的三类物品清单都在 `models/` 下。清单用游戏逻辑路径引用文件，`files` 把逻辑路径映射到 SHA-256；宿主从 `models/objects/sha256/` 取字节并交给 renderer。参见[宿主集成](integration.md)。
