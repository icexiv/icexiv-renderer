# BG 远景噪声、光柱、垂直雾与风动

国服 Win32 SqPack `2026.11.25.0000.0000`。本轮确认了 BG 噪声键的三种选层方式、匿名常量的两个深度区间，以及三项环境输入的着色器读点。四项均有原包 GPU 对照。客户端噪声表、环境散射缓冲和实例数据的实时来源仍有缺口，能力树保留四项 partial。[逐包 SHA-256、DXBC 偏移和长度](programs.json) · [测量数据](measurements.json)

## BG 远景去重复采样

保持场景、材质的其他键和视图选择相同，对照各节点的共同 pass。下表为 `bg.shpk` 的 `0x03ac862e`。在一个具有两层颜色输入的节点组，四种选择的 VS 都是 7，另一个 pass 都是 VS4/PS0。三种非默认选择各有 2,304 个共同 pass 与默认选择不同。切换键时，本轮对照的 VS 索引均相同。

| 材质键 0x36f72d5f 的值 | 双层示例 PS | 同时采样法线的示例 PS | 作用层 |
|---|---:|---:|---|
| 0x88a3965a（默认） | 5 | — | 关闭 |
| 0x1e314009 | 23 | 3756 | 0 |
| 0x6936709f | 39 | 3770 | 1 |
| 0x9807bac4 | 51 | 3842 | 0 与 1 |

单层 `GetSingleValues` 的一个匹配节点从 VS5/PS3 切到 VS5/PS21，三个非默认值都走第一层。全包 3,850 个 PS 中有 2,688 个引用 `cNoiseTables0`，也有 2,688 个读取材质字节 112 的寄存器。全部 56 个 VS 均没有这两个读点。

- **坐标与噪声。** 对每个选中的层，取 UV 乘该层的 NormalUVScale。设整数格点为 `(x,y)`，格点值为 `T[T[(x + T[y & 255].x) & 255].x].y`。X 是整数索引，Y 是浮点值。在四角间以 `h(t)=t²(3−2t)` 分别对 U/V 的小数部分插值。令结果乘 8 得到 `k`。
- **纹理与权重。** 在 `0.5 * uv + sin((3,7) * i)` 采两次，`i` 分别为 `floor(k)` 与其后一整数。两次都用原始缩放 UV 的粗导数。底色 A、B 的插值权重为 `smoothstep(0.2, 0.8, fract(k) − 0.1 * sum(A.rgb − B.rgb))`。PS23 仅需 RGB，PS3756 将同一权重用于 RGBA。法线从两次采样的 RG 中减去 0.5，Z 取 `sqrt(max(0.25−dot(xy,xy),1e-6))`，XY 乘材质法线强度后归一化。用两条法线的 XYZ 差代入同一权重公式，再将混合的法线归一化。镜面贴图沿用原采样。
- **匿名常量。** `0xb8acce58` 位于 `g_MaterialParameter` 字节 112–127。XY 是第一层的起止深度，ZW 是第二层的起止深度，默认均为 50–100。VS7 将变换后的坐标送入 `m_ProjectionMatrix` 并把深度传给 PS。令 `d` 为主视图正向深度，`t=saturate((d−start)/(end−start))`。用 `h(t)` 将常规采样混到噪声采样。两端顺序保留；对相同端点，预览在 `d > start` 时选远层，避开原始除零点。原包岩石样本的第一层区间为 50–300。
- **输入边界。** RDEF 声明的 `cNoiseTables0` 长 4,096 字节，默认数据指针为零。渲染上下文允许通过 `set_bg_noise_table` 提供 256 对索引与数值。只上传原 PS 消费的两个分量。归档帧使用确定性预览表，不能据此宣称客户端具有相同的随机图块分布。

另四包均声明相同的 16 字节匿名区间，但未声明该材质键。按程序的材质资源槽逐一反汇编，bgprop（70 VS、138 PS）、bgcolorchange（9、12）、bgcrestchange（9、12）、bguvscroll（22、202）没有读该向量的指令。五包共有的其他匿名候选包含 `093084ad`（默认 1）、`12f6ab51`（3）与 `d67f62c8`（1）。后两项有 bgprop 动态波纹 VS 的寄存器读点，例如 VS14，本轮未给其赋予正式名称。既有 `f769298e` 属于 Detail 着色。

## 环境输入

