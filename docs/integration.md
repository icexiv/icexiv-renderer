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

Worker 在解析模型后向宿主请求材质和纹理。相互独立的读取可以并行，宿主返回真实字节即可。传入的 `AbortSignal` 用于取消当前场景加载。`viewport.getDiagnostics()` 记录每个资源组的批次数、已读取文件数和确认缺失的路径。

## Native

宿主提供 wgpu 设备、队列和目标视图，创建设备时使用 `Renderer::required_limits(adapter.limits())`。武器预览可以直接从本地 SqPack 读出模型、骨架、材质和常驻特效。以下代码中的 `packed_model_id` 是含 model、body、variant 的武器模型编号。

```rust
use icexiv_renderer::prelude::*;
use icexiv_renderer::scene::prop::PropAssets;

let mut resource = SqPackResource::from_existing(game_dir);
let weapon = PropAssets::load(&mut resource, packed_model_id, true)?;
let mut assets = Assets::new();
let mut scene = Scene::new();
let owner = scene.spawn(&mut assets, EntitySpec::default(), weapon)?;

let mut renderer = Renderer::new(device, queue, target_format, RendererOptions::default())?;
let frame = RenderFrame { viewport: [width, height], ..Default::default() };
renderer.step_and_render(&target_view, &mut scene, &assets, frame, delta_seconds)?;
```

窗口每帧重复最后一行，传入实际视口尺寸和两帧间隔。只重绘当前状态可调用 `renderer.render(&target_view, &scene, &assets, frame)`。宿主可以通过 `scene.set_resident_enabled(owner, enabled)` 控制常驻特效，通过 `scene.replay_resident(owner)` 重播。CPU 侧需要独立求值时，先用 `scene.set_camera_view(...)` 提供 AVFX Camera Binder 需要的视图，再调用 `scene.advance(&assets, delta_seconds)` 或 `scene.step_ticks(&assets, ticks)`。

所有实体类型（角色、武器、装备、怪物、家具、陆行鸟或裸网格）均通过 `EntityBundle` 装配，统一经由 `Scene::spawn` 挂入场景、`Scene::replace` 原地替换（自动保留子挂点与兼容骨骼姿态）；骨骼挂点使用 `EntitySpec::parent` 和 `anchor_bone`，动作程序通过 `Scene::play_action` 绑定到实体。场景的背景与灯光从 `SceneEnvironment` 读取。单帧显式指定的背景颜色和偏离默认值的光照参数优先。

异步宿主可将同一个 `AsyncResource` 交给 `EntityBundle::load_async`（以及 `ActorAssets::load_async` / `PropAssets::load_async` / `StandaloneSpec::load_async`）。远程数据源可覆写 `read_batch` 一次读取一组文件，并保持输入顺序。`ResourceError::FileNotFound` 表示路径缺失，取消与 I/O 故障各有自己的错误类型。

`Renderer::stats()` 中的 `texture_cache_hits` 和 `texture_cache_misses` 统计材质纹理的复用与上传。`live_texture_bytes` 只计算仍有引用的纹理，同一份公共贴图由多个模型持有时计一次。

以下示例包含完整的设备创建、离屏目标和运行时 MSAA 设置，可用本地游戏目录运行。[Native 端到端示例](https://github.com/icexiv/icexiv-renderer/blob/main/examples/scene_renderer.rs)
