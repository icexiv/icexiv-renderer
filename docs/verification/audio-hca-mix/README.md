# 国服 SCD 解码、分层混音与空间音频

国服 Win32 客户端 `2026.11.25.0000.0000`。沿用[上一轮的 SqPack 扫描方式](../audio-scd-and-tmb/README.md)，按物理位置去重，用 index2 散列和 Wave 槽号标识样本。原生和 WASM 共享纯 Rust 解码器和离线混音器，未新增 Cargo 依赖。原包、音频片段和 WASM 构建产物不入库。

## 全部非空槽

`retail_all_nonempty_waves` 用 6 个线程按容器解码，180.71 秒完成。224,119 个槽中跳过 56,014 个空槽。所有非空槽都返回非空且逐样本有限的交错 PCM。统计全零时检查每个声道的每个样本，未设响度阈值。全量输出检查不证明每个样本与客户端一致。

| 编码 | 通过 / 非空槽 | 全零输出 | 错误 |
|---|---:|---:|---:|
| MS-ADPCM | 163,986 / 163,986 | 504 | 0 |
| Vorbis | 3,386 / 3,386 | 0 | 0 |
| HCA | 733 / 733 | 1 | 0 |
| 合计 | 168,105 / 168,105 | 505 | 0 |

## HCA 全量结果

[逐轨审计表](hca.csv) 共 341 个容器、733 轨、218,944 个压缩帧。733 轨全部通过头和压缩帧 CRC，裁掉编码延迟与末尾填充后共 223,606,573 个 PCM 帧，逐样本检查无 NaN 或 Inf。732 轨有非零输出。唯一静音是 `76a12e26 / 0`，11 帧去除 SCD 掩码后，同步字和 CRC 之间的字节全部为零，输出 11,025 帧静音。审计测试要求此槽保持源静音，任何其他槽静音都会失败。

| 字段 | 数量 |
|---|---|
| 版本、块 | 733 轨均为 0x0200，均有 fmt、comp、ciph、pad，其中 20 轨还有 loop |
| ciph | 733 轨均为 0。类型 1 和 56 只做合成回归 |
| 声道 | 单声道 550，双声道 182，六声道 1 |
| 采样率 | 44,100 Hz 共 653，48,000 Hz 共 80 |
| 帧长（字节） | 170 × 10，341 × 540，512 × 1，682 × 181，2,048 × 1 |
| 非静音 RMS 最小 / 中位 / 最大 | 0.00337993 / 0.10498949 / 0.34293517 |
| 非静音峰值最小 / 中位 / 最大 | 0.03669837 / 0.98583833 / 1.24396598 |

![9ecb1ff3 第 0 轨，按时间窗绘制最小和最大样本](waveform.svg)

图中音轨为 44,100 Hz 单声道，55,860 帧，峰值 0.97385490，RMS 0.06554592。六声道 `c109ed81 / 0` 为 11,936,267 帧，峰值 1.05853736，RMS 0.11449684。双声道 `2a674395 / 0` 的循环区间为 [1294040, 13725158)。保留浮点过峰，输出设备可自行限幅。

SCD v2 的 HCA 头位于格式段 +24。数据段沿用 SCD 的 256 字节表，初始下标为头长加压缩长度低 6 位，每字节再异或长度低 7 位。HCA 的 ciph 另行处理。先验原始 HCA CRC，再解密频谱，读取尺度因子、ATH 分辨率和变长前缀码，经逆量化、高频重建、IMDCT 与重叠相加得到 PCM。每帧 8 × 128 样本。循环起止按块号、块内延迟和填充换算为裁切后的半开帧区间。支持 comp / dec，识别 ath 和 rva。原包没有可变帧长样本，vbr 仅识别并拒绝解码。

