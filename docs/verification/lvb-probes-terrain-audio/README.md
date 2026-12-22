# 地图局部光照、地形接缝与 SCD 路由

国服 Win32 原包 `2026.11.25.0000.0000`。GPU 为 NVIDIA GeForce RTX 4070 Ti SUPER，Vulkan 驱动 620.85.02。下图来自渲染器离屏回读，未与游戏客户端逐像素比对。本轮未改 shader、绑定布局、默认场景加载或 Cargo 依赖。地图解析、地形系数和音频均按调用启用。

## 从地图到局部球谐

```rust
let region = RegionWeather::lookup(&source, 641, unix_seconds).await?;
let env = region.environment(&source, None).await?;
let probes = region.local_probes(&source, None).await?;
scene.set_weather(Some(env.sample_at(region.eorzea_seconds, position, &probes)?));
```

已知地图时也可直接构造 `RegionWeather { lvb, weather_id, eorzea_seconds }`。天气切换时按新 owner 重新取探针。移动时只需更新采样点。两次加载均接受相同的可选事件 owner。

- LVB1/SCN1 引用外部 LGB1/LGP1，并可内嵌层组。SharedGroup 实例的 SGB1/SCN1 通过父子矩阵累积到世界坐标。层表和对象表使用各自表首相对偏移。解析器约束长度、路径、访问预算和嵌套深度。
- 两张地图的体积来自 `level/bg.lgb`。类型 13 的 +48 是局部 ENVB 路径指针，+52 是同文件类型 47 的实例 ID，后者 +48 指向 AMB。+56 区分椭球、盒、圆柱。零绑定的声音区不生成光照探针。保留局部 ENVB 引用，当前只混合 AMB 九项球谐。
- 两图全局 ENVB 的 owner 依次为 1、2、3、4、7、15，AMB 的非空槽是 0–5。利姆萨室内 ENVB 另含 owner 5。按全局顺序取槽，回归检查 owner 1 和 7 分别取 0 和 4。此映射仍待更多地图验证。
- 对采样点应用逆变换，按单位体积边界距离平滑衰减，重叠时归一化。预览把 +64 的 Range 按厘米折算为最短半轴的比例，限制到 1%–100%。未还原客户端时间插值、跨层优先级、所有动态事件条件及逐像素采样。SGB 内嵌 EnvSet 由合成用例验证。

固定晴天正午、机位及 e6242 纱衣材质，沿第一个体积局部 X 轴采样权重 0、0.5、1。每张 192 × 192。每相邻两帧均有 36,864 个像素的至少一个 RGB 通道变化，包含球谐背景。图像隔离了跨区光照，未装配整座城市。

|地图与探针数|EnvSet → EnvLocation|中心 XYZ|区外|半权|区内|
|---|---|---|---|---|---|
|641 白银乡 e1h1，4|6922704 → 6922767|158.616, 5.632, 150.039|![白银乡区外](probe-641-outside.png)|![白银乡半权](probe-641-half.png)|![白银乡洞内](probe-641-inside.png)|
|128 利姆萨·罗敏萨下层甲板 s1t1，46|2801225 → 3876627|202, 19.477, 0|![利姆萨区外](probe-128-outside.png)|![利姆萨半权](probe-128-half.png)|![利姆萨室内](probe-128-inside.png)|

两个示例均为形状 2，Range 为 100。白银乡局部半轴为 (10.149, 9.174, 19.132)，绕 Y 轴旋转 −0.66928 弧度。利姆萨半轴为 (9.5, 10, 10)，无旋转。

测试为 `sgb_embedded_envset_and_location_offsets`、`rotated_probe_shape_distances`、`gpu_map_local_probe_transitions`。既有天空与天气证据见[上一轮报告](../bgprop-water-env/README.md)。

## 两块地形的公共边

`bg/ex1/01_roc_r2/fld/r2f1/bgplate/terrain.tera` 的版本为 0x01000003，52 字节头之后有 207 对有符号 i16 坐标，边长 128。0185 位于 (2,3)，0186 位于 (3,3)。遍历两份 MDL 的顶点核对 TEXCOORD5 四个通道依次对应 −X、+Z、+X、−Z，0186 无 +X 权重。

