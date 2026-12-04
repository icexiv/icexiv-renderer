# 常驻特效与动作特效

Renderer 把 AVFX 作为场景的一部分播放。常驻特效随模型装配，动作特效由 TMB 的 C012 命令触发；两者共用角色姿态、挂点、相机和深度缓冲。

## 常驻特效

常驻特效由模型的 IMC 变体决定。`VfxId = 0` 表示没有额外特效资源。

| 物品 | IMC | AVFX | 绑点 / 骨架 |
| --- | --- | --- | --- |
| 武器 | `chara/weapon/w####/obj/body/b####/b####.imc` | `.../vfx/eff/vw####.avfx` | 武器 ElementId + 武器 SKLB |
| 防具 / 面部配饰 | `chara/equipment/e####/e####.imc` | `.../vfx/eff/ve####.avfx` | 角色 `.eid` + 角色 SKLB |
| 饰品 | `chara/accessory/a####/a####.imc` | `.../vfx/eff/va####.avfx` | 角色 `.eid` + 角色 SKLB |
| 陆行鸟装甲 | `chara/demihuman/d####/obj/equipment/e####/e####.imc` | `.../vfx/eff/ve####.avfx` | 陆行鸟 `.eid` / SKLB |
| 坐骑 / 宠物 / 时尚配饰 | `chara/monster/m####/obj/body/b####/b####.imc` | `.../vfx/eff/vm####.avfx` | 怪物 `.eid` / SKLB |

IMC 记录按物品 variant 和部位选择。角色骨架的 `.eid` 与 MDL ElementId 使用同一套绑点语义；防具通常只在 `.eid` 中定义绑点，因此资源闭包需要同时包含装备 MDL 和角色骨架。

## 场景控制

`loadScene` 返回的 `SceneControls` 报告当前场景是否包含常驻特效，以及每个实体的控制状态：

```js
const controls = await viewport.loadScene(scene, {source});

if (controls.resident) {
  await viewport.setEffectEnabled(false);
  await viewport.setEffectEnabled(true);
}
```

按实体控制：

```js
await viewport.setEntityResidentEnabled("sword", false);
await viewport.replayEntityResident("sword");
```

`setEffectEnabled` 控制整场常驻特效；实体接口只影响指定实体。重播不会改变当前骨骼姿势。

## 动作特效

动作资源中的 C012 命令按时间轴触发 AVFX。先加载动作程序，再提供两端对象和场景输入：

```js
const warnings = await element.playActionBundle(actionBundle, preview, read);
```

`preview.bindings` 描述施法者和目标的位置、旋转、缩放与 ElementId。需要贴地、方向目标或外部控制器时，再提供对应字段。完整接口见 [Action 播放](action.md)。

## 播放与诊断

- 场景按 60 Hz 固定步长推进。
- `pause()` 冻结骨骼、常驻特效和动作时钟。
- `stepScene(1)` 前进一个模拟步。
- `replayEffect()` 从初始状态重播。
- `renderwarning` 和 `getDiagnostics()` 提供绑定、回退和资源读取信息。

常驻特效与动作特效可以独立开关。关闭常驻特效不会停止角色骨骼或正在播放的 C012。

## 能力与边界

| 路径 | 能力 |
| --- | --- |
| 模型宿主 | 按 IMC 变体加载 MDL、材质、ElementId 和骨架 |
| 粒子 | Quad、Mesh、LightModel、Powder、Polyline 等绘制路径 |
| 表面效果 | Aura、Dissolve 和贴花 |
| 场景效果 | 点光、方向光、雾、模糊、色散和相机震动 |
| 动作触发 | C012 特效、C010 动画和 C198 限时道具 |

支持情况取决于节点配置和宿主输入。预览使用场景主光和中性环境；逐像素一致性需要同版本、同动作、同相机以及对应的目标与场景状态。

更细的字段矩阵见 [AVFX 能力与诊断](avfx-capabilities.md)，历史研究与验收记录见[归档](archive/README.md)。