核心改编自 [cridecoder 3ae6eae](https://github.com/seiunx-dev/cridecoder/tree/3ae6eaec3e528ba5494368adea0cf5833ab6ae81/src/hca)，[MIT 许可](../../../src/audio/hca/LICENSE)。保留顺序 f32 路径，通道状态放在堆上，位读取与标量 IMDCT 使用安全 Rust。格式交叉核对参考 [vgmstream 的 SCD 元信息](https://github.com/vgmstream/vgmstream/blob/cd98dc3337de202a7bf641a3e6e718546f1ecb99/src/meta/sqex_scd.c) 和 [Lumina 的 SCD 结构](https://github.com/NotAdam/Lumina/tree/3c3ef0be5c7cd5a2aaf2cc7c67fdd2cc5605ac28/src/Lumina/Data/Parsing/Scd)。

## 其他编码的边界核对

- MS-ADPCM 有四条 Wave 0 的外层循环区间 [1267, 170525) 超过 170,496 帧。散列为 `60587bac`、`6eb45151`、`78d34cf5` 和 `9049b04d`。仅在外层终点越界时读取 MARK 的采样区间 [1266, 104946)，区间仍须通过范围检查。
- Vorbis v3 有两种掩码长度。`ff7b1173 / 0`、`fa5ed82d / 0` 从 Ogg 起点算起分别只掩码 14,656,934 和 27,963,482 字节，末尾 3,944 字节保持明文，恰为各自的 Ogg 头长。若对头与数据的总长解掩码，前者的末页 CRC 不符，后者连 EOS 标识也无法读取。现在先检查全长方式，失败时按数据长度再试。检查受影响页的原始 CRC 与 EOS，不跳过坏尾或补写校验值。两例另用 FFmpeg 独立核对。
- 国服未见 PCM16，保留合成数据的双声道、循环与截断测试。

## Sound 路由与 Track 指令

109,589 份 SCD 的 184,649 个 Sound 和 210,734 条 Track 全部读到有界结束符。下表按指令出现次数计数，区分解析与执行。程序版本为 11。数值单位及客户端随机算法没有实机逐帧对照。

| 十进制指令 | 次数 | 预览处理 |
|---|---:|---|
| 47 Version / 0 End | 各 210,734 | 版本与终止边界 |
| 1 Volume / 2 Pitch / 6 Panning | 229,954 / 212,024 / 169,034 | 线性增益、播放速率、左右声像，支持定时渐变 |
| 3 Interval / 34 RandomWait | 245,775 / 4,675 | 累加毫秒后取最近输出帧，避免分段取整漂移 |
| 5 ReleaseRate | 210,734 | KeyOff 的线性释放时长 |
| 7 KeyOn / 12 KeyOff / 36 CutOff | 210,331 / 157,447 / 46,076 | 触发、释放、立即停止 |
| 8 / 9 / 10 Random | 15,230 / 74,112 / 3,849 | 种子生成音量和音高乘数、声像偏移 |
| 13 LoopStart / 14 LoopEnd | 各 7,341 | 有限计数或双零持续循环，以请求帧数为界，拒绝无时间推进的重复 |
| 15 ExternalAudio / 60 PlayInnerSound | 1,168 / 168 | 解析编号，执行时报告缺少外部或嵌套路由 |
| 4 Modulation / 29 ModulationOff | 7 / 631,597 | 不模拟振荡器，开启时报错，关闭无操作 |
| 33 FrPanning / 59 Filter | 168,301 / 40 | 读取，未模拟前后声场与滤波器 |
| 61 VolumeZeroOne / 63 ChannelVolumeZeroOne | 84 / 168,060 | 按点数和声道数跳过，未求值 |
| 64 未明结构 | 28 | 按条目数读边界，执行时报错 |

类型 1 Normal 共 121,428 个，其中 3,628 个含多路，叠加全部层。类型 4 Cycle 共 721 个，按调用方传入的触发序号轮播。类型 12 GroupRandom 共 25,537 个，按累计上限选择组。类型 13 GroupOrder 共 120 个，按组轮播。同组路由同时播放。类型 2 Random 只有合成验证。未还原 Cycle 的客户端间隔与去重策略。类型 11、14、16 分别有 22、4、36,817 个，未模拟动态流、特殊路由和空 Sound。

`audio::mix::Mix::render` 指定采样率、输出帧数、种子、触发序号和空间参数。每路先按 Wave 采样率和音高做线性插值，循环末帧跨界插到循环起点。单声道按等功率声像分配，双声道按左右平衡输出，更多声道先取均值。输出为交错立体声 f32。原生宿主将 `Listener::locate(source)` 返回值传给 `Mix.spatial`，右向量取前向与上向叉积，声像取声源方向在右向量上的投影，增益为 1 / max(1, 距离)。不提供实时声卡、遮挡、混响或 HRTF。

### 真实路由回归

Sound 0，48 kHz，96,000 帧，种子 42，触发序号 0。同参数重复渲染逐样本相等。分别移除一层、改种子为 1234 或切换轮播序号后，波形发生变化。

| index2 | 样本 | 峰值 | RMS |
|---|---|---:|---:|
| 2fb75928 | sound/vfx/ability/SE_VFX_Abi_Jump_t.scd，双层 | 0.73900938 | 0.14062494 |
| 86b736d0 | sound/battle/live/SE_craft_fsh_m_hit_l.scd，三组选一 | 0.69350326 | 0.05020855 |
| 5053fd4a | 三组各两层，选中 Wave 25 与 28 | 0.31563789 | 0.03605492 |
| fd5cf972 | 四路轮播 | 0.35355264 | 0.09967190 |
| 8692efc6 | 五组 HCA | 0.24958850 | 0.00862770 |

## Chromium 离线回读

Chromium 159.0.8154.58 使用真实 wasm-bindgen 产物和双声道 OfflineAudioContext。监听者在原点，朝向 −Z，上方 +Y。直接解码 `8692efc6 / 0` 得到 48 kHz 单声道 17,600 帧，峰值 0.83166516，RMS 0.06438880。另用 FFmpeg 9.0.2 离线解码去除 SCD 掩码后的同一轨，裁掉首 128 帧与末 704 帧后，峰值 0.83166456，RMS 0.06438876。FFmpeg 仅用于独立核对。

`playScd` 将半开循环帧换算为秒，设置 playbackRate 和 GainNode。指定世界位置时使用 PannerNode，单独指定左右声像时使用 StereoPannerNode。下表为 [96,000 帧实际回读](chromium.json)，包括末尾静音。HCA 的增益为 0.8，速率为 1.25。Jump 通过 `mixScd` 先在 WASM 中执行两条 Track，再交给浏览器播放。

| 输入 | 左峰值 | 右峰值 | 左 RMS | 右 RMS |
|---|---:|---:|---:|---:|
| HCA (−3, 0, −4) | 0.09624650 | 0.04812325 | 0.00321721 | 0.00160861 |
| HCA (+3, 0, −4) | 0.04812325 | 0.09624650 | 0.00160861 | 0.00321721 |
| Jump 双层 | 0.73900938 | 0.73900938 | 0.14062494 | 0.14062494 |

另以单声道 44,100 Hz 回读 `b4cac268 / 0`，原始缓冲 18,092 帧，循环区间 [71, 18092)。渲染 36,113 帧后，将末尾 18,021 帧与原循环段逐样本比较，绝对误差均不超过 0.000001。重复段峰值 0.92730111，RMS 0.14256216。

### 调用示例

原生离线渲染一秒。循环终止于请求的输出长度。连续触发同一 Sound 时由宿主递增 `trigger`，需要重选随机层时改变 `seed`。

```rust
use glam::Vec3;
use icexiv_renderer::{assets::formats::scd::Scd, audio::mix::{Listener, Mix}};

fn preview(bytes: &[u8]) -> anyhow::Result<Vec<f32>> {
    let listener = Listener { position: Vec3::ZERO, forward: Vec3::NEG_Z, up: Vec3::Y };
    let spatial = listener.locate(Vec3::new(-3., 0., -4.))?;
    let mix = Mix { frames: 48000, sample_rate: 48000, seed: 42, trigger: 0, spatial };
    Ok(mix.render(&Scd::parse(bytes)?, 0)?.samples_f32)
}
```

浏览器按 C063 帧时间调度，`playScd` 会释放传入的 WASM 缓冲。整轨 BGM 可用 `decodeScd(bytes, soundIndex, route)` 保留原始循环点。

```js
setScdListener(context, [0, 0, 0], [0, 0, -1], [0, 1, 0]);
const buffer = mixScd(bytes, event.soundIndex, 48000, 96000, 42, 0);
const source = playScd(context, buffer, epoch + event.frame / 30, context.destination,
  { position: [-3, 0, -4], gain: 0.8, pitch: 1.25 });
```

## 复现

所有 Rust 命令在仓库根目录的 `nix develop` 中执行。沿用外置 `CARGO_TARGET_DIR`、`TMPDIR` 与 `CARGO_PROFILE_DEV_DEBUG=0`，清除 `NIX_LDFLAGS`、`NIX_CFLAGS_LINK`、`NIX_CFLAGS_COMPILE`。测试标准输入为连续的 8 字节小端散列与长度，再跟完整资源。按散列缓存 HCA 容器后重跑时，必须保留全部 733 轨。

```bash
set -eo pipefail
scan=docs/verification/audio-scd-and-tmb/scan.py
python3 "$scan" "$XIV_GAME_DIR" | cargo test --locked --lib retail_scd_census -- --ignored --nocapture
python3 "$scan" "$XIV_GAME_DIR" | cargo test --locked --lib retail_hca_census -- --ignored --nocapture
python3 "$scan" "$XIV_GAME_DIR" 2fb75928 86b736d0 5053fd4a fd5cf972 8692efc6 |
  cargo test --locked --lib retail_scd_seeded_mix -- --ignored --nocapture
python3 "$scan" "$XIV_GAME_DIR" | cargo test --locked --lib \
  --config profile.test.package.symphonia-codec-vorbis.opt-level=3 \
  --config profile.test.package.symphonia-core.opt-level=3 \
  --config profile.test.package.symphonia-format-ogg.opt-level=3 \
  --config profile.test.package.icexiv-renderer.opt-level=2 \
  retail_all_nonempty_waves -- --ignored --nocapture
```

HCA 测试标准输出中以 `HCA,` 开头的行对应 CSV 数据行，`<svg` 开头的行是样本包络。真实浏览器验证可在临时目录中运行以下流程，打开 `http://127.0.0.1:18576/audio-offline.html`，页面会显示数值结果或断言错误。

```bash
site=$(mktemp -d)
cargo build --locked --target wasm32-unknown-unknown --lib
wasm-bindgen --target web --out-dir "$site" "$CARGO_TARGET_DIR/wasm32-unknown-unknown/debug/icexiv_renderer.wasm"
cp web/audio-offline.html web/icexiv-timeline.js "$site/"
for hash in 8692efc6 2fb75928 b4cac268
do
  python3 "$scan" "$XIV_GAME_DIR" "$hash" | tail -c +9 > "$site/$hash.scd"
done
python3 -m http.server --bind 127.0.0.1 --directory "$site" 18576
```
