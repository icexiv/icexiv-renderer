# 白银乡天气与蒙皮纱衣的 GPU 对照

## AMB 全量扫描

国服 Windows 原包版本为 `2026.11.25.0000.0000`。扫描对照 59 对 index/index2 的物理位置集合，含同哈希冲突记录。1,803,008 个不同 DAT 位置中，1,206,183 个是至少 4 字节的标准资源。检查解压后文件头的 `AMB\0`，对命中的资源完整解压并核对声明长度。扫描不依赖文件名猜测或第三方路径字典。[全部 2,385 个资源的 DAT、偏移、路径哈希和头信息](amb-inventory.csv)

| 公共头（小端，tag 0） | 文件数 | 目录与记录 | 回读 |
|---|---:|---|---|
| v1 variant 0，本地探针 | 2,384 | 9 项方向可见性、32 个天气槽计数；8,796 个非空槽，共 42,596 个带显式 ET 秒数的 RGB × 9 系数记录 | 逐文件校验记录长度、浮点值与时间顺序，可跨午夜按真实键间隔插值 |
| v1 variant 1，全局 skylight | 1 | 592 个天空组目录项，记录池有 7,424 个等间隔相位 | 遍历每组全部相位；多个组可复用记录池 |

基础包 676 个，ex1 至 ex5 分别为 297、310、292、349、461 个。此安装中只发现版本 1。未知版本和未知变体返回错误。本地探针槽与全局天空组 ID 各自有独立的含义。全局天空采样使用地图 ENVB footer 指向的天空组；本地探针解析保留可见性和天气槽，尚未根据世界坐标自动混合相邻探针。

## 区域、天气与昼夜

