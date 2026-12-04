# 副手与双持

`setOffhandBundle` 把第二个武器部件装到当前角色的 `n_buki_l`。它接受与主武器相同的 `export` 清单；没有常驻特效的部件使用 `export --owner`，仍需模型、材质和 SKLB。

```js
// 已装载角色和主武器。
await viewer.setOffhandBundle(secondaryManifest, read, {grip});
await viewer.setOffhandVisible(false);
await viewer.setOffhandVisible(true);
await viewer.clearOffhand();
```

`read(logicalPath, sha256)` 返回校验过的资源字节。`grip` 是从副武器模型空间到左手骨骼空间的列主序 4×4 矩阵，默认是单位阵。

每次角色姿态变化时，副武器使用 `world(n_buki_l) × grip` 更新根变换、蒙皮和 ElementId。这个入口需要已装载且具有 `n_buki_l` 的角色。删除角色会同时卸下副武器。

## 诊断与动作绑定

```js
const diagnostics = await viewer.offhandDiagnostics();
```

没有副手时返回空数组。动作宿主可以用 `{origin:1, kind:2, id:…}` 选择副武器的 C010 绑点来源；`kind:1` 仍读取主武器。两者的 ElementId 保持独立。

主武器、角色和副武器共用相机、深度和绘制排序。副手常驻特效使用独立资源表和播放时钟；`triggerOffhand` 只触发副手，`triggerResident` 仍选择主武器。

## Native

Rust 接口位于 `icexiv_renderer::scene::offhand`：

```rust
player.set_offhand_bundle(&manifest, read, options)?;
player.clear_offhand();
```

`OffhandManifest.mounts` 为空表示没有常驻 AVFX。`offhand_elements()` 返回副武器当前姿态下的世界空间绑点。

详细绑定规则和验收记录见[文档归档](archive/README.md)。
