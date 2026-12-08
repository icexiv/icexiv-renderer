# 地图模型的 VerticalFog

同版 Win32 SqPack 的两张地图板在每档 LOD 中各有一个雾网格。渲染器现在按该网格的索引和 MTRL 绘制两遍。第一遍读取当前场景深度，根据雾面和接收面的世界高度差混色。第二遍将雾面写入深度，供后续半透明物体遮挡使用。

## 原包与 LOD

游戏版本为 `2026.11.25.0000.0000`。0098 和 0111 来自 `bg/ex1/01_roc_r2/dun/r2d1/bgplate/`，0050 来自 `bg/ffxiv/wil_w1/dun/w1d4/bgplate/`。下表的索引起点以当前 LOD 索引缓冲中的 u16 元素计；普通网格范围写作起点＋数量。

| MDL | LOD | 普通网格 | VerticalFog 网格 | 顶点数 | 子网格表索引 | 索引起点＋数量 | MTRL 槽 |
|---|---:|---:|---:|---:|---:|---:|---:|
| 0098 | 0 | 0＋8 | 8 | 31 | 15 | 4062＋96 | 8 |
| 0098 | 1 | 9＋8 | 17 | 14 | 31 | 4062＋36 | 8 |
| 0098 | 2 | 18＋8 | 26 | 12 | 47 | 4062＋27 | 8 |
| 0050 | 0 | 0＋9 | 9 | 13 | 67 | 13920＋30 | 4 |
| 0050 | 1 | 10＋9 | 19 | 12 | 128 | 7185＋30 | 4 |
| 0050 | 2 | 20＋7 | 27 | 12 | 168 | 2874＋30 | 4 |
| 0111 | 0 | 0＋5 | 空，5＋0 | — | — | — | — |
| 0111 | 1 | 5＋5 | 空，10＋0 | — | — | — | — |
| 0111 | 2 | 10＋5 | 空，15＋0 | — | — | — | — |

每个非空雾网格恰有一个子网格。0098 引用 `bg/ex1/01_roc_r2/dun/r2d1/material/_r2d1_u1_vfog1a.mtrl`，0050 引用 `bg/ffxiv/wil_w1/dun/w1d4/material/w1d4_t1_vfog1a.mtrl`。两份 MTRL 均为 284 字节，标志为 `0x0d`，都指向 `verticalfog.shpk`。两份都通过 `g_Sampler` 引用 `bgcommon/nature/verticalfog/texture/_n_verticalfog_000.tex`，并采用包的默认材质键。0098 的线性 RGBA 为 (0.67733, 0.72580, 0.77420, 1)，有符号密度为 0.1。0050 为 (0.05, 0.1, 0.4, 0.4)，密度为 0.01。

| 解包内容 | SHA-256 |
|---|---|
| 0098.mdl | `e5982c9fa5792ae62f52bc484ed011439818f441119cff913354aebbb9c44bc3` |
| 0050.mdl | `393f8e83cf32cf351e0fef689fb4a470a48d85fa60e2c417e476a621a568d6d7` |
| 0111.mdl | `c20e316fc111dc281c6ff4bf769b23a1e2e2ae4efc39e199883b5bb0fbe11f3f` |
| 0098 MTRL | `3e44eeed78cfc435dabc0ed4942ff2e9349d33b2fc91ea20f84b453e035af2cb` |
| 0050 MTRL | `d7e13a2448f34ec9c4e62e4a97d92144ce4e5c50fa66b70530f2a032fb76ff17` |
| shader/sm5/shpk/verticalfog.shpk | `5e506155d8888fd7cc2ba57e497ee371721ba1e0c774f1634648145e8d716b8b` |
| ffxiv_dx11.exe | `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4` |

## SHPK 与提交顺序

原始 SHPK 为 79,991 字节，有 6 个 VS、9 个 PS、16 个节点和 8 个别名。16 个节点各含一个 `PASS_WATER_Z`（`0x24cdf1ea`）。场景键 `AddLayer`（`0xea931eca`）默认选 `AddLayer0`，材质键 `0xdbd08c23` 默认值为 `0x34775c9a`。在这组默认值和 MAIN 视图下，Color 选 VS0/PS0，Depth 选 VS1/PS1。可以从原包分别截取偏移/长度 4708/2840、20144/6616、7556/1768、26760/500 的 DXBC，用 `vkd3d-compiler -x dxbc-tpf -b d3d-asm` 复核指令。

VS0 将雾面的世界高度传给 PS0。PS0 采样屏幕深度，通过逆视投影重建接收面高度，计算 `max((fogY − receiverY) × 有符号密度 × 实例强度, 0)`，再以材质 alpha 为上限。材质色、密度和径向衰减区间分别位于材质常量缓冲字节 0、52、40。PS2 按顶点传入并插值的局部 XZ 半径裁剪/衰减，PS3 读取顶点 alpha 并在小于 1e−5 时裁剪，PS4 使用两者。深度节点的 PS1 返回零，最终颜色写掩码由管线控制。

同版客户端 `0x1402ad840` 调用 LOD 选择，并在 `0x1402adaab`、`0x1402adab0` 读取该档雾网格的数量与起点。每个网格依次进入 `0x1402adb00`，按原始网格的材质索引取 MTRL，以两组固定状态提交索引范围。pass 表在 `0x1428c9900`，水色 `PASS_WATER` 对应槽 9，`PASS_WATER_Z` 对应槽 10。以下键列出队列阶段与低位排序值。

