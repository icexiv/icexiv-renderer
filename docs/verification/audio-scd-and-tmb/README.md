# Win32 SCD、C063 与动作帧状态

国服客户端 `2026.11.25.0000.0000`。对 59 对 SqPack 索引逐包核对 DAT 地址集合，含同名冲突表。按 DAT 位置去重，遍历标准资源并按解压后的 `SEDBSSCF` 和 `TMLB` 签名分类。此方法涵盖声音、音乐、语音、事件等目录，不要求先获得全部文件名。表内十六进制标识为 index2 路径散列。只统计独立资源，不递归搜索其他文件中的内嵌字节。

## 容器和波形

109,589 个容器全部通过解析。共 184,649 个 Sound、210,734 个 Track、224,119 个 Wave 槽。1,631 个容器没有 Wave 表项。支持的编码覆盖 167,372 / 168,105 个非空槽（99.56%），这是编码分布，波形验证采用抽样。

| Wave 编码 | 槽数 | 全部槽占比 | 验证 |
|---|---:|---:|---|
| 12 MS-ADPCM | 163,986 | 73.17% | 单声道与双声道，按块读取预测系数、初值和自适应步长 |
| 0xffffffff Empty | 56,014 | 24.99% | 保留索引，解码明确报空 |
| 6 Ogg Vorbis | 3,386 | 1.51% | v2 头部和 v3 全流 XOR，Symphonia 0.6.1 纯 Rust 解码 |
| 26 HCA | 733 | 0.33% | 保留格式头和压缩数据，未实现解码 |
| 1 PCM16 LE | 0 | 0% | 合成双声道测试，原包无此样本 |

所有容器均为小端 v3，表头偏移 0x30。表头前三个 u16 为三组数量，+6 为库号，+8 和 +12 指向 Track 和 Wave 偏移表，Sound 表紧随 32 字节表头。103,537 个文件的声明长度与实长相等，6,052 个相差 16 至 720 字节，均为 16 的倍数。解析器校验声明长度不超过文件实长，逐项用下一物理地址和文件末尾限制读取。

Sound 先读 16 字节固定字段和属性指定的可变段。类型 4、12、13 每路含 Track / Wave 两个 u16 和两个选择参数，其余实样使用 4 字节路由。Track 暴露首操作码与有界程序字节，所有实样的首操作码均为 0x002f。195 条路由的 Wave 值为 0x4fff，无法定位本库音轨，按缺失引用报错。宿主指定路由，未模拟客户端 Track 程序、随机选择、分层混音、总线效果、音量与空间定位。Wave 的 32 字节头后按子信息长度拆分 MARK、格式描述和压缩数据。未解析布局对象及路由 DSP 的内部语义。

[解码明细](samples.csv) 按编码版本、声道数、循环与否分组，每组取至多两条压缩数据不超过 500,000 字节的非静音轨，另包含两条 C063 实例。33 条输出均为有限值，峰值和均方根均大于零。Vorbis 浮点波形保留超过 1 的瞬时峰值。未对所有轨逐采样与客户端比对。

| index2 / Wave | 来源 | Hz × 声道 | 帧数 | 循环帧区间 | 峰值 | RMS |
|---|---|---:|---:|---|---:|---:|
| 9142a808 / 0 | 070000 技能 | 44092 × 1 | 122624 | 无 | 0.985748 | 0.128142 |
| f205f7a9 / 0 | 070000 技能 | 44151 × 1 | 53248 | 无 | 1.000000 | 0.121670 |
| 275e567d / 15 | MS-ADPCM | 44098 × 1 | 232320 | [22144, 232320) | 0.008240 | 0.001771 |
| 910980f1 / 0 | 0c0100 音乐 | 44100 × 2 | 352800 | [0, 352800) | 1.001570 | 0.166623 |
| cddb84c3 / 0 | 0c0000 音乐 | 44100 × 6 | 533824 | [0, 533824) | 0.984097 | 0.064513 |

`Wave::decode` 返回 `DecodedAudio`，保留实际采样率和声道数，`samples_f32` 交错存储。MS-ADPCM 读取帧号，Vorbis 外层字段是压缩偏移，循环帧取流内 LoopStart / LoopEnd 注释。原始末帧加一后统一为半开区间，超界即报错。PCM16 的循环语义沿用合成样例的帧约定。解码采用整轨内存缓冲，不含流式 BGM 后端。