`RegionWeather::lookup` 读取 TerritoryType 的 BG 与 WeatherRate 引用，并按每 1,400 个现实秒一个窗口计算普通区域天气。白银乡 TerritoryType 641 对应 WeatherRate 82，概率项依次为雨 10%、薄雾 10%、阴云 20%、晴朗 40%、碧空 20%。测试覆盖 Unix 秒 1399 → 1400、2800 与 4200 的边界。事件或副本中由服务器强制指定的天气可通过显式 owner ID 载入。[天气时钟算法](https://xiv.dev/game-internals/world/weather)

原包布局为 `bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb` 引用 0、环境 0。表位于 `bgcommon/env/global/ffxiv_genv/genv_est_e1/genv_e1_hou/genv_e1h1.envb`；天气 owner 1 与 4 分别引用 `bgcommon/nature/sky/ambient/skylight.amb` 的组 51 与 56。

`WorldEnvironment::transition` 在同一 ET 时刻采样两条天气，再插值线性日月光色、环境光、九项 SH、调色、云星强度和两层雾与定向散射。缺失雾层按零密度淡入淡出。`Scene::play_weather` 按场景播放时间自动推进 ET（4,200 现实秒/日），支持暂停与重置。场景主光、雾的前向散射和 Type1 光柱共用所选主光方向和光色。

```rust
let region = RegionWeather::lookup(&source, 641, unix_seconds).await?;
let env = WorldEnvironment::from_lvb_async(&source, &region.lvb, 0, 0, region.weather_id).await?;
scene.play_weather(std::sync::Arc::new(env), region.eorzea_seconds)?;
```

轨道的时角取自 ET 在 ENVB 区段周期内的相位。预览将 LVB 的 SCN1 general +0x10 有符号环境参数解释为轨道倾角（白银乡为 30°），主光在太阳落到地平线以下时切换到相对方向的月亮。公开的原始 ENVB 轨 0 提供日月色和强度，未确证地图独立经度、月相或另一套 ENVB 天体轨道字段。单独解析 ENVB、没有 LVB 时，倾角默认 30°。这里的几何与客户端的精确天文历仍有差距。

天空背景按 ENVB 轨 2 的云层强度、轨 12 的星层强度，加上随时间移动的程序化云与旋转星场。三个参数复用已有相机 SH 向量的空闲 w 分量。低频 SH 仍用于物体漫反射与镜面环境，原版云纹理、星图与高频预滤波反射有待对应。

![白银乡午夜、黎明、正午、黄昏，左至右为碧空、50% 过渡和薄雾](weather.png)

192 × 192、sRGB、固定机位，在 RTX 4070 Ti SUPER 的 Vulkan 适配器上比较任一 RGB 通道至少改变一个量化级的像素。固定姿态的 e6242 纱衣同时接收环境光和主光。每帧共 36,864 像素。

| ET | 碧空 → 50% | 50% → 薄雾 | 与前一时刻碧空帧相比 |
|---|---:|---:|---:|
| 00:00 | 36,312 | 13,000 | — |
| 06:00 | 36,864 | 36,864 | 36,864 |
| 12:00 | 36,864 | 36,864 | 36,864 |
| 18:00 | 36,864 | 36,864 | 36,864 |

午夜碧空下只关闭星场有 1,080 个像素变化，只关闭云层有 17,060 个像素变化。这两组对照固定光照、时间、球谐和材质输入。

![午夜星空与云层的独立关闭对照及六倍绝对差](clouds-stars.png)

## 透明排序

原包纱衣为 e6242（c0101、身体槽、变体 1、`charactertransparency.shpk`），骨架为 `chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb`。控制姿势对全部关节施加 2.9 弧度转身，对名字含 ude 或 hiji 的手臂关节再施加 0.75 弧度摆动。这是为暴露深度反转而构造的调色板动作。

每个透明三角形在装载时按实际使用的关节累计三顶点的位置和归一化权重（最多八个影响槽）。排序时用当前帧上传的同一组关节矩阵计算中心，再施加实例世界变换、投影到视向。等深顺序、跨实例队列与连续绘制段合并沿用原实现。静态实例直接读取绑定中心。

对照只改排序中心，三次绘制使用相同的姿势、材质、视角和 GPU 顶点蒙皮。参考值由另一条 CPU 路径逐个变换三个原始顶点后取平均。旧绑定中心有 2,022 个像素偏离参考（5.49%），动态中心与参考相差 0 像素。真正相交的面在不同像素的前后关系可能不同，仍需拆分几何或逐像素 OIT。

![绑定姿态、动态蒙皮和逐顶点参考；下排是差异与局部放大](skinned-sort.png)

## 验证边界

`refraction_shaders_stay_within_webgpu_resource_and_interstage_limits` 核对默认 WebGPU 模型模块；编译产物有 16 个 sampled textures、16 个 samplers、4 个 storage textures、4 个 bind groups，主顶点输出 14 个 inter-stage locations。Chromium Dawn/Tint 在 SwiftShader 上编译 12 个 WGSL 模块，0 错误、0 警告。像素比较使用独立的 RTX Vulkan 路径。图像验证渲染器内部的天气与排序差异；尚无同场景游戏客户端逐像素基准。

Native workspace 全 targets、wasm32 lib 两项编译门禁均通过。workspace 测试合计 1,865 通过、137 个既有显式忽略，启用 gpu-tests 的测试合计 721 通过、112 个显式忽略，两次均为 0 失败。新加的原包回读和 GPU 回归均已实际执行。目录重建与一致性检查通过，Python 9 项、Node 7 项通过。

## 整合阶段的格式目录文案

`data.scene_env` 可维持 `partial / visual-verified`，建议将以下三项分别写入 summary、gap 和 details。

- **summary**　SGB 家具与 LVB 环境引用可载入，TerritoryType 和 WeatherRate 可选择普通区域天气；ENVB、全局天空 AMB 与本地探针 AMB 均有结构化读取。
- **gap**　尚缺按世界坐标混合局部探针和特殊事件强制天气，国服本次安装只发现 AMB v1，其他版本未验证。
- **details**　59 对索引覆盖 2,385 个 AMB，含 2,384 个显式时间探针与 1 个等间隔天空库；ENVB 周期采样主光、云星、调色和双层雾，可按权重混合两个天气。

对应代码为 `src/scene/world_environment/{ambient,region}.rs`、`src/scene/world_environment.rs`。测试锚点为 `retail_ambient_inventory_decodes_every_phase`、`probe_samples_explicit_keys_across_midnight_and_checks_lengths`、`weather_transition_fades_absent_fog_without_moving_the_layer` 和 `gpu_shirogane_weather_transition_and_celestial_sky`。透明排序的独立锚点为 `gpu_posed_gauze_depth_matches_deformed_vertex_reference`。

## 复跑

在仓库根目录执行下列命令。全量清单只保存位置与元数据；测试直接回读本机原包。

```sh
nix develop --command bash -lc '
set -euo pipefail
unset NIX_LDFLAGS NIX_CFLAGS_LINK NIX_CFLAGS_COMPILE
export CARGO_TARGET_DIR=/home/azurice/Files/orca/cargo-targets/wave6-world-env-and-skinned-sort
export TMPDIR=/home/azurice/Files/orca/tmp CARGO_PROFILE_DEV_DEBUG=0
export XIV_ALLOW_GPU_TESTS=1 XIV_GAME_DIR=/home/azurice/LinuxGames/ffxiv/game
export XIV_PIPELINE_IMAGES="$TMPDIR/world-env-and-skinned-sort"
mkdir -p "$XIV_PIPELINE_IMAGES"
python3 tools/scan_ambient.py "$XIV_GAME_DIR" --inventory "$TMPDIR/amb-inventory.csv" > "$TMPDIR/amb-scan.json"
cmp "$TMPDIR/amb-inventory.csv" docs/verification/world-env-and-skinned-sort/amb-inventory.csv
cargo test --locked --features gpu-tests retail_ambient_inventory_decodes_every_phase
cargo test --locked --features gpu-tests gpu_shirogane_weather_transition_and_celestial_sky -- --nocapture
cargo test --locked --features gpu-tests gpu_posed_gauze_depth_matches_deformed_vertex_reference -- --nocapture
'
```
