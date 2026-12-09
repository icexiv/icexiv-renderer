# Volume TEX、透明排序、天气雾、点光阴影与场景时钟

Win32 国服 SqPack 版本为 `2026.11.25.0000.0000`。模型对照使用 NVIDIA GeForce RTX 4070 Ti SUPER、Vulkan、192 × 192 sRGB8。下文的改变像素数统计任一 RGB 通道变化的像素；黑底差图将绝对 RGB 差放大 6 倍。阴影另读回线性 RGBA16F。

## Volume TEX

| SqPack 路径 | 采样范围 | 与原始字节对照 |
|---|---|---|
| `common/graphics/texture/-caustics.tex` | L8，256 × 256 × 32，1 mip | 32 个不同切片，共 2,097,152 个 texel，RGBA 全部相等 |
| `bgcommon/nature/sky/texture/sky_387.tex` | BGRA8，8 × 32 × 2，6 mip | 599 个 texel，RGBA 全部相等。该资源的两个顶级切片相同 |
| `common/graphics/texture/-output_lut_p.tex` | BGRX8，16 × 16 × 16 | 将 D3 视图交给实际调色合成 pass，与独立解释 BGRX 字节得到的 CPU 色表整帧对照 |

![焦散纹理第 0、15、31 个 Z 切片的 GPU 采样，从上到下排列](caustics-slices.png)

`assets::loaders::load_volume_texture` 从异步资源读取完整的 Volume，包括重复偏移且数据完整的 packed profile。每级按独立 Z 切片解码，将紧密排列的 RGBA8 上传至 D3 纹理。压缩块在每个切片内取整，末级尺寸逐轴钳制到 1。加载器检查设备三维上限及整条 mip 链的 256 MiB 解码预算，返回供宿主绑定到 `texture_3d<f32>` 的 D3 视图。

探针在 texel 中心使用 `textureSampleLevel`，与直接解释原包 BGRA/L8 字节得到的参考值逐通道比较。BC1 单测另外覆盖 2 × 2 × 2 的两个不同颜色切片与 1 × 1 × 1 末级。RGBA8 为这一入口的输出精度。游戏资源缺少声明的 mip 字节时加载返回错误；没有自动将任意 3D TEX 指派给 2D 材质槽。[天空体纹理两个切片](volume-slices.png)

实际调用 `Renderer::load_color_lut` 后，`graded_fs` 通过已有的三线性 LUT 绑定采样原包 `-output_lut_p.tex`。与关掉 LUT 的对照相比，全帧 36,864 个像素改变；与独立解码 BGRX 色表经 `set_color_lut` 上传的整帧结果相比，0 像素改变。

![GPU Volume LUT 与关掉 LUT、独立 CPU 参考的对照](volume-lut.png)

## 透明提交顺序

![合成叠层与原包纱衣正反面，左为提交次序，中为排序，右为差图](sorting.png)

| 样本 | 正面改变像素 / 最大通道差 | 背面改变像素 / 最大通道差 |
|---|---:|---:|
| 红、绿、蓝三层半透明三角形 | 5,151 / 61 | 5,253 / 21 |
| `chara/equipment/e6242/model/c0101e6242_top.mdl`，种族 101、变体 1 | 77 / 112 | 365 / 65 |

对照将排序元数据中的深度置为同值，从而保留原提交序；顶点、材质、混合和相机相同。正面合成的近层是红色，旋转 π 后近层是蓝色，测试分别断言重叠区的通道优势。e6242 的差异集中在纱层覆盖处。

基线已经跨实例按三角形排序。本次直接采用提交帧的相机视向，过滤不可见实例和未选 LOD，每个三角形计算一次世界空间中心深度。同深度保持实例、批次和图元顺序，同一批次的连续段合并提交。每段仍使用原材质的 Alpha、Multiply 或折射管线，AVFX 继续走自己的绘制序。排序中心使用绑定姿态，真正相交的几何和大幅蒙皮形变仍有误序可能，因此 catalog 保持 partial。

## ENVB 二层雾与前向散射

![朝向主光与背离主光的两组二层雾和散射消融](weather.png)

原包 `bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb`，引用 0，环境 0，天气 4，游戏时间 17:00。白银乡轨 13 在此时的主密度为 0.5，起雾距离为 20。二层共用主雾颜色与起点，密度以主层的 0.8 倍映射，高度偏移 +10，衰减 5。定向颜色乘其强度后约为线性 RGB (0.0723, 0.0467, 0.0194)，起点 20，指数 1。

同一接收三角形在两种相机方向分别渲染主层、双层及双层加散射。二层改变朝光 7,012、背光 6,903 个像素；再开启散射分别改变 7,021、0 个像素。天气字段进入共用相机 uniform，没有增加材质采样槽。散射使用预览日月轨道的方向、雾段中点高度和幂次前向项。这组实验证明参数进入实际渲染，尚无客户端同机位定量匹配。

## 点光阴影

![点光关闭与开启阴影，右为差图](point-shadow.png)

