# AVFX 资源扫描

`tools/audit_avfx.py` 扫描本地 SqPack，记录每份 AVFX 的解析结果、诊断和固定宿主下的首个播放回退。查询只读数据库，不需要重新扫描。

## 扫描与查询

在 renderer 仓库根目录运行：

```sh
nix develop -c python tools/audit_avfx.py scan ~/LinuxGames/ffxiv/game/sqpack
python tools/audit_avfx.py summary
python tools/audit_avfx.py lookup vfx/common/eff/m0741_stlp_dance_c0r1.avfx
python tools/audit_avfx.py find fallback --contains ModelSkin --files --limit 10
python tools/audit_avfx.py find data_view_gap --contains CoEB --files --limit 10
python tools/audit_avfx.py find particle --contains Polyline --files --limit 10
```

默认数据库是本地的 `target/avfx-audit.sqlite`，记录游戏版本、渲染器修订、审计源码指纹和每份资源的 SHA-256。

`lookup` 也接受 16 位十六进制 SqPack 路径哈希，返回包位置、摘要、类型、解析警告和首个播放回退。索引中普遍只有哈希，不能从中恢复全部游戏路径。

`find` 默认按出现该值的文件数排序，`--files` 列出具体资源。换游戏目录或依赖后重新扫描；通过 `--db 路径` 可以保存多份版本记录。

## 查询项

| 查询项 | 实际证据 | 如何处理 |
| --- | --- | --- |
| `parse_error`、`data_view_error` | renderer 解析失败，或锁定版 data 读取失败 | 用资源哈希和字段位置定位读取器。两个结果独立记录 |
| `unknown_root`、`data_view_gap` | renderer 未消费的根标签，或 data 的未知节点字段 | 先查 renderer 是否另有实现，再决定是否补解析 |
| `renderer_warning` | 文件声明的静态警告 | 查具体运行入口是否已消费该功能；警告数不等于剩余功能数 |
| `fallback` | 固定场景分步播放器的首个回退原因 | 先补真实动作、演员或槽位来源；后续分支未经过此次验证 |
| `audit_error` | 探针未能完成测量 | 修正测量或重现异常，保留为未验证 |
| `quads`、`meshes`、`nonfinite_packets` | 一秒内 CPU 提交数和非有限值 | 无独立几何的效果检查专用输出；像素结果需在 GPU 通道核对 |

历史全量基线见[文档归档](archive/README.md)。
