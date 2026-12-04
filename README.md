# icexiv-renderer

FFXIV 模型、骨骼动作和特效预览器，提供 Rust 与 WebGPU 接口。输入为从 SqPack 提取的逻辑文件：装备 MDL（Win32 `0x01000005` 或 `0x01000006`）、材质和纹理、配套的 SKLB／PAP，以及 AVFX 和它引用的资源。

装配流程见[文档首页](docs/README.md)。按物品查看中断、资源回退和加载器诊断，见[物品装配审计](docs/render-inventory.md)。

## 开发与构建

`nix develop` 提供 Rust（含 WASM 目标）、匹配的 wasm-bindgen CLI、Node.js 和 Notist。`nix build .#native` 构建 Rust 库，`.#sdk` 构建可分发的 Web SDK，`.#action-import` 构建动作资源导出器，`.#site` 构建文档站。使用 `nix flake check` 检查构建产物。在开发环境中运行 `notist build` 可将文档写入 `notist-output/icexiv-renderer/`。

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
- **Mesh / Textures / Rig**：隔离 LOD 0 网格，查看三角形、顶点、材质槽与缓冲大小；检查解码纹理的数组层、RGBA 通道和指针下的源像素；叠加骨架并查看当前帧的骨骼变换。

## 浏览器渲染检查台

开发时可用浏览器检查大量物品的模型、常驻特效和试穿效果：

```sh
nix develop
just build
just lab
```

`just lab` 从相邻的 `../icexiv-db` 生成 `web/lab/index.json`；默认合并材质和特效完全相同的物品（行尾显示 `×N`，搜索原 ID/名称仍能定位）。它不会直接暴露整个父目录，而是在临时目录里只链接 `pkg/`、`web/lab/` 和 `game-assets/models/` 后用 `miniserve` 启动；端口被占用会自动往后找，`just lab 9000` 可指定起点。支持按内容分 tab（全部/特效/动作/可试穿）、搜索、类型筛选、单件/试穿、开关与逐帧步进特效。详细说明见 [`web/lab/README.md`](web/lab/README.md)。该页面不进入 SDK 或发布包，需要本地游戏资源清单。

## Web SDK

`just build` 生成 `pkg/`，其中包含 WASM、浏览器组件和 TypeScript 声明。把目录整体发布到静态站点，或通过 `npm pack` 安装到宿主项目。通过 `viewport.loadScene(scene, {source})` 装配模型、人物、动作或特效。[接入示例](docs/integration.md) · [场景接口](docs/preview-scene.md)

## CI 与发行

PR 和 `main` 构建执行锁定的 `nix flake check`（native、WASM SDK、Notist），并保存 Web SDK 工件。推送到 `main` 会更新滚动预发布 `dev-build`；推送 `v*` 标签发布对应版本。Release 提供 `icexiv-renderer-web.tgz` 和 `SHA256SUMS`；部署方固定标签及 SDK 摘要，native 宿主可固定同一 Git 修订。SDK 不包含游戏资源。

## Native 接入

新的原生边界分为三层：

- `assets::Assets`：内容寻址的 CPU 模型、骨架和动画表；不依赖 `wgpu`。
- `scene::Scene`：实体、变换、骨骼姿势和固定步长时钟；构造与推进不需要 Renderer。
- `render::Renderer`：宿主的 wgpu device/queue、管线、深度目标和按 `AssetId` 复用的 GPU 模型缓存。

```rust
use icexiv_renderer::{assets::Assets, render::{Renderer, RendererOptions, RenderFrame}, scene::{EntitySpec, Scene}};

let mut assets = Assets::default();
let model_id = assets.insert_model(model); // WeaponModelData，可由现有加载器取得

let mut scene = Scene::new();
scene.add_entity(EntitySpec {
    model: model_id,
    ..Default::default()
})?;

let mut renderer = Renderer::new(
    device,
    queue,
    wgpu::TextureFormat::Rgba8UnormSrgb,
    RendererOptions::default(),
)?;

scene.advance(&assets, delta)?;
renderer.render(&target_view, &scene, &assets, RenderFrame {
    viewport: [width, height],
    ..Default::default()
})?;
```

同一个 Renderer 再次渲染同一 Scene，或切换到引用相同 `AssetId` 的另一个 Scene 时，会命中 GPU 模型缓存，不重复上传顶点、索引与纹理。`Renderer::stats()` 报告命中、未命中、淘汰和上传字节数。动态变换与关节矩阵仍按实体更新。默认缓存预算为 2 GiB；`examples/measure_assets.rs` 可输出单件物品的几何字节和纹理估算。

现有 `EffectPlayer` 与 Web SDK 保留，继续承担动作、常驻 AVFX、附件和旧场景协议；新 API 是后续统一这些功能的 CPU/GPU 主边界。

新宿主推荐从 `icexiv_renderer::prelude` 导入稳定边界；旧类型和入口同时保留在原路径，并可在 `icexiv_renderer::legacy` 中找到。此次整理只增加入口，不删除或修改现有公共路径。
