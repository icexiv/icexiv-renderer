# 骨骼动作与动态挂点

装备蒙皮和武器挂点使用两种不同的矩阵：

- 蒙皮：`当前骨世界矩阵 × 绑定姿态世界矩阵的逆`
- 挂点：`当前骨世界矩阵 × MDL ElementId 局部变换`

挂点需要保留绑定姿态下的骨位置，不能直接复用蒙皮矩阵。

## 在场景中播放动作

角色和物件通过实体的 `motion` 字段选择 PAP 片段：

```js
const scene = {
  entities:[{
    id:"rider",
    asset:{kind:"actor", ...actorRecipe},
    motion:{
      clip:{pap:"chara/human/c0101/animation/a0001/bt_common/resident/idle.pap", record:"idle"},
      time:0,
    },
  }],
};
await viewport.loadScene(scene, {source});
```

`record` 可以是记录名，也可以是 `animationRecords(pap)` 返回的数组下标。播放器通过记录的 Havok binding 将轨道映射到 SKLB；MDL 顶点的混合索引再经过各自网格的骨表。

常用控制：

```js
viewport.pause();
await viewport.stepScene(1);
viewport.play();
await viewport.seekEntityAction("rider", 0.5);
```

`examples/viewer.html` 可以直接选择 MDL、SKLB 和 PAP 查看动作。

## 独立坐骑和宠物

```js
const animation = {
  pap:"chara/monster/m0997/animation/a0001/bt_common/resident/mount.pap",
  record:"cbnm_fmt_id0",
};
const {playback} = await viewport.loadScene({
  entities: [{id: "mount", asset: {kind: "chara", modelId, baseId, variantId, charaKind: "mount", model, animation}}],
}, {source});

viewport.pause();
await viewport.selectEntityAnimation("mount", "cbnm_id0");
viewport.seek(0.5);
```

`asset.kind` 为 `chara`，`source` 提供模型、基础 SKLB、动画 PAP 和可选 AVFX。返回的 `playback` 包含当前记录和可用片段。蒙皮与常驻特效挂点共用姿态；关闭特效不会停止骨骼动画。

## 不渲染，直接采样骨姿态

```js
import init, {SkeletonClip, animationRecords} from "./pkg/icexiv_renderer.js";
await init();

const records = animationRecords(pap);
const clip = SkeletonClip.loadNamed(sklb, pap, records[0]);
const hand = clip.boneWorld("n_buki_r", clip.durationSeconds() / 2);
clip.free();
```

时间单位为秒，矩阵为列主序。`boneWorld` 会先采样指定时间，再读取骨骼世界矩阵。

基础层和一条加法层可以共用采样时钟：

```js
const layered = SkeletonClip.loadLayered(
  sklb, basePap, baseRecord, overlayPap, overlayRecord, 0.5,
);
layered.sample(0.75);
const pose = layered.currentLocalPose(["j_te_r"]);
```

权重范围为 `[0,1]`。跨动作过渡可以先分别采样，再混合当前姿态：

```js
a.sample(tA);
b.sample(tB);
a.blendCurrent(b, 0.35, "j_te_r");
const world = a.currentBoneWorld("j_te_r");
```

`subtree` 只混合指定骨及其后代。平移与缩放线性混合，旋转取四元数短弧。

## 武器挂点

场景中的武器通过骨挂载跟随角色：

```js
const grip = {
  parent:"rider",
  child:"sword",
  kind:"bone",
  anchor:"n_buki_r",
  offset:weaponToHand,
};
```

`weaponToHand` 是从武器模型空间到手骨局部空间的列主序 4×4 矩阵，默认是单位阵。角色姿态变化时，挂点使用当前 `world(n_buki_r) × weaponToHand` 求值。

角色、武器和特效共享场景时钟。需要逐帧检查挂点时使用 `entityWorld("sword")` 或 `entityWorld("rider", "n_buki_r")`。

局部骨架、武器独立姿态和实资源校验的详细记录见[文档归档](archive/README.md)。
