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

导入 `icexiv_renderer::prelude::*`，通过 `AsyncResource` / `Resource` 加载模型到 `Assets`，用 `Scene` 管理实体、骨骼挂点和时钟，再用 `Renderer` 渲染帧；如需旧兼容入口（`EffectPlayer` 等），可在 `icexiv_renderer::legacy` 找到。详情见[`0.1.0-alpha.1` 迁移指南](migration-0.1-alpha.md) · [原生示例](https://github.com/icexiv/icexiv-renderer/blob/main/examples/scene_renderer.rs) · [Web 示例](https://github.com/icexiv/icexiv-renderer/blob/main/examples/scene-v2.html)