| 包与程序 | 汇编读点、实现与边界 |
|---|---|
| lightshaft VS1/PS0 | Type1 值为 `0xc6017195`。VS1 用 COLOR0.r 将位置减去局部射线 R 的相应比例，再沿太阳射线加回 `COLOR0.r × length(R × instanceScale)`。局部法线按 R 到太阳射线的最短弧旋转。视角权重为 `mix(dot(n,view)²,1,angleClip)`，另乘 `saturate(dot(normalize(instanceRotation × R),sunRay))²`、顶点 alpha 与 `saturate(distance × nearClip − 1)`。主光颜色来自现有天气 key，太阳射线与指向光源的向量反向。PS0 将两张纹理的 RGB 与插值颜色相乘，输出 alpha 0，固定管线加色。客户端还使用公共亮度 `m_Misc2.x` 和实例色，预览分别使用主光强度与模型调制，尚缺同时刻 HDR 标定。 |
| verticalfog VS4/PS5 | 默认 VS0/PS0 主层颜色及 VS1/PS1 深度双遍保留。附加层使用原包 `g_Sampler` 的线性噪声图。VS4 沿相机至雾面的投影产生两套 XZ 坐标，以材质层深度和 `1±spread` 确定两端。两端按 `round(2×scroll)` 滚动，中点按 `round(scroll)` 滚动。PS5 首次读取中点 B，按 B 在两端 UV 和高度阈值间插值；第二次采 RG，按 B 从 G 混到 R。设辅助贡献为 e，主层为 a，最终 alpha 为 `a × (1−e) + e`。RGB 混色使用 PS5 的 `a × (1−e) / max(a+e,0.001)`。渲染选项提供近远色、双层强度，实例增益为零会跳过两遍。场景天气复用已接入的主高度雾；客户端另有天空采样、雾 LUT、双指数高度散射，当前无法还原全部天气。 |
| bg VS11 / bgprop VS7 | 场景键 `ApplyWavingAnim(105c6a52)` 默认 `7e47a68d`，开启值 `f801b859`。ISGN 的输入为 COLOR1.xyz。RDEF 的 `g_WavingParam` 依次为 WindVector、UpVector、WavingParam。实例缓冲的 48、52、56 字节依次为 SkyVisibility、WavingAnimTime、WavingAnimNoize。偏移为 `visibility × (wind × ampX × R × sin(2πG + phase) + up × ampY × B × noize × 0.05)`。预览把两组方向和幅度分别合并为两个向量；相位为场景材质时钟乘角速度，加上实例相位。三个实例输入可用 `set_bg_waving` 设置。默认零风；COLOR1 缺失时跳过。角色原有的红通道平方、绿通道五次方属于另一套程序。自动天气风场和 bgprop 的动态波纹纹理仍需外部输入。 |

## 原包样本与机位

BG 对照保留命中指定键的原始材质槽及其网格，各帧使用相同索引、贴图、材质和模型位置。修前基线从 `35f1df3531493cc1ccea9d2ef8d459610ae97a10` 导出并独立编译，按同一 MTRL 路径筛选网格。修后将选层设为零得到的三张控制帧与各自历史基线逐像素一致。

| 样本 | MDL | MTRL |
|---|---|---|
| 主层岩石、偏离默认区间 | `bg/ex1/03_abr_a2/fld/a2f1/bgparts/a2f1_t2_iwa04.mdl` | 同区域 `material/a2f1_t1_rcgr2d.mtrl` |
| 副层地形 | `bg/ffxiv/cos_c1/hou/c1w3/bgparts/c1w3_t0_lnd01.mdl` | 同区域 `material/c1w3_t0_rck03i.mtrl` |
| 双层树木 | `bg/ffxiv/fst_f1/fld/f1f1/bgparts/f1f1_b2_tree1.mdl` | 同区域 `material/f1f1_t1_trea1_h.mtrl`、`material/f1f1_t1_trea2a.mtrl` |
| 房屋 Type1 光束 | `bgcommon/hou/common/lightshaft/bgparts/com_lightshaft_00.mdl` | 同目录树 `material/com_lightshaft_0a.mtrl`，R=(0,0,4) |
| 局部雾板 | `bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl` | 同区域 `material/_r2d1_u1_vfog1a.mtrl`，噪声 `bgcommon/nature/verticalfog/texture/_n_verticalfog_000.tex` |
| 风动树木 | `bg/ffxiv/fst_f1/cnt/f1c7/bgparts/f1c7_p1_tree1.mdl` | 同区域 `material/f1c7_p1_tree1a.mtrl`、`material/_f1c7_p1_leaf1a.mtrl` |

384×384、yaw 0.4、pitch 0.65，RTX 4070 Ti SUPER / Vulkan。BG 的 zoom 为 12，使材质进入远景渐变区；环境样本为 3。光柱实验固定背景、材质与相机，从指向光源的 (0,0,−1) 转到 (−0.6,0,−0.8)，再仅将白光改为 (0.95,0.22,0.12)。雾层强度为 (0.35,0.8)，近远色分别为 (0.6,0.8,1)、(1,0.6,0.4)，比较 0 与 20 秒。风向量为 (1,0,0.3)，角速度 2 rad/s，比较 0 与 1 秒。单参实验检验方向、颜色及时间响应；本轮没有游戏客户端 HDR 截帧。

