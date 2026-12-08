# 模型 LOD 的绘制与自动切换

同版 Win32 原包、默认物品装配、原生 Vulkan 和浏览器 WebGPU 均验证了三档 MDL。六个物品 MDL 的 CAS 字节与本机 SqPack 解包字节 SHA-256 逐一相同。数据库为游戏版本 `2026.11.25.0000.0000`，VFS 根为 `a762d151d3202e868a3d8fc29b9aff571bf33641afb794de525122f895f460c6`。实现提交为 `4db78e2`、`c2c2370`，基线为 `83dd4fd`。[四件默认装配记录](assembly.jsonl)

| 物品 | 原文件档位 | 强制 0 / 1 / 2 的实际索引数 | 自动选择实测 |
| --- | --- | --- | --- |
| [#100 过期青铜步兵剑](native-100.jsonl) | 0、1、2 | 660 / 660 / 540 | 同一把剑跨过两个阈值时依次提交 0、1、2。浏览器三档的 `firstIndex` 为 0、660、1320。前两档在这些视角下像素相同。 |
| [#24624 雷迦利亚G型取车证](native-24624.jsonl) | 0、1、2 | 54,279 / 32,985 / 17,988 | 三档各提交三个材质批次。原生相机 zoom 为 2.8、5、8 时分别选中 0、1、2，同机位自动与对应强制的提交和像素完全一致。 |
| [#48143 知见水晶（复制品）](native-48143.jsonl) | 三个独立 MDL 都有 0、1 两档 | 8,664 / 9 / 9 | 远档每个 MDL 都是一个 3 索引三角形。zoom 32 仍选 0，128 选 1。强制 2 回退 1。默认装配记录保留了原有的可选碰撞 `fun_b0_m1503.pcb` 缺失消息。 |
| [#6475 莫古信箱](native-6475.jsonl) | 仅 0 | 8,436 / 8,436 / 8,436 | 各档请求和远近相机都提交同一档的六个批次。 |

#24624 的三个强制档位使用同一机位、512×512 原生读回。原始图片可放大查看边缘和车内构件。

| LOD0 | LOD1 | LOD2 |
| --- | --- | --- |
| ![三档中细节最多的车型](24624-lod0.png) | ![中距离车型](24624-lod1.png) | ![远距离车型](24624-lod2.png) |

## 客户端阈值与预览距离

同版本 `ffxiv_dx11.exe` SHA-256 为 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。以下为 PE 首选基址下的虚拟地址。验证脚本从用户自己的可执行文件读取指令，用 #100 的原始 MDL 范围建立内存中的资源记录，并为可替换的驻留档位查询提供返回值。[指令复跑脚本](retail-selector.py) · [输入及输出](retail-selector.json)

- `0x140321c60` 解析 MDL 并保存普通 LOD 表指针。其记录步长为 `0x3c`，偏移 4 为模型范围，偏移 8 为纹理范围。`0x140322626–0x140322677` 将前两档的原始范围分别加单精度常量 25.0（`0x142134418`），模型结果写入资源句柄 `+0x284/0x288`，纹理结果位于 `+0x28c/0x290`。
- `0x14031f340` 的距离设置入口将输入平方。`0x14031e750` 的普通选择器对最多两个分界依次执行严格大于比较，返回首个高于距离平方的范围所对应的档位。相等即转入下一档，超出两档分界则用最后一档。返回值还受虚表 `+0x40` 给出的已驻留最细档约束。`0x14031e7b0` 先将强制请求限制到档数内，再用同一驻留约束。
- #100 的原始 `modelRange` 为 5.135571、16.758741、0，对应距离平方分界 30.135570526、41.758743286，单位距离约 **5.489587、6.462101**。每个分界均复跑了恰好等于它的浮点值和相邻两个可表示值。原生将真实相机放在各分界的 ±0.1%，两组 zoom 15.8252 / 15.8569 和 18.6287 / 18.6660 分别得到 0 / 1 和 1 / 2。
- 客户端 `0x14028fbb0–0x14028fc42` 的一条调用路径使用 XZ 平面距离平方，另有逐档权重选择器 `0x14031e7f0`。预览以轨道相机到各源 MDL 已准备网格包围盒中心的三维距离，除以实例世界变换的最大轴缩放，并使用单位权重。全部可用档在 GPU 端驻留。客户端其他对象类型、图形设置、流式驻留与逐帧过渡尚无同机位游戏实拍对照。
- 选择只遍历确有几何的档位。强制请求选不超过该请求的最粗可用档，若所有档都比请求粗则选现有最细档。单档、双档、缺中间档、缺首档和阈值相等均有测试。

## 几何、GPU 提交与入口

MDL 解析器按每一档声明的角色区间及全局 mesh 编号读取顶点声明，从该档自己的顶点流、索引缓冲和 shape mesh 区间解码。子网格索引以该网格的 `start_index` 为基准。材质使用该网格的材质序号及原名，骨骼使用该网格的 bone table、表内索引及其名称映射。探针逐索引将输出的顶点位置、蒙皮权重及原始骨骼索引与文件对照。#24624 三档的九个网格依次使用骨表 0、1、2，每表 90 骨，三个材质各自保留对应范围。用原包 104 骨 SKLB 和 mount.pap 的 cbnm_fmt_takeoff 记录驱动实际蒙皮，从 0.0 秒推进到 0.6 秒，三档分别改变 16,002、15,516、15,672 个 RGBA 像素，每帧仍恰好提交本档三个材质批次。地形专用的 TerrainShadow 独立表由单独的几何格式描述；本次提取面向普通 MDL 网格表。[提取实现](../../../src/assets/formats/mdl/geometry.rs) · [原生探针](../../../examples/model_lod_probe.rs)

GPU 缓存一次准备全部档位。每帧每个实例独立为每个源 MDL 选档，透明排序、加色、轮廓、深度预通道、贴花接收面及点光源阴影都使用这次选择。#100 的两个实例共用一个模型资产，沿 Z 轴相距 10 单位，同帧实际档位为 2 / 0，绕转 180° 后为 0 / 2。[同帧提交](native-100.jsonl) · [帧选择](../../../src/render/model/context.rs)

- 原生每帧使用 `ModelRenderOptions.lod_override: Option<u8>`，默认 `None`。跨帧设置为 `Renderer::set_setting("modelLod", value)`，可传字符串 `"auto"` 或整数 0、1、2。
- 浏览器宿主通过 `await viewport.setRenderSetting("modelLod", "auto")` 或数值 0、1、2 切换。inspector 提供 **Model LOD** 选择器；隔离某个源网格时会使用它所属的档位。CPU 网格公开 `ModelMesh.lod.level / ranges`，提交记录公开 `SurfaceDraw.lod`。独立 mesh 规格和普通物品复用同一选择器。
- 原生探针以 `Renderer::step_and_render` 提交，记录 `[instance, batch, lod, indexCount]` 及实际 RGBA8 读回 SHA-256。浏览器用生产 viewport、worker 和 WASM，测试在 worker 内观察真实 `GPURenderPassEncoder.drawIndexed` 的 `[firstIndex, indexCount]`，并与同视角强制档的 PNG 哈希逐一对照。四件均成功加载，无页面异常、GPU 未捕获错误、panic 或设备丢失。原生为 RTX 4070 Ti SUPER、Vulkan、驱动 620.73.04；浏览器为 BrowserWebGpu、4× MSAA。[浏览器记录](browser.jsonl) · [浏览器探针](../../../tools/check-model-lod.cjs)
- #48143 在既有 Cube 探针的两个机位，各比较启用与禁用立方图的输出。四张 PNG 均与 `83dd4fd` 的已验证输出相同。[原 Cube 回归](../model-cube/README.md)

## 地形与雾的交叉验收

同版 SqPack 的独立回归确认四个实物。0186 的 TEXCOORD5 顶点声明在 LOD0 无、LOD1 位于全局 mesh 9–14、LOD2 位于 16–21。UV 组将 `4db78e2` 与其 terrain 顶点消费代码合并，宿主邻边入口在其提交 `2425a89`。据该组同一实例的 GPU 记录，强制 0、1、2 分别提交 37、33、33 批，每档两次绘制的全部批次均属于指定档。将默认全零邻边输入换成非零，RTX 各改动 0、3,451、3,678 个像素；llvmpipe 各为 0、3,451、3,681。其单网格 GPU 输出与 CPU 位移对照逐像素相同。[本分支原包测试](../../../tests/model_lod.rs)

VerticalFog 原包映射如下。合并雾组的 `PASS_WATER_Z` 后，颜色及深度两次提交都应使用同一个已选档位。雾组负责两通道的绘制及验证。

| 地形 | LOD0 全局 mesh / 索引数 | LOD1 | LOD2 |
| --- | --- | --- | --- |
| r2d1/bgplate/0098 | 8 / 96 | 17 / 36 | 26 / 27 |
| w1d4/bgplate/0050 | 9 / 30 | 19 / 30 | 27 / 30 |
| r2d1/bgplate/0111 | 无 | 无 | 无 |

## 复跑

以下命令从本分支根目录运行。`XIV_GAME_DIR` 指向包含 `sqpack` 的同版本游戏目录。清单目录需含 `item-<ID>.json` 和 `cas/`，清单中的 `files` 是逻辑路径到 SHA-256 的映射。本机使用既有 `/tmp/renderer-hints-0sRA8G`，原始资产在用户本机读取。浏览器探针需要可用的 X11 显示、支持 WebGPU 的 Chromium 以及能从 Node 解析到的 Playwright。

```sh
export XIV_GAME_DIR="$HOME/LinuxGames/ffxiv/game"
export XIV_ALLOW_GPU_TESTS=1
export CARGO_TARGET_DIR="$(mktemp -d)"
inputs=/tmp/renderer-hints-0sRA8G
out="$(mktemp -d)"
cargo test --release --features 'gpu-tests assembly-audit' --lib
cargo test --release --test model_lod -- --ignored --nocapture
cargo run --release --features assembly-audit --bin icexiv-item-audit -- \
  --db /tmp/db-preview-64b506/db --items 100,24624,48143,6475 --jobs 1 --out "$out/assembly.jsonl"
for id in 100 24624 48143 6475; do
  cargo run --release --example model_lod_probe -- \
    "$inputs/item-$id.json" "$inputs/cas" "$out/$id" "$XIV_GAME_DIR" > "$out/native-$id.jsonl"
done
# Requires the Python unicorn package.
python3 docs/verification/model-lod/retail-selector.py \
  "$XIV_GAME_DIR/ffxiv_dx11.exe" "$out/native-100.jsonl"
cargo build --release --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir "$out/pkg" \
  "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/icexiv_renderer.wasm"
cp web/*.js "$out/pkg/"
CHROMIUM="$(command -v chromium)" node tools/check-model-lod.cjs "$out/pkg" "$inputs"
```

库测试为 623 通过、70 默认跳过。另行启用的原包地形测试、点光角色阴影、装备 shape、Cube 面与 mip、两项延迟贴花、模型 morph、水贴花测试全部通过。原生 release inspector、item-audit、示例和 wasm32 release / wasm-bindgen 均已构建。扩展到所有集成测试时仅 `tests/c012_controller.rs:142` 失败，期望 `Released`，实际为 `Detached`。将基线 `83dd4fd` 单独编译重跑同一测试，结果相同。
