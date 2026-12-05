# 副手与双持

主手和副手都是场景中的武器实体，可以分别选择模型、常驻特效和握持偏移。角色骨架上的 `n_buki_r` 和 `n_buki_l` 分别提供右手和左手挂点。

## Web

在 `SceneDocument` 中声明两个武器实体和两条骨挂载关系。`grip` 是从副武器模型空间到左手骨骼空间的列主序 4×4 矩阵，省略时使用单位阵。

```js
await viewport.loadScene({
  entities: [
    {id: "actor", asset: actorAsset},
    {id: "main", asset: mainWeaponAsset},
    {id: "offhand", asset: offhandWeaponAsset},
  ],
  attachments: [
    {parent: "actor", child: "main", anchor: "n_buki_r"},
    {parent: "actor", child: "offhand", anchor: "n_buki_l", offset: grip},
  ],
}, {source});

await viewport.setEntityResidentEnabled("offhand", false);
await viewport.setEntityResidentEnabled("offhand", true);
await viewport.replayEntityResident("offhand");
```

使用 `{kind: "weapon", modelMain, model, resident}` 描述武器资产。`resident` 决定是否加载常驻特效。每次角色姿态变化时，副武器的世界变换为 `world(n_buki_l) × grip`。

## Native

用 `PropAssets::load`（或 `EntityBundle::load`）读取副武器，向 `Scene::spawn` 提供父实体 ID 和骨名。

```rust
use icexiv_renderer::prelude::EntitySpec;
use icexiv_renderer::scene::prop::PropAssets;

let weapon = PropAssets::load(&mut source, packed_id, resident)?;
let offhand = scene.spawn(&mut assets, EntitySpec {
    parent: Some(actor),
    anchor_bone: Some("n_buki_l".into()),
    transform: grip,
    ..Default::default()
}, weapon)?;
scene.advance(&assets, 0.)?;
let elements = scene.entity(offhand).unwrap().bind_elements(&assets)?;
scene.remove_entity(offhand)?;
```

`bind_elements` 返回副手当前姿态下的世界空间绑点。动作时间轴通过 `Scene::bind_action_endpoint` 将需要的端点关联到武器实体。

详细绑定规则和验收记录见[文档归档](archive/README.md)。
