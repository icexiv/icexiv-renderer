# 场景：实体、挂载与姿势

`viewport.loadScene({entities, attachments}, {source})` 构建一份场景。每个实体有实例 ID 和资产配方；每条关系指定父、子。实体的声明顺序不影响结果，同一个资产可以实例化多次。

```js
const horse = {id:"mount", asset:mountAsset};
const rider = {id:"rider", asset:{kind:"actor", ...actorRecipe}};
const sword = {id:"sword", asset:weaponAsset};
const seat = {parent:"mount", anchor:seatBone, child:"rider", offset:seatOffset};
const grip = {parent:"rider", anchor:"n_buki_r", child:"sword", offset:weaponGrip};

await viewport.loadScene({
  entities:[horse, rider, sword],
  attachments:[seat, grip],
}, {source});
```

## 实体与资产

实体可以直接声明 `asset`，也可以用 `variants` 声明互斥形态：

```js
{
  id:"weapon",
  variants:[
    {id:"main", label:"主件", asset:mainWeapon},
    {id:"sub", label:"副件", asset:subWeapon},
  ],
}
```

通过 `selectVariant(entity, id)` 切换形态。`actions` 声明可选时间轴。调用 `selectEntityAction(entity, id)` 播放骨骼、粒子和限时道具，传入 `null` 停止该实体的动作。

常用资产类型：

- `mesh`：直接引用 MDL，可附加 SKLB、PAP 和材质覆盖。
- `actor`：角色预设、装备、基础骨架和动作。
- `weapon`：武器部件与常驻特效配置。
- `object`：装备、家具、坐骑、宠物等物件配方。
- `equipment`：与人物一起蒙皮的装备部件。
- `prop`：挂在角色或场景上的道具模型。

完整类型定义见 `web/icexiv-viewport.d.ts`。

## 挂载

骨挂载使用：

```text
childWorld = parentBoneWorld × offset
```

矩阵为列主序，`offset` 默认是单位矩阵。父骨位置取自当前帧。缺骨、无效关系、多父和成环会返回错误。

- `{kind:"bone", parent, child, anchor}`：挂到当前骨骼帧。
- `{kind:"origin", parent, child}`：挂到父实体原点。
- `{kind:"wear", parent, child}`：装备与人物一起装配蒙皮。

运行时可换挂或解除挂载：

```js
await viewport.setAttachment("rider", {
  parent:"other-mount", anchor:"n_mount",
});
await viewport.setAttachment("rider", null);
```

## 姿势与时间

实体可以通过 `motion` 指定 PAP 片段、初始时间和暂停状态：

```js
motion:{clip:{pap, record}, time:0.5, paused:true}
```

不提供 PAP 时使用休息姿势。坐骑和骑手各自选择片段；座位关系只负责挂载，不自动选择骑姿。

场景时钟控制：

```js
viewport.pause();
await viewport.stepScene(1); // 前进一个 60 Hz 模拟步
viewport.play();
```

## 资源输入

```js
const source = {
  async read(path, {root, signal}) {
    return readGameResource(path, {root, signal});
  },
};
```

`read` 返回 `Uint8Array`。资源确认不存在时返回 `NotFoundError`；下载失败或校验失败应返回读取错误。哈希和部署地址由宿主的资源层处理，不属于场景数据。

## 实例控制

- `entityWorld(id, bone?)`：读取最近一次求值的世界矩阵。
- `entityState(id)`：读取世界矩阵、可见性和时间。
- `selectEntityAnimation(entity, record)`：切换单个实体的动作。
- `setTransportEntity(entity)`：选择时间栏显示的实体时钟。
- `selectEntityAction(entity, id|null)`：为单个实体选择或停止动作。
- `seekEntityAction(entity, seconds)`：定位单个实体的动作。
- `setActionTransport(entity)`：选择要操作的动作时间轴。

每个场景最多 256 个实体。DB 骑乘配方、多实例和并发动作的详细实现见[归档记录](archive/README.md)。