`TerrainGrid::parse(&bytes)?.edges(&[(185, 0), (186, 2)])?` 以已驻留编号和 LOD 为输入，按输入顺序返回实体的 `terrain_plate_edges`。驻留集合或级别变化后重算。仅较粗一侧向较细一侧延伸，每级宽度为边长的 1/128，法向偏置为边长的 1/1024。这里 0186 的 X 首项为 −2。缺邻、同级和对角不扩张。比例是预览选择，尚缺客户端常数核对和全地图流式调度。

![0185 LOD0 与 0186 LOD2，关闭、自动、RGB 绝对差乘八](neighbors1.png)

固定俯仰 0.72、512 × 512、UV0 调试色。左为零系数，中为自动邻接，右为八倍绝对差。图取偏航 0.7。背景计数使用与左上角完全相同的 RGBA，衡量覆盖变化，不能证明所有几何裂缝均消失。

|偏航|变化像素|背景像素（前 → 后）|
|---:|---:|---:|
|0|510|226052 → 226051|
|0.7|564|213877 → 213868|
|−0.7|548|225802 → 225802|
|1.5|585|190126 → 190116|
|−1.5|648|219136 → 219136|

### 整合建议

对 `assembly.vertex_extra` 合并以下字段，保留其余属性。此前[河面与地形验证](../mdl-extra-uv/README.md)仍适用。本分支未修改 02。

```json
{
  "status": "partial",
  "parity": "visual-verified",
  "summary": "河面白浪使用 TEXCOORD2，地形 TEXCOORD5 可按 TERA 网格与驻留 LOD 自动计算四边衔接系数。",
  "gap": "仍需提供驻留板块和 LOD，扩边宽度及法向偏置待客户端核对，尚缺完整大地图流式调度。",
  "details": "原包 r2f1 共 207 块，0185 LOD0 与 0186 LOD2 在 RTX Vulkan 五个视角的背景露出共减少 20 像素。保留河面白浪及地形位移 CPU 对照。",
  "code": ["src/assets/formats/mdl/geometry.rs", "shaders/surface.wesl", "shaders/skinning.wesl", "src/assets/formats/tera.rs", "src/render/model/terrain_river_tests.rs"],
  "tests": ["retail_river_and_terrain_vertex_inputs", "tera_sparse_residency_and_lod_edges", "gpu_terrain_stream_neighbors"],
  "doc": "../verification/lvb-probes-terrain-audio/"
}
```

## SCD 选层与滤波

全量扫描 109,589 个库、184,649 个 Sound、210,734 条 Track，结构错误 0。External 1,168 条，InnerSound 168 条，目标编号与源库不同的指令共 0 条。195 条路由引用特殊波形号 0x4fff。实际嵌套样本 `03f46c4e` 的 Sound 2 延迟 800 ms 后触发库 1363 的 Sound 6。异库解析用三库 PCM16 用例覆盖，含延迟、总线增益、缺库及循环拒绝。

静态只读检查 `ffxiv_dx11.exe` 的 Win32 虚拟地址，未运行客户端。文件 SHA-256 为 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。

- `0x141e87171` 分派 Track，15、59、60 分别到 `0x141e87438`、`0x141e877e1`、`0x141e87837`。59 读取一个整型和三个浮点数，调用虚表 +0x1a8。原包模式 1 有 9 条，2 有 29 条，6 有 2 条。
- `0x141e8f404` 经跳转调用 `0x14099e5d0`，四字 xorshift 状态取低 16 位缩放。`0x141e8fa90` 比较组和累计权重。`0x141e8fb4a` 命中上一轨时查找权重差最大的其他轨。实现按组保留同步层，比较上一组并按首轨排除重复。`Router` 跨触发保留历史，可设置 `selection_state`，未提供时按 Mix 种子预览。单次 `Mix::render` 不保存历史。25,537 个类型 12 中 21,200 个属性为 0x2000，1,455 个为 0x12000。未证实独立去重位，运行期 +0x501 分支来自可选参数，未把 0x10000 强行映射为策略。全局种子、异常权重表与轮播时序仍有差异。
- 预览将模式 1、2、3 映射为低通、高通、带通，参数为相对 Nyquist 截止频率、1/Q 与线性增益。模式 3 仅合成验证，6 返回不支持，可显式旁路。总线增益按 Sound.bus 由调用方设定。客户端字符串含 `FFXIV_BG_LOWPASS_BUSSES 15 14`，未据此猜测自动总线增益。负索引外部列表和完整 DSP 链未还原。

