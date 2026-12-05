# 迁移指南：升级至 `0.1.0-alpha.1`

`0.1.0-alpha.1` 对 Native Rust 与 Web SDK 公共接口做了一次显式的 breaking cleanup，收敛了根导出与历史武器优先命名，建立了 `Assets / Scene / Renderer`、`AsyncResource`、`SceneDocument`（单一协议源）与结构化诊断边界。

## 1. 版本与兼容窗口

- `legacy` feature 在 `0.1.0-alpha.1` **默认开启**，保留 `icexiv_renderer::legacy::*`（全部标记 `#[deprecated(since = "0.1.0-alpha.1")]`）。
- 宿主可通过关闭默认 feature 在编译期验证已彻底摆脱旧 API：

```toml
icexiv-renderer = { git = "...", default-features = false }
```

- 在正式发布 `0.1.0` 前，将移除 `legacy` feature 及 Web 侧标注 `@deprecated` 的旧方法。

---

## 2. Native Rust 迁移对照

### 模块与导入路径

| 旧写法 | `0.1.0-alpha.1+` 新写法 |
| --- | --- |
| `use icexiv_renderer::{EffectPlayer, EffectAssets};` | 推荐改用 `use icexiv_renderer::prelude::*;`（`Assets` / `Scene` / `Renderer`）；过渡期可在 `icexiv_renderer::legacy::{EffectPlayer, EffectAssets}` 找到 |
| `use icexiv_renderer::resource::{Resource, MemoryResource, SqPackResource};` | `use icexiv_renderer::prelude::*;` 或 `use icexiv_renderer::assets::{Resource, AsyncResource, SyncResource, MemoryResource, SqPackResource};` |
| `use icexiv_renderer::{PapPose, AnimationError, material_paths};` | `use icexiv_renderer::animation::{PapPose, AnimationError};`、`use icexiv_renderer::paths::material_paths;` |
| `use icexiv_renderer::timeline::*;` / `actor::*` / `standalone::*` | `use icexiv_renderer::scene::{timeline, actor, standalone};` |
| `use icexiv_renderer::assets::{WeaponModelData, EquipmentModelData, FurnitureModelData, CharaModelData, CharacterAssemblyData};` | 统一改为 `icexiv_renderer::assets::LoadedModel`（含加载元数据与诊断）或 `icexiv_renderer::assets::ModelAsset`（纯渲染资产） |
| `use icexiv_renderer::assets::AvfxFile;` | `use icexiv_renderer::assets::avfx::AvfxFile;` |
| `use icexiv_renderer::render::{ModelRenderContext, ModelInstance, WeaponRenderer};` | 主入口改用 `icexiv_renderer::render::Renderer`；底层访问改为 `icexiv_renderer::render::low_level::{ModelRenderContext, ModelInstance}` |
| `ModelRenderContext::required_limits(adapter.limits())` | `Renderer::required_limits(adapter.limits())` |

### 异步资源与加载

`0.1.0-alpha.1` 以 `AsyncResource`（支持 `read_optional` 与 `read_batch`）为主接口，`Resource` 保留为同步接口并通过 `.into_async()` / `SyncResource::new(...)` 零开销适配：

```rust
use icexiv_renderer::assets::load::load_weapon_model;
use icexiv_renderer::assets::loaders::WeaponModelLoadRequest;
use icexiv_renderer::prelude::*;

let resource = SqPackResource::from_existing(game_dir).into_async();
let loaded = pollster::block_on(load_weapon_model(&resource, &request))?;

let mut assets = Assets::new();
let (model_id, diagnostics) = assets.insert_loaded_model(loaded);
```

### 结构化错误与诊断

- `Assets` / `Scene` / `Renderer` 的公共方法返回类型化错误 `AssetError` / `SceneError` / `RenderError`（不再返回 `anyhow::Error`）。
- 诊断统一使用 `icexiv_renderer::diagnostics::{DiagnosticEvent, DiagnosticDomain, DiagnosticCode, Severity}`。

### 快捷替换参考（Codemod 示例）

```sh
# 1. 资源模块路径迁移
rg -l 'icexiv_renderer::resource::' | xargs sed -i 's/icexiv_renderer::resource::/icexiv_renderer::assets::/g'

# 2. 场景子模块路径迁移
rg -l 'icexiv_renderer::timeline::' | xargs sed -i 's/icexiv_renderer::timeline::/icexiv_renderer::scene::timeline::/g'
rg -l 'icexiv_renderer::actor::' | xargs sed -i 's/icexiv_renderer::actor::/icexiv_renderer::scene::actor::/g'

# 3. 模型类型通用化
rg -l 'WeaponModelData|EquipmentModelData|FurnitureModelData|CharaModelData|CharacterAssemblyData' \
  | xargs sed -i -E 's/\b(Weapon|Equipment|Furniture|Chara)ModelData\b|\bCharacterAssemblyData\b/LoadedModel/g'
```

完整原生端到端示例见 [`examples/scene_renderer.rs`](https://github.com/icexiv/icexiv-renderer/blob/main/examples/scene_renderer.rs)。

---

## 3. Web SDK 迁移对照

### 协议单一来源与依赖固定

- `web/scene-protocol.d.ts`（打包后可通过 `@icexiv/renderer/protocol` 导入）由 Rust 协议定义生成并在测试中防漂移校验，`icexiv-viewport.d.ts` 直接重新导出其全部类型。
- 下游 Web 项目（如 `icexiv-db`）可直接通过 GitHub Release 的不可变 `.tgz` URL 安装，由 `bun.lock` / lockfile 自动锁定完整性哈希，无需再手工维护 `RENDERER_SDK_SHA256`：

```json
{
  "dependencies": {
    "@icexiv/renderer": "https://github.com/icexiv/icexiv-renderer/releases/download/v0.1.0-alpha.1/icexiv-renderer-web.tgz"
  }
}
```

### 方法对照

| 已废弃方法（`@deprecated`） | 推荐用法 |
| --- | --- |
| `openScene()` + `setActorBundle()` / `updateActorBundle()` | `loadScene({ entities: [{ id: "actor", asset: { kind: "actor", ... } }] }, { source })` |
| `setStandalone()` / `clearStandalone()` | `loadScene({ entities: [{ id: "item", asset: { kind: "object", ... } }] }, { source })` / `dispose()` |
| `addProp(id, main, bone, ...)` | 在 `SceneDocument` 中添加 `prop` 实体并在 `attachments` 中声明 `{ parent, child, kind: "bone", anchor }` |
| `playActionBundle()` / `selectAction()` | 在 `SceneDocument.actions` 中声明并通过 `selectEntityAction(entity, id)` 触发 |
| `selectPart(id)` | `selectVariant(entity, id)` |
| `setEffectEnabled()` / `replayEffect()` | `setEntityResidentEnabled(entity, enabled)` / `replayEntityResident(entity)` |
| `LegacyPreviewScene` (`parts`/`actor`/`props`) + `entityScene()` | 直接构造 `SceneDocument`（`entities` + `attachments`） |
| 硬编码 MSAA 选项 | 通过 `getRenderCapabilities()` 发现设置，通过 `setRenderSetting("msaa", 4)` 应用 |
| WASM 内部类 `WeaponEffectViewer` | 已更名为 `SceneViewportEngine`（仅由内部 worker 调用） |

完整 Web 端到端示例见 [`examples/scene-v2.html`](https://github.com/icexiv/icexiv-renderer/blob/main/examples/scene-v2.html)。
