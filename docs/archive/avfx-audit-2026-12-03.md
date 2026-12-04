# AVFX 资源扫描

## 按特效查询

在 renderer 仓库根目录运行下列命令。首次扫描使用当前工作树的 Rust 播放器和 Cargo.lock 中的 data 依赖。默认数据库为本地的 `target/avfx-audit.sqlite`，记录游戏版本、渲染器修订、审计源码指纹和每份资源的 SHA-256。查询只读数据库，无需重新扫描。

```sh
nix develop -c python tools/audit_avfx.py scan ~/LinuxGames/ffxiv/game/sqpack
python tools/audit_avfx.py summary
python tools/audit_avfx.py lookup vfx/common/eff/m0741_stlp_dance_c0r1.avfx
python tools/audit_avfx.py find fallback --contains ModelSkin --files --limit 10
python tools/audit_avfx.py find data_view_gap --contains CoEB --files --limit 10
python tools/audit_avfx.py find particle --contains Polyline --files --limit 10
```

`lookup` 也接受 16 位十六进制 SqPack 路径哈希，返回所有匹配的包位置、文件摘要、按定义顺序排列的类型、解析警告、首个播放回退及触发前已完成的采样。索引中普遍只有哈希，不能从中恢复全部游戏路径。`find` 默认按出现该值的文件数排序，加 `--files` 可列原始条目。换游戏目录或依赖后重新扫描；通过全局参数 `--db 路径` 可保存多份版本记录。

| 查询项 | 实际证据 | 如何处理 |
| --- | --- | --- |
| `parse_error`、`data_view_error` | renderer 解析失败，或锁定版 data 对文件／节点 Data 的读取失败 | 用资源哈希和字段位置定位对应读取器。两个结果独立记录。 |
| `unknown_root`、`data_view_gap` | renderer 未消费的根标签，或 data 的未知节点 Data 变体／直接参数 | 查 renderer 是否另有实现。例如 Polyline 的 CoEB、CoEC、CoEE 在 data 中可列为未知，但 renderer 已读入，并计算首、中、尾的边缘颜色。[解析](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/parser.rs) · [轨迹颜色计算](https://github.com/icexiv/icexiv-renderer/blob/6f25c126e0e4cbcf16297100965483d1148f4101/crates/avfx/src/sim/polyline.rs) |
| `renderer_warning` | renderer 对文件声明生成的静态警告 | 查具体运行入口是否已消费该功能或过滤了历史警告。警告数不能直接充当剩余功能数。 |
| `fallback` | 固定场景分步播放器首个回退原因；探针在该处停止 | 若缺宿主值，先找真实动作／演员或实际槽位来源。后续分支没有经过此次验证，连续预览另有自己的行为。 |
| `audit_error` | 探针未能完成测量 | 先修正测量或重现异常，保留为未验证。 |
| `quads`、`meshes`、`nonfinite_packets` | 一秒内 CPU 提交数，以及粒子位置／大小／颜色、网格位置中的非有限值 | 无独立几何的 Aura、Dissolve、灯光和后处理应检查其专用输出来验证。像素结果需要加载原材质，在实际 GPU 通道核对。 |

### 当前安装的全量基线

2026-12-03 重扫 Win32 `2026.11.25.0000.0000` 的 59 张主索引。1,803,008 个物理位置中有 1,208,039 个标准资源，通过实际内容发现 57,743 份 AVFX，共 4,228,525,072 字节。本次安装没有重复地址或主索引 synonym。固定输入包含同位置的施术者和目标、两端 0–100 号单位挂点、包围盒、相机和无命中地面查询；每个文件重置随机种子。探针初次输入为零，再推进 30 次，统计成功完成的采样。

| 可复查的问题 | 文件数 | 此次观察 |
| --- | ---: | --- |
| renderer 能读入几份 | 57,743 | 全部读入，根级未识别标签 0 个。 |
| 锁定版 icexiv-data 在何处读失败 | 4 | 全部报 `invalid AVFX: model stream sizes`。四份的 `VNum` 项数与 `VEmt` 顶点数不等，renderer 均完成了 31 次采样。 |
| 数据层直接 Data 变体或参数出现 Unknown | 3,833 | Polyline 的 `CoEB`、`CoEC`、`CoEE` 各见于 3,823、3,681、3,823 份；另有 10 份 Polygon 的 Data 变体未被锁定版识别。单文件可出现多个字段。 |
| 固定宿主跑完一秒 | 57,132 | 其中 53,670 份提交过 Quad 或 Mesh，审计字段中的非有限提交为零。 |
| 固定宿主首先在哪一步回退 | 611 | 410 份首先需要 ModelSkin 表面、137 份需要 Dissolve 表面、41 份需要 Smpl 槽位位置、23 份需要槽位法线。 |
| 出现 renderer 静态警告 | 55,707 | 查询可返回每个警告对应的文件。这个计数与上一行回答的问题不同。 |

在该版本的资源中观察到 6 种发射器、15 种粒子、5 种 Binder 和 8 种 Effector。解析器中具名的第 16 种粒子 Reserve0 在这次扫描中没有出现。Binder 与 Effector 的查询保留文件内的整数，可用下表解读。

| 判别字段 | 本次观察到的取值 |
| --- | --- |
| `BnVr` | 0 Point，1 Linear，2 Spline，3 Camera，4 LinearAdjust |
| `EfVT` | 0 点光，1 方向光，3 色差，4 高斯模糊，5 方向模糊，6 可变相机震动，7 径向模糊，9 相机震动 |

以下两份原档可直接复现上述差异。

- `python tools/audit_avfx.py lookup bda0ff581b4651a2`。Modl[0] 有 8 项 `VNum` 和 127 个 `VEmt` 顶点。锁定版数据读取器要求两者相等，renderer 在相同文件上提交 240 个 Quad、364 个 Mesh。还需对照客户端查清这个索引表在该资源中的含义。
- `python tools/audit_avfx.py lookup vfx/monster/m0101/eff/m0101sp02c0f.avfx`。这个特效有 24 条静态警告，data 视图列出三个未知的 Polyline 参数，renderer 在固定输入下完成 31 次采样，提交 2,522 个 Quad、24 个 Mesh。普通 C012 动作的独立 GPU 对照使用实际演员和命令时长，该例测得 263 个像素变化。[原动作场景的 GPU 对照](avfx-capabilities-research.md)

此表使用 Cargo 锁定的依赖；相邻 icexiv-data 工作区已增加 Polygon 变体及 `Cnt/CntR` 的处理。用相邻工作区的读取器重测这 10 份原档，全部识别为 ParticlePolygon。上表所列的 4 份模型流错误在相邻工作区也能独立复现。
