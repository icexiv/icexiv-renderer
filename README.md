# icexiv-renderer

FFXIV 模型、骨骼动作和特效预览器，提供 Rust 与 WebGPU 接口。输入为从 SqPack 提取的逻辑文件：装备 MDL（Win32 `0x01000005` 或 `0x01000006`）、材质和纹理、配套的 SKLB／PAP，以及 AVFX 和它引用的资源。

预览显示 LOD 0 的 normal/glass 网格，自动居中，以相机相对光源显示绑定姿势。传入配套 MTRL 和 TEX 后，每个材质槽可使用索引图与 Dawntrail 色表、或漫反射贴图绘制装备配色。只传 MDL 时显示中性材质。轨道相机与灯光基于 `xiv-companion` (`1a7950a`) 的 `renderer/model/material/uniforms.rs`。支持的采样器和外观限制见[装备模型预览](docs/README.md)，按变体绑定材质见[宿主集成](docs/integration.md)。

项目的渲染范围、已知缺口和按资源查询的办法见[渲染覆盖清单](docs/render-inventory.md)。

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

[`EquipmentViewer` 与 `SkeletonClip`](docs/motion.md) 支持装备蒙皮和独立骨姿态采样。[武器常驻特效](docs/weapon-effects.md)由 `effects/` 模块按需提供；在同一个场景中绘制武器与特效，可随角色的持械骨更新挂点。

[从 Action ID 播放动作与特效](docs/action.md)给出飞石（119）的资源导出、浏览器示例和 SDK 调用方式。

需要带 `wasm32-unknown-unknown` 标准库的 Rust 工具链、Node/npm 和与 Cargo.lock 匹配的 `wasm-bindgen-cli 0.2.129`。

```sh
just build
```

输出 `pkg/icexiv_renderer.js`、`pkg/icexiv_renderer_bg.wasm` 与 TypeScript 声明。将 `pkg/` 放到静态站点，保留 JS 和 WASM 的相对位置。构建后也可以 `npm pack`，在宿主项目安装本地 tarball，以 `@icexiv/renderer` 导入。WASM 文件使用 `application/wasm`。示例 `examples/viewer.html` 可通过 localhost 或 HTTPS 的静态站点打开，选择本地文件并拖动旋转。

```js
import init, { EquipmentViewer } from "./pkg/icexiv_renderer.js";

await init();
const viewer = await EquipmentViewer.create(canvas); // canvas.width/height 是像素大小
viewer.setModel(mdlBytes); // Uint8Array
viewer.draw(0.35, 0.1);   // yaw、pitch，弧度。调整大小或角度后再 draw
// 替换装备时可复用 viewer。页面卸载时：
viewer.free();
```

页面应捕获初始化/加载错误：浏览器需支持 WebGPU，MDL 解析错误会抛出 JavaScript Error。SDK 不自建帧循环。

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