| 提交 | 排序键 | 深度 | 固定混合/写掩码 | 光栅化 |
|---|---|---|---|---|
| Color | `0x0a400000` | `0x0d`，LessEqual，只读 | `0x07880541`，RGB 用源 alpha 与 1−源 alpha，目标 alpha 原样保留，写 RGBA | `0x7`，实心、CCW 正面、剔除背面 |
| Depth | `0x0afffffd` | `0x0f`，LessEqual，写深度 | `0x8010`，颜色写掩码为零 | 同上 |

固定状态可从客户端 `0x1402add96` 至 `0x1402aded8` 的赋值及 `0x140237cc8`、`0x1402381d6`、`0x14023843f` 的 D3D11 描述符解码复核。两个提交使用相同索引。深度提交覆盖整片可见雾面，包括颜色 alpha 为零的部分。

## 生产入口与像素对照

`StandaloneSpec::load` 的 Mesh 分支经 exact loader 读取原包中的绝对 bg/bgcommon 材质路径。准备阶段仅为有效的 VerticalFog 角色与包组合建立专用批次。`Scene::spawn` → `Renderer::step_and_render` → `ModelRenderContext::render_scene_with_vfx_batches` 在普通不透明、裁切和抖动深度之后绘制雾色，再写雾面深度并继续常规半透明阶段。雾提交按实例和网格表顺序使用原始索引。仅在存在可见雾批次时拆分场景 pass。雾着色器 `shaders/vertical_fog.wesl` · wgpu 管线状态 `src/render/model/vertical_fog.rs`

384×384、yaw 0.4、pitch 0.85、zoom 2.6，RTX 4070 Ti SUPER / Vulkan。基线从 `83dd4fd` 导出，用同一公开入口、相机、真实材质和取样数渲染。旧 exact loader 由 MDL 的原始引用生成显式材质表。新版本直接解析路径。为了固定相机包围盒，两侧在普通网格尾部附加未被索引的雾面顶点。前后归档帧均使用可见雾角色；新版本另用隐藏雾角色的帧复核，每个隐藏帧和对应基线 PNG 均逐字节一致。

| 地图板 | MSAA | 新版本与基线的 RGBA8 变化像素数 |
|---|---:|---:|
| 0098 | 1× | 36,805 |
| 0098 | 4× | 37,248 |
| 0050 | 1× | 7,224 |
| 0111 普通网格 | 1× | 0 |

单张地图板只包含场景的一部分。0098、0050 的 1× 机位中，雾面改变的像素全部落在原背景上，既有实体像素分别为 10,121、32,424 个，全部保持原值。4× 则有 333 个非背景像素产生变化。下图依次为基线、当前输出与放大四倍的 RGB 差，统计使用未缩放的完整帧。[完整 PNG 哈希与差分范围](measurements.json)

![三张地图板与基线、修复后及差分对照](plates.png)

接收面试验复用 0098 真实雾网格索引与 MTRL，将其水平范围缩放到 1/4，雾面放在 y=0，以控制深度精度。下方接收面的 y 分别为 −2.5、−7.5 时，线性 HDR 读回与 alpha 0.25、0.75 的预期混色分别吻合 1,444/1,444 个中心像素（每通道绝对误差小于 0.007）。接收面移至 y=1 时，1,444/1,444 个像素保持原色。三组逐像素比较的目标 alpha 全部相等。透明接收面置于零颜色强度雾层下方时，中心像素被第二次提交的深度遮挡。隐藏雾网格后可以看到该接收面。

## 运行边界与复验

- 独立模型预览采用基础层实例强度 1、近远色均为白、附加层与天气散射权重为零，对应主视图 AddLayer0。客户端还会按环境/实例状态门控整个雾阶段，在辅助层强度大于零且贴图已绑定时选择带噪声的包节点。PS5–PS8 的流动 TEX、天空光照/LUT 与游戏内逐帧颜色需要场景提供相应输入。未做游戏客户端同机位截帧比色。
- 此提交基于 `83dd4fd`，渲染入口默认提取 LOD0。表中 LOD1 和 LOD2 通过同版 MDL 元数据逐档核验。本次 GPU 像素对照与批次数断言针对默认选档。整合源码 `a219cc9` 在同一帧按实例的 LOD 筛选两遍提交。0098 的档 0/1/2 分别只画 mesh 8/17/26（每遍 96/36/27 个索引），0050 只画 9/19/27（每遍各 30 个索引），0111 三档的两遍雾提交均为零。整合构建在 1×、4× 的选档回归见 `src/render/test_support/vertical_fog.rs`。完整地图中雾与原生水色/水深、AVFX 在各自队列槽中的交叠仍待场景级验证。
- 公开生产入口 GPU 测试将设备限制为每阶段 16 张 sampled texture、16 个 sampler，并在同一设备切换 1× 与 4×。实测原生 Vulkan；wasm32 构建检查通过。原生 `--all-features --all-targets` 检查通过，`assembly-audit gpu-tests` 库测试 623 项通过。两项依赖原包的 GPU 试验单独运行。可复验测试 `src/render/test_support/vertical_fog.rs`

从仓库根目录运行，下列 `XIV_GAME_DIR` 指向含 `sqpack` 的同版本游戏目录。测试输出包含每个样本的各档真实雾网格及子网格、索引范围、材质名和 PNG 差异。

```sh
export XIV_GAME_DIR="$HOME/LinuxGames/ffxiv/game"
export XIV_ALLOW_GPU_TESTS=1
export XIV_FOG_OUTPUT=/tmp/vertical-fog-frames
cargo test --locked --features gpu-tests --lib vertical_fog_tests -- --ignored --nocapture --test-threads=1
cargo test --locked --features 'assembly-audit gpu-tests' --lib -- --test-threads=1
cargo check --locked --all-features --all-targets
cargo check --locked --target wasm32-unknown-unknown
```
