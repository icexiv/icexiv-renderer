# 宿主集成

## Web

构建后发布整个 `pkg/`。在 HTTPS 或 localhost 上挂载 `<icexiv-viewport>`，把场景和资源读取器交给 `loadScene`。

```js
import "./pkg/icexiv-viewport.js";

const viewport = document.createElement("icexiv-viewport");
document.querySelector("#preview").append(viewport);

await viewport.loadScene({
  entities: [{id: "model", asset: {kind: "mesh", model: mdlPath}}],
}, {
  source: {read: readGameResource},
});
```

`mdlPath` 是游戏内逻辑路径。宿主的 `readGameResource(path, {signal})` 返回资源字节，确认缺失时提供 `NotFoundError`。要指定材质覆盖，可向 `mesh` 提供按 MDL 材质引用名索引的 `materials`。装备、角色、家具、挂点和动作见[场景接口](preview-scene.md)。

## Native

用 `Resource` 提供游戏资源，以 `ModelRenderContext` 创建模型实例，或用 `EffectPlayer` 装配带姿势和特效的场景。可从与 Web 相同的逻辑文件名开始。[模型加载接口](https://github.com/icexiv/icexiv-renderer/blob/main/src/assets/loaders/game_data.rs) · [原生离屏示例](https://github.com/icexiv/icexiv-renderer/blob/main/examples/snapshot_item.rs)
