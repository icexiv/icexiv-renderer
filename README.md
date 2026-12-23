# icexiv-renderer

[当前版本 v0.6.1](https://github.com/icexiv/icexiv-renderer/releases/tag/v0.6.1)

FFXIV 模型、骨骼动作和特效预览器，提供 Rust 与 WebGPU 接口。输入为从 SqPack 提取的逻辑文件：装备 MDL（Win32 `0x01000005` 或 `0x01000006`）、材质和纹理、配套的 SKLB／PAP，以及 AVFX 和它引用的资源。

装配流程见[文档首页](docs/README.md)。按物品查看中断、资源回退和加载器诊断，见[物品装配审计](docs/render-inventory.md)。

## 开发与构建

`nix develop` 提供 Rust（含 WASM 目标）、匹配的 wasm-bindgen CLI、Node.js 和 Notist。`nix build .#native` 构建 Rust 库，`.#sdk` 构建可分发的 Web SDK，`.#action-import` 构建动作资源导出器，`.#site` 构建文档站。使用 `nix flake check` 检查构建产物。在开发环境中运行 `notist ssg build` 可将文档写入 `notist-output/icexiv-renderer/`。

## 原生模型检查器

`icexiv-inspector` 是 `icexiv-renderer` 根 crate 的原生程序，启用 `inspector` feature 后可直接读取本机游戏的 Win32 SqPack。

```sh
cargo run --locked -j4 --features inspector -- "/path/to/FINAL FANTASY XIV"
```

Nix 用户可用 `nix run .#inspector -- "/path/to/FINAL FANTASY XIV"`，开发环境内可用 `just inspector`。省略目录即可在窗口内选择安装目录、`game` 或 `game/sqpack`。启动时支持 `FFXIV_GAME_DIR`、`--model <逻辑路径.mdl>` 和 `--paths <本地路径清单>`（每行一个 MDL 或 PAP 逻辑路径）。

Rust 宿主启用同一 feature 后，可在主线程调用 `icexiv_renderer::inspector::run(options)`；`icexiv_renderer::inspector::Options` 接受 `directory`、`model` 和 `paths`，也可用 `Default::default()` 打开选择窗口。

- **Models**：后台扫描本体和资料片的索引，按 DAT 条目类型列出模型，可按已知路径、匿名条目的哈希、DAT 文件名或资源类别筛选。未还原路径的模型仍可直接打开；依赖相对路径的材质或骨架可能需要补充路径。已知完整的 MDL 路径可在搜索框按回车直接定位，无需等扫描结束。视口左拖旋转，右拖或中键拖动平移，滚轮缩放，双击复位。
- **Motion**：选择与骨架匹配的 PAP，再选包内动作记录；`Resource paths` 可指定 SKLB / PAP。空格播放或暂停，左右键逐源帧步进，Home / End 跳到两端。可拖动时间尺、吸附到帧、设循环入出点、变速、缩放和中键平移。`Events` 按 actor / track 显示内嵌 TMB 命令及其资源引用（30 单位/秒）；`Bone curves` 显示指定骨的局部平移、四元数或缩放采样曲线。事件用于检查，不执行音效、AVFX 或子时间线。
- **Frame**：查看同一帧的 HDR 场景色、深度、横向 / 纵向 Bloom 和最终合成；单击像素可读取所选附件的原始 RGBA 或设备深度。支持法线、UV、基础色等材质调试视图。`Scene submission` 按实际提交顺序展示 draw、索引区间、shader 入口、顶点布局、剔除、深度和混合状态；从该 draw 的 `Material textures` 可直接打开对应纹理。
- **Mesh / Textures / Rig**：检查自动或强制 LOD 0–2 的提交，隔离各档网格，查看三角形、顶点、材质槽与缓冲大小；检查解码纹理的数组层、RGBA 通道和指针下的源像素；叠加骨架并查看当前帧的骨骼变换。

## 浏览器渲染检查台

Render Lab 用于批量检查已导出的物品模型、常驻特效和试穿效果。将 `ICEXIV_DB` 设为包含 `game-assets/models/manifests/<物品 ID>.json` 和 `game-assets/models/objects/sha256/` 的导出根目录。

```sh
nix develop
just build
ICEXIV_DB=/path/to/archived-export just lab
```

当前 icexiv-db 使用 `cdn/assets/` 下的 B+Tree 索引和 blob。在 icexiv-db 中运行 `just verify-assets` 校验资源库，要查看物品页面的实时预览，在两个终端分别运行 `just serve-cdn` 和 `GAME_ASSETS_SOURCE=local bun run dev`。[Render Lab 用法](web/lab/README.md) · [数据库站点开发说明](https://github.com/icexiv/icexiv-db#readme)

## Web SDK

`just build` 生成 `pkg/`，其中包含 WASM、浏览器组件和 TypeScript 声明。把目录整体发布到静态站点，或通过 `npm pack` 安装到宿主项目。通过 `viewport.loadScene(scene, {source})` 装配模型、人物、动作或特效。[接入示例](docs/integration.md) · [场景接口](docs/preview-scene.md)

浏览器视口默认使用 **4× MSAA** 改善模型轮廓和衣料边缘的锯齿。宿主 UI 不应硬编码支持哪些设置，应查询 renderer 提供的能力描述：

```js
const viewport = document.querySelector("icexiv-viewport");
const { settings } = await viewport.getRenderCapabilities();

// 根据 setting.type / values / min / max / default 动态生成控件
for (const setting of settings) {
  const current = await viewport.getRenderSetting(setting.id) ?? setting.default;
  console.log(setting.id, setting.label, current, setting.values);
}

// 打开场景前应用默认值或用户选择
const msaa = settings.find(setting => setting.id === "msaa");
await viewport.setRenderSetting(msaa.id, 1);
await viewport.loadScene(scene, { source });

// 运行时切换：短暂重建 GPU 场景，保留场景选择、相机、播放进度和特效开关
await viewport.setRenderSetting("msaa", 4);
```

`getRenderCapabilities()` 在打开场景前后都可调用；新增渲染设置时，只需扩展 renderer 的 schema 和对应 setter，DB 的通用设置面板无需修改。MSAA 只平滑几何边缘，不改善贴图本身在低分辨率下的模糊或闪烁；后者需要提高渲染分辨率（DPR）或使用超采样。原生 `Renderer` 可通过 `RendererOptions { msaa_samples: 4, ..Default::default() }` 启用同样的 4× MSAA。

使用真实游戏资源验证时，角色验收会检查换装、局部骨架和持握位置，动作验收会检查 C010、C012 与确定性重放。[角色验收](tools/action/actor-preview.md) · [动作验收](tools/action/action-preview.md)

## CI 与发行

PR 和 `main` 构建执行锁定的 `nix flake check`（native、WASM SDK、Notist），并保存 Web SDK 工件。推送到 `main` 会更新滚动预发布 `dev-build`；推送 `v*` 标签发布对应版本。Release 提供 `icexiv-renderer-web.tgz` 和 `SHA256SUMS`；部署方固定标签及 SDK 摘要，native 宿主可固定同一 Git 修订。SDK 不包含游戏资源。

发版前必须通过全部硬性门禁——**严禁跳过真实浏览器 WebGPU（Dawn/Tint）全量 WGSL 编译校验**（`npm run check:webgpu-wgsl` / `just check-webgpu-wgsl`），原生 `naga` 无法替代此项。完整流程见[发版前测试规范与检查清单](docs/release-checklist.md)。

## Native 接入

`Assets` 保存可共享的 CPU 模型、骨架和动画。`Scene` 按 60 Hz 推进实体、骨骼挂点、动作与常驻特效。`Renderer` 持有 GPU 设备和缓存，可用于连续渲染多个场景。

在开发环境中运行武器预览示例。参数依次为游戏目录、模型编号、部件编号和变体编号。

```sh
cargo run --locked --no-default-features --example scene_renderer -- "/path/to/FINAL FANTASY XIV" 5004 8 4
```

示例从 SqPack 加载武器、骨架和挂载特效，向离屏纹理绘制一帧，切换 MSAA 后重绘，并打印特效数量与 GPU 缓存统计。宿主每帧调用 `Renderer::step_and_render` 即可保持相机、特效模拟和画面同步。[完整示例](examples/scene_renderer.rs) · [Native 宿主集成](docs/integration.md) · [0.1.0 公共 API 迁移对照](docs/migration-0.1.md)