Chromium 159.0.8154.58 的 OfflineAudioContext 使用真实 wasm-bindgen 产物，48 kHz，96,000 帧，左声道。按 1024 帧不重叠矩形窗计算 DFT，取各窗幅值除以 1024 的均方根。[原始数值](chromium.json)

![三个频点的滤波增益，单位 dB](spectrum.svg)

|索引散列 / Sound|滤波参数|RMS（旁路 → 启用）|750 Hz|6 kHz|21 kHz|
|---|---|---|---|---|---|
|045cdc8c / 4|2, 0.8, 4, 1|0.00514279 → 0.00010948|1.72e−5 → 1.47e−7|4.06e−4 → 6.58e−6|6.78e−6 → 2.41e−6|
|b615ff9b / 15|1, 0.9, 1.414, 1|0.02204355 → 0.02204305|1.9471e−3 → 1.9467e−3|2.2018e−4 → 2.2017e−4|2.20e−5 → 1.97e−5|

`0e780446` 的 Sound 4 为 60/40 两组，连续三次 RMS 为 0.03932569、0.03474960、0.03932569。嵌套样本 RMS 为 0.06044145。此前 [HCA 与 Jump](../audio-hca-mix/README.md) 的 Chromium 断言也通过。没有客户端总线波形基准。

测试为 `scd_cross_bank_nested_timing_and_cycles`、`scd_weighted_no_repeat_excludes_entire_layer_group`、`scd_client_selection_replaces_repeat_with_largest_delta`、`biquad_bands_preserve_channel_isolation` 和 `retail_scd_census`。

## 复跑

在仓库根目录执行，浏览器打开临时站点中的 `audio-routing.html` 与 `audio-offline.html`，等待结果替代 running。原包和 WASM 产物只留在临时目录。

```sh
nix develop --command bash -lc '
set -euo pipefail
unset NIX_LDFLAGS NIX_CFLAGS_LINK NIX_CFLAGS_COMPILE
export CARGO_TARGET_DIR=/home/azurice/Files/orca/cargo-targets/wave9-lvb-probes-terrain-audio
export TMPDIR=/home/azurice/Files/orca/tmp CARGO_PROFILE_DEV_DEBUG=0
export XIV_ALLOW_GPU_TESTS=1 XIV_GAME_DIR=/home/azurice/LinuxGames/ffxiv/game
site=$(mktemp -d)
export XIV_PIPELINE_IMAGES="$site" XIV_VERTEX_EVIDENCE_DIR="$site"
cargo test --locked --features gpu-tests --lib -- gpu_map_local_probe_transitions gpu_terrain_stream_neighbors --nocapture
scan=docs/verification/audio-scd-and-tmb/scan.py
python3 "$scan" "$XIV_GAME_DIR" | cargo test --locked --lib retail_scd_census -- --ignored --nocapture
cargo build --locked --target wasm32-unknown-unknown --lib
wasm-bindgen --target web --out-dir "$site" "$CARGO_TARGET_DIR/wasm32-unknown-unknown/debug/icexiv_renderer.wasm"
cp web/{audio-routing.html,audio-offline.html,icexiv-timeline.js} "$site/"
for hash in 045cdc8c b615ff9b 03f46c4e 0e780446 8692efc6 2fb75928 b4cac268; do
  python3 "$scan" "$XIV_GAME_DIR" "$hash" | tail -c +9 > "$site/$hash.scd"
done
python3 -m http.server 18936 --bind 127.0.0.1 --directory "$site"
'
```

## 门禁记录

全部 Rust 命令使用上述 Nix 环境和外置缓存。原生 workspace 全 targets 与 wasm32 lib 的锁定检查通过。workspace 测试 1,916 通过、147 忽略，gpu-tests 795 通过、123 忽略，均零失败。本轮两项 GPU 回归及 #30690 懒建检查实际执行。14 个 WGSL 模块在 Chromium SwiftShader 上零错误、零警告。目录重建及 `build.py --check` 通过，Python 9 项、Node 目录 7 项、Web Audio 2 项通过。原包扫描另行显式执行。