## C063 与脚本命令

24,344 份独立 TMLB。紧凑记录中 C063 共 17,375 条，启用全部条件轨并沿 TMAL → TMAC → TMTR 遍历得到 17,174 个可达事件。没有从孤立记录补发。可达路径中 sound/vfx 17,084 条，sound/battle 80 条，sound/_debug 8 条，sound/event 和 sound/zingle 各一条。去重后 15,360 个路径散列有 15,351 个匹配本次 SCD 集合，9 个未匹配。匹配路径不保证存在可播放的本地 Wave。C063 负载长 24 字节，+0 ID、+2 有符号起始帧、+4 时长原值（实样均为 1）、+12 相对路径指针、+16 Sound 索引（实样均为 0）、+20 位置、+21 绑定、+22 保留字。非零索引用合成测试。事件帧按外层起点、演员起点、演员 ability_delay、轨道起点和命令起点求和。这是预览调度约定，未证明客户端所有延迟分支。

原生宿主通过 `Script::parse(tmb, origin, enabled_tracks)` 解析单个紧凑 TMLB，再调用 `ActionPlayer::set_script`。每次 `advance_to` 后通过 `visit_sounds` 取出跨过的所有事件，调用 `event.decode(scd_bytes, route)` 并交给宿主音频设备。重复访问不重发，reset 后重新计时，end_commands 后不再派发。条件轨、嵌套 C002 的起点和循环重入由宿主控制。

| TMLB | 演员 / 轨道 / 命令 | 触发帧 | 解析结果 |
|---|---|---:|---|
| d1686539 | 2 / 4 / 7 | 2 | `sound/vfx/monster3/se_vfx_monster_quadrupedmachine_expdebuffpbae_c.scd` → 9142a808 |
| 314f50ba | 2 / 3 / 6 | 6 | `sound/vfx/monster3/se_vfx_monster_liquidliquid_ae_t.scd` → f205f7a9，C006 值 100 |
| 2606ce16 | 2 / 3 / 6 | 19 | 966a03be 仅一个空 Sound，无 Track 和 Wave，解码报路由缺失 |

三例均核对小写路径 CRC、触发前一帧无事件、目标帧一次事件、同帧再访问不重复。Chromium 159.0.8154.58 使用实际 wasm-bindgen 产物在 48 kHz 单声道 OfflineAudioContext 中回读首例。输入缓冲为 44,092 Hz、122,624 帧，按 2/30 秒启动，前 3,200 帧峰值 0，之后峰值 0.984211。同一 WASM 实例还解码了 910980f1 的双声道 Vorbis，循环区间 [0, 352800)，左声道峰值 1.001570，与原生结果一致。未测试物理扬声器。

```js
const [event] = JSON.parse(tmbSounds(tmbBytes, new Uint16Array()));
const audio = decodeScd(scdBytes, event.soundIndex, 0);
const source = playScd(context, audio, epoch + event.frame / 30);
```

`playScd` 来自 `web/icexiv-timeline.js`，消费并释放 WASM 结果，分声道填入 AudioBuffer，将循环帧换算为秒并返回可停止的 AudioBufferSourceNode。示例假设已按事件路径预取 SCD，宿主负责音频上下文、预加载、停止和重新调度。

`script_frame` 输出演员 RGBA 和原始 C006 标量。C006 共 3,525 条，16 字节负载 +12 始终为整数 100，无法据此确定材质槽或缩放含义。C068 共 4 条，+12 / +20 为两个相对指针，各跟长度 4。e454d76c 演员 3 第 24 帧红分量由 1 到 0.685 插值得 0.8425。7fcc5600 的两条 C068 所属轨道未被演员引用，第 50 帧保持默认值。C093 共 992 条，读取两组 RGBA，C094 共 5,433 条，按槽掩码采样透明度。

`visualCommands` 支持宿主编写的 `material`（slot、parameter、起止 vec4）、`actorScale`（起止 vec3）、`camera`（起止 CameraState）。`director_frame(seconds)` 在现有 C002 作用域和循环时钟上插值，支持倒拖与终止。测试在 2 至 6 帧窗口中点得到材质向量 [0.5, 1, 0.5, 0.5]、缩放 [1.5, 2, 2.5]、镜头平移 [1, 2]。这些是宿主渲染钩子，未确认专用原包镜头或缩放指令，未自动写入渲染管线。