每张对照从左到右为控制帧、实验帧、放大 4 倍的 RGB 绝对差。任一 RGBA 通道不同即计一个变化像素，max/mean 是全帧全部 RGBA8 通道的绝对差，量程 0–255。

| 对照图 | 原始 RGBA 帧 | 变化像素 | 最大差 | 平均差 |
|---|---|---:|---:|---:|
| [主层，基线 → 当前](bg-primary.png) | [控制](frames/bg-1-baseline.png) · [实验](frames/bg-1-on.png) | 642 | 17 | 0.013045 |
| [副层，基线 → 当前](bg-secondary.png) | [控制](frames/bg-2-baseline.png) · [实验](frames/bg-2-on.png) | 226 | 78 | 0.014842 |
| [双层，基线 → 当前](bg-both.png) | [控制](frames/bg-3-baseline.png) · [实验](frames/bg-3-on.png) | 1,145 | 54 | 0.048082 |
| [岩石，默认区间 → 原材质区间](bg-range.png) | [控制](frames/bg-1-default-range.png) · [实验](frames/bg-1-on.png) | 646 | 58 | 0.046936 |
| [光柱方向](shaft-direction.png) | [控制](frames/shaft-aligned.png) · [实验](frames/shaft-tilted.png) | 34,067 | 67 | 1.211202 |
| [光柱颜色](shaft-color.png) | [控制](frames/shaft-tilted.png) · [实验](frames/shaft-warm.png) | 20,633 | 39 | 0.605003 |
| [雾层时间](fog-time.png) | [控制](frames/fog-t0.png) · [实验](frames/fog-t20.png) | 21,209 | 12 | 0.271069 |
| [关闭 → 启用雾层](fog-gate.png) | [控制](frames/fog-off.png) · [实验](frames/fog-t0.png) | 22,886 | 162 | 15.005395 |
| [树木风相位](wind-phase.png) | [控制](frames/wind-t0.png) · [实验](frames/wind-t1.png) | 2,334 | 86 | 0.180433 |
| [家具近景，基线 → 当前](furniture.png) | [控制](frames/furniture-baseline.png) · [实验](frames/furniture-current.png) | 0 | 0 | 0.000000 |

另用完整室内家具 `bgcommon/hou/indoor/general/1631/bgparts/fun_b0_m1631.mdl` 验证近景。其 `material/fun_b0_m1631_0b.mtrl` 命中副层选择，区间为 (50,100,50,100)。该组使用 material_probe 默认机位（512×512，yaw 0.55、pitch 0.18、zoom 2.7）。0098 雾板的时间对照中，21,209 个变化像素全部落在单独启用雾层会改变的区域内。

## 复验与能力树

四项记录的 parity 均为 `visual-verified`。BG 从 `investigate/runtime-only` 调整为 `partial/visual-verified`，其余三项保持 `partial/visual-verified`。每项的已通过契约、开放问题和对应测试均列在材料着色器 catalog。

通过 Nix 开发环境执行 Rust 检查，使用外置 `CARGO_TARGET_DIR` 和 `TMPDIR`，关闭 dev debug info。GPU 测试设 `XIV_ALLOW_GPU_TESTS=1` 和 `XIV_GAME_DIR`，可以用 `XIV_BG_OUTPUT` 指定原帧输出目录。新增 CPU 测试为 `bg_noise_selectors_and_default_ranges_match_package`。新增 GPU 测试为 `retail_bg_noise_layers_and_ranges`、`retail_lightshaft_type1_sun_direction_and_color`、`retail_vertical_fog_layer_changes_with_time` 和 `retail_bg_waving_changes_with_phase`。

| 门禁 | 结果 |
|---|---|
| `cargo check --locked --workspace --all-targets`、`cargo check --locked --target wasm32-unknown-unknown --lib` | 通过 |
| `cargo test --locked --workspace` | 1,852 通过，131 ignored，0 失败 |
| `cargo test --locked --features gpu-tests` | 692 通过，111 ignored，0 失败；新增四个 GPU 测试均已执行 |
| `node scripts/check-webgpu-wgsl.mjs --deny-warnings` | Chromium Dawn/Tint（SwiftShader），12 个模块，0 错误、0 警告 |
| 资源上限 | 原有 Naga 模型绑定和 inter-stage 检查通过；雾通道复用材质 mask 纹理和采样器 |
| `python3 tools/capabilities/build.py --check`、能力树 Python / Node 测试 | 生成数据一致，Python 9/9，Node 7/7 |

复查原始 DXBC 时，可用 programs.json 中以字节计的 offset 和 length 从对应解包 SHPK 截取，校验 SHA-256 后执行 `vkd3d-compiler -x dxbc-tpf -b d3d-asm --formatting=+signatures`。本文列出的程序序号分别从 VS 和 PS 表的第 0 项开始。