来自 `vfx/ws/wax_ws_s15/eff/wax_ws_s15c3x.avfx` 的第 30 帧点光只允许角色投影，近平面 0.5，远平面 15。固定同一光源、接收面和投影几何，只切换阴影描述。将投影体分类改为地图后，阴影开启与关闭全图逐像素一致。四个 128 × 128 投影面分块写入深度图，接收侧执行四点比较过滤。

对照图第二行保留修前有条纹的投影体。修复按投影深度每 texel 的斜率补偿四点过滤的深度范围。开启修复后的阴影使 850 个接收像素红通道下降超过 0.008 HDR，变亮像素为 0。阴影差图中，有 152 对横向相邻像素的 HDR 落差超过 0.02。前景投影体内部的 10 × 10 像素与关闭阴影时的差值均小于 0.001 HDR。

## 声明式场景与三时钟

![两个实例的声明式更新、材质步进和武器特效](scene-graph.png)

同一 SceneDocument 加载 `m0153b0004` 原包滚动材质怪物与 `w5004b0008` 变体 4 的常驻特效武器。第二次编译改变武器变换并更新原实例。随后推进 1/120 秒，材质秒表变化，宿主与模拟 tick 都为 0。禁用模拟再推进半秒，宿主为 30、模拟为 0。显式步进 30 tick 后，两者分别为 60、30。最后两帧共享同一时钟状态，只切换武器特效的绘制开关。三轮对照分别改变 3,722、511 和 529 个像素。

## WebGPU 预算

`required_limits` 对高规格显卡也请求 16 个 sampled textures、16 个 samplers。WebAssembly 设备始终使用基线 Dissolve 布局。模型与折射模块的静态审计覆盖存储纹理 ≤ 4、bind groups ≤ 4 和跨阶段变量 ≤ 15。本轨 GPU 对照均在标准预算内运行。仓库已有的独立 Dissolve 原生参考测试需要宿主显式申请扩展预算，此参考变体不用于浏览器。

合入 BG 噪声与环境输入后，标准模型的顶点输出占 14 个跨阶段位置。`fs_main` 和 `fs_refract` 各使用 16 张采样纹理、16 个采样器和 4 个绑定组，分别读取 1 张和 3 张存储纹理。两条路径共用 ENVB 雾函数。局部雾在透明排序后独立判定绘制开关，Volume LUT 在后处理合成阶段读取。Chromium Dawn/Tint 校验 12 个模块，错误与警告均为零。

## 复跑

在仓库根目录进入开发环境。以下命令使用外置缓存并将测试原帧写到指定目录。

```sh
nix develop --command bash -lc '
set -euo pipefail
unset NIX_LDFLAGS NIX_CFLAGS_LINK NIX_CFLAGS_COMPILE
export CARGO_TARGET_DIR=/home/azurice/Files/orca/cargo-targets/wave5-pipeline-sort-fog-tex3d
export TMPDIR=/home/azurice/Files/orca/tmp CARGO_PROFILE_DEV_DEBUG=0
export XIV_ALLOW_GPU_TESTS=1 XIV_GAME_DIR=/home/azurice/LinuxGames/ffxiv/game
export XIV_PIPELINE_IMAGES="$TMPDIR/pipeline-sort-fog-tex3d"
mkdir -p "$XIV_PIPELINE_IMAGES"
cargo test --locked --features gpu-tests --lib pipeline_visual_tests -- --nocapture
cargo test --locked --features gpu-tests --lib retail_volume_all -- --nocapture
cargo test --locked --features gpu-tests --lib retail_point_light_character -- --nocapture
'
```

## Catalog 与回归锚点

| 条目 | 状态与实证 | 本轨测试函数 |
|---|---|---|
| `data.tex_layouts` | supported · visual-verified | `bc_volume_subblock_mips_preserve_slice_boundaries`、`retail_volume_all_texels_and_mips_sample_exactly`、`retail_volume_lut_matches_cpu_lattice_in_compose_pass` |
| `pipe.transparency_sort` | partial · visual-verified | `transformed_transparency_depth_preserves_source_order_on_ties`、`gpu_transparent_layers_reverse_with_view_and_retail_gauze` |
| `pipe.fog` | supported · visual-verified | `fog_interpolates_second_layer_and_directional_keys`、`gpu_shirogane_second_fog_and_sunward_scatter` |
| `pipe.point_shadow` | supported · visual-verified | `retail_point_light_character_shadow_changes_receiver_hdr` 增加边缘与投影体内部断言，移入常规 GPU 回归 |
| `pipe.scene_graph` | supported · visual-verified | `gpu_declarative_two_entity_updates_and_three_clocks` |

## 验收记录

- Native workspace 全 targets 与 wasm32 lib 均通过 `cargo check --locked`。
- `cargo test --locked --workspace` 通过 1,854 项；启用 `gpu-tests` 的默认测试集通过 696 项。本轨原包 GPU 回归随功能开关执行。既有测试中显式标注为 ignored 的用例仍由各自的专项门禁执行。
- Chromium 无头 Dawn/Tint（SwiftShader）编译 12 个 WGSL 模块，0 错误、0 警告。原包像素对照使用独立的 NVIDIA Vulkan 设备。
- 能力树生成和 `--check` 通过，Python 9 项、Node 7 项通过。仓库实际的管线 catalog 文件名是 `06-scene-pipeline.json`。