## 复现

在仓库根目录通过 Nix 开发环境执行。扫描数据从管道直接送入测试，避免在工作树中存放原包。

```bash
nix develop --command bash -lc '
set -euo pipefail
unset NIX_LDFLAGS NIX_CFLAGS_LINK NIX_CFLAGS_COMPILE
export CARGO_TARGET_DIR=/home/azurice/Files/orca/cargo-targets/wave7-audio-scd-and-tmb
export TMPDIR=/home/azurice/Files/orca/tmp
export CARGO_PROFILE_DEV_DEBUG=0
export XIV_ALLOW_GPU_TESTS=1
export XIV_GAME_DIR=/home/azurice/LinuxGames/ffxiv/game
scan=docs/verification/audio-scd-and-tmb/scan.py
python3 "$scan" "$XIV_GAME_DIR" | cargo test --locked --lib retail_scd_census -- --ignored --nocapture
python3 "$scan" "$XIV_GAME_DIR" 2606ce16 966a03be 314f50ba f205f7a9 d1686539 9142a808 7fcc5600 e454d76c 910980f1 275e567d |
  cargo test --locked --lib retail_c063_to_wave -- --ignored --nocapture
node --test web/audio.test.mjs
'
```

## 构建与测试环境

Symphonia 仅启用 ogg 和 vorbis，依赖由本机缓存离线解析并写入 Cargo.lock。Nix 开发环境中对原生工作区、wasm32-unknown-unknown 库均使用锁文件检查，另用 wasm-bindgen 0.2.129 生成 Chromium 测试产物。离线 `nix flake check --no-build` 只核实当前系统的 derivation 求值，不代表执行了所有 Nix 构建。

本机正在运行的 NVIDIA 内核模块版本为 620.73.04，系统默认用户态版本为 620.85.02。首次 GPU 测试因 Vulkan 找不到适配器失败。复验仅在进程内将 `VK_DRIVER_FILES` 指向 Nix store 中 620.73.04 的 `share/vulkan/icd.d/nvidia_icd.json`，并将同版本 lib 目录置于 `LD_LIBRARY_PATH` 首位。保留 `XIV_ALLOW_GPU_TESTS=1`。

工作区测试 1,881 通过、144 忽略，gpu-tests 744 通过、120 忽略，均无失败。另运行上述两项原包审计，均通过。12 个 WGSL 模块无错误或警告。能力目录重建和校验通过，Python 9 项、目录树 7 项、Web Audio 桥接 1 项通过。

## 整合阶段建议

保留 `04-animation-timeline.json` 的 id 与 name，建议将 `anim.tmb_audio_combat` 其余字段替换为下列内容。本轨未改该目录项。

```json
{
  "status": "partial",
  "parity": "runtime-only",
  "summary": "C063 按帧输出音效事件并可定位 SCD 解码，C068/C093/C094 输出颜色和可见性，宿主可编排材质、缩放和镜头。",
  "gap": "未实现 C011 战斗判定、客户端空间混音或专用镜头与缩放指令映射。C006 仅保留原值，尚未证实材质语义。",
  "details": "沿紧凑 TMLB 的演员和轨道链接调度，支持条件轨显式选择、跨帧补发和重置。script_frame 输出演员 RGBA 与 C006 原值，director_frame 采样宿主提供的材质向量、角色缩放和 CameraState。",
  "verification": ["源码核对", "单元测试", "CPU 装配"],
  "coverage": "国服独立 TMLB 中 C063 17,375 条，启用全部条件轨后可达事件 17,174 个。两条技能在第 2 和第 6 帧解出非静音波形。C006 3,525 条均为 100，C068 共 4 条。",
  "code": ["src/assets/formats/tmb.rs", "src/scene/timeline.rs", "src/scene/timeline/script.rs", "src/scene/timeline/visual.rs", "src/audio/mod.rs"],
  "tests": ["c063_reads_linked_delay_route_and_binding", "c063_dispatch_crosses_frames_once_and_resets", "retail_c063_to_wave_and_actor_parameters", "director_samples_material_camera_scale_and_rewind"],
  "doc": "../verification/audio-scd-and-tmb/"
}
```
