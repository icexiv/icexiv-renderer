# 绿项实证与扩展 TMLB

国服 Win32 `2026.11.25.0000.0000` 的 59 个 SqPack 主索引共有 1,803,008 条记录。四项实证升级后，99 项完整支持中有 46 项通过装配验证、53 项通过视觉验证、0 项仅运行时验证。TMB 仍为部分支持。以下统计来自本次扫描和渲染。

## 挂点和碰撞

扫描器按解压后的签名定位 EID、TMLB，以 BG/BGCommon 下的网格头、物理节点前缀及 `list.pcb` 文件名哈希定位 PCB。Rust 测试读取同批次原始字节，逐份调用渲染器解码入口。SqPack 键是目录与文件名的两个 32 位哈希，未恢复全部逻辑路径。[扫描器](scan.py) · [字段与全量回归](../../../src/assets/formats/retail_tests.rs)

| 格式与判别字 | 文件 | 检查量 |
| --- | ---: | ---: |
| EID，ASCII `0001` | 27 | 590 条挂点 |
| EID，ASCII `2101` | 1,655 | 28,731 条挂点 |
| PCB 网格 v0 | 294 | 523,257 个三角形 |
| PCB 网格 v1 | 178,287 | 51,887,551 个三角形 |
| PCB 网格 v4 | 121 | 18,916 个三角形 |
| PCB 分块目录 | 542 | 79,638 条块 ID 与 AABB |

锁定的 icexiv-data 提供 SqPack 读取，EID、PCB 的字段解码位于渲染器适配层。EID 的 16 字节头依次是魔数、四字节版本、记录数与一个保留字。旧版保留字并非恒零。旧记录为 44 字节，依次存储 ID、三维平移、三个欧拉角和 16 字节骨名。新版为 64 字节，骨名占前 32 字节，随后依次为 ID、平移、旋转与四字节尾部。两种布局都没有独立缩放字段。本次修复了旧版被误拒绝和声明数量未校验的问题。全量对照保留首个同 ID 记录，逐项核对骨名和六个浮点数的原始位，包含 `j_asinaka_a_l/r` 这样的长旧骨名。

命名路径匹配到 27 份人形、1,561 份怪物与 93 份亚人骨架，另有 1 份已解码、未还原路径。独立 EID 全部来自角色档案。这个版本没有确认独立的武器或家具 EID 样本；武器通过物品装配路径验证，家具通过碰撞网格验证。表中列出了两个实际出现的版本字。

PCB 的子节点偏移相对于本节点，量化顶点按 AABB 的三轴范围分别除以 65,535 还原。v0 使用两个 32 位计数与六字节面；v1 同版本存在六字节和十二字节面，原实现按十二字节跨步会错读索引；v4 实测为十二字节面。修复后用物理节点边界与面数据占用区分宽度。42 份 v1 的文件头面数大于已序列化节点的面数；解码器保留头部上界，按节点逐面读取。共解出 52,429,724 个三角形。面的前三字节是本地顶点索引，碰撞法线由有向边叉积得到。独立样本核对了 v0/v4 地形、v1 家具及两种 v1 面宽的第二个三角形；三个真实区域的分块和 LGB 放置碰撞也通过既有客户端射线命中对照。目录行的 ID 位于 +0，AABB 下、上界位于 +4、+16。[网格读取](../../../src/assets/formats/pcb.rs) · [原包射线命中](../../../src/scene/timeline/endpoints_tests.rs)

## 六份扩展时间线

24,344 份独立 TMLB 全部通过计数、记录范围和尾区切分，零跳过。24,338 份从 +12 起读首项，6 份从 +32 起读。两者合计 24,340 份含 TMTR。扩展头的 +0 是 `TMLB`，+4 为文件总字节数，+8 与 +12 为两个相同的 LE u32 计数，+16 至 +31 在六份原件中均为零。解码器检查副本和这段保留区；每项长度包括八字节标签与长度头。[标准与扩展载荷统计](../anim-tmb-parity/census.json)

六份均位于 `ffxiv/020000.win32.index`。表中链按“角色 ID → 轨道 ID → 命令 ID”表示。

| SqPack 键 | DAT / 字节偏移 | 字节 / 项 | TMDH 时长字段 | 引用链与命令 |
| --- | --- | --- | ---: | --- |
| `32037725e639161b` | 1 / 736264832 | 828 / 9 | 720 | 2 → 4 → 6 C013；3 → 5 → 7 C056 |
| `e343ca1b3ef262b0` | 0 / 1151767552 | 688 / 6 | 2400 | 2 → 3 → 4 C013 |
| `e343ca1b3a07b28d` | 0 / 1151768064 | 688 / 6 | 720 | 2 → 3 → 4 C013 |
| `e343ca1bd8dba9f4` | 0 / 1151768576 | 688 / 6 | 480 | 2 → 3 → 4 C013 |
| `e343ca1b43d24d3b` | 0 / 1151769088 | 688 / 6 | 480 | 2 → 3 → 4 C013 |
| `e343ca1ba8e5f638` | 0 / 1151769600 | 688 / 6 | 480 | 2 → 3 → 4 C013 |

扩展 TMAL、TMAC、TMTR 的“相对偏移、数量”分别位于载荷 +8、+28、+12。相对偏移的基址是条目起点 +16；指向尾区的 ID 按 LE u32 排列。实证逐条核对目标 ID。扩展 C056 从文件 +320 起共 48 字节，以下偏移均相对于其 40 字节载荷。

| 载荷偏移 | 表示 | 实测值 |
| --- | --- | --- |
| +0、+4 | 两个前缀字 | 0、0 |
| +8、+12 | 命令 ID、布局字 | 7、1 |
| +16、+20 | 两个时间字段，f32 | 0.0、1.0 |
| +24、+28 | 标志字、绑定字 | 64、64169 |
| +32、+36 | 两个参数字 | 0、0 |

`icexiv-action` 对六份原件均能完成导入并检查宽格式 ID 图。它们只含布局命令，导出的角色动画、特效与可播视觉命令数组均为空。仅有一个宽 C056 样本，其标志位的独立行为、参数的非零语义以及布局音频执行仍待验证。整合阶段可将 `anim.tmb_unknown_cmds` 中“扩展 C056 未确认”细化为“宽格式及绑定字段已验证，布局音频执行待验证”。[封套解码](../../../src/assets/formats/tmb.rs)

## RTX 实拍

NVIDIA GeForce RTX 4070 Ti SUPER，Vulkan，驱动 620.73.04。两组都直接加载国服 `c0101e0672_top.mdl`（#30690 寄叶五三式强袭军装），每帧读回 512×512。

下图从左至右为 1×/LOD0、4×/LOD0、4×/LOD1、4×/LOD2。相机 yaw 0.65、pitch 0.2、zoom 2.9，使用公共 `Renderer::set_setting` 接口切换。三档分别提交 4,938、2,523、1,188 个索引，各三批。1× 与 4× 的比较中，1× 帧的 alpha 值全部为 0 或 255；4× 帧的 544 个原轮廓相邻背景像素获得部分覆盖，其中 339 个变为 64、205 个变为 127。测试同时发现并修复了切换 MSAA 重建 GPU 上下文时丢失绘制记录开关的问题。

![同一机位的抗锯齿与 LOD 对照](render-settings.png)

透明背景原帧可复查覆盖值。[1× LOD0](msaa1-lod0.png) · [4× LOD0](msaa4-lod0.png) · [4× LOD1](msaa4-lod1.png) · [4× LOD2](msaa4-lod2.png)

检查器使用桌面入口相同的设备配置、SqPack 定位、材质装配和 `Viewport::render`。下图依次为前视 Compose、旋转后 Compose、同机位 Depth。两幅颜色帧有 57,341 个像素不同；切换深度显示复用第二次场景提交。每幅均有超过 1,000 个有亮度的前景像素。此处实拍覆盖检查器的离屏视口。

![检查器正面、背面与深度读回](inspector.png)

## 无头审计

使用独立的国服 CDN/SQLite 导出快照，VFS 根为 `a762d151d3202e868a3d8fc29b9aff571bf33641afb794de525122f895f460c6`。从 CLI 记录的加载路径沿 VFS 根索引定位五份 CAS 资产，四件 MDL 和一份舞蹈 PAP 与本机 SqPack 解包字节逐一相同。测试启动实际 CLI，比较串行、两作业分片合并后的整个 JSONL，含来源头、ID 摘要、资源、装配步骤和状态。修复前分片合并头缺少 `selectedIdsSha256`。两次运行均退出 0，五件全部完成；无效的零作业参数退出 1。这里是本次五件确定性抽样，全库 51,228 件的历史结果见[全库审计](../../render-inventory.md)。

| ID | 路径 | 状态 |
| ---: | --- | --- |
| 100 | 武器 | prepared |
| 6003 | 宠物 | prepared-with-notes |
| 6475 | 户外家具 | prepared |
| 12040 | 情感动作 | prepared-with-notes |
| 30690 | 装备 | prepared |

## 实证回归入口

| 实证对象 | Rust 测试函数 |
| --- | --- |
| 全部 EID 结构与变换 | `retail_eid_layouts_match_all_named_records` |
| 网格、三角形与绕序 | `retail_pcb_mesh_counts_and_winding_match_original_vertices` |
| 地形分块目录 | `retail_pcb_directories_preserve_order_and_validate_bounds` |
| 全部独立 TMLB 与六份扩展样本 | `retail_tmlb_census_and_six_extended_layouts` |
| 无头审计进程与原包字节 | `retail_audit_cli_serial_and_sharded_agree_on_five_routes` |
| 运行时 MSAA 与 LOD | `retail_runtime_msaa_resolves_edges_and_lod_changes_submissions` |
| 检查器装配、视角、颜色与深度附件 | `retail_inspector_camera_compose_and_depth_frames` |

## 复跑

从仓库根目录运行。扫描器需要约 1.55 GB 临时空间，原始资产保留在本机。在运行命令前导出 `XIV_AUDIT_DB`，指向包含 CDN、SQLite、routes 与前端配方的独立快照目录。使用临时导出时，应先确认配方与 CAS 文件已物化；符号链接会让审计读取其指向的工作树。设置 `XIV_PARITY_FRAMES` 可将七帧 PNG 写入已有目录。

```bash
nix develop --command bash -lc '
set -euo pipefail
unset NIX_LDFLAGS NIX_CFLAGS_LINK NIX_CFLAGS_COMPILE
export CARGO_TARGET_DIR=/home/azurice/Files/orca/cargo-targets/wave6-parity-100pct-and-tmb-ext
export TMPDIR=/home/azurice/Files/orca/tmp CARGO_PROFILE_DEV_DEBUG=0 XIV_ALLOW_GPU_TESTS=1
export XIV_GAME_DIR=/home/azurice/LinuxGames/ffxiv/game
export XIV_PARITY_FRAMES="$(mktemp -d)"
python3 docs/verification/parity-100pct-and-tmb-ext/scan.py "$XIV_GAME_DIR/sqpack" "$XIV_PARITY_FRAMES"
export XIV_PARITY_CORPUS="$XIV_PARITY_FRAMES/corpus"
cargo test --locked --lib formats::retail_tests -- --ignored --nocapture
cargo test --locked --lib retail_territories_feed_terrain_chunks_and_placed_lgb_meshes_to_c012 -- --ignored
cargo test --locked --features assembly-audit --test headless_audit -- --ignored
cargo test --locked --features gpu-tests --test render_settings -- --nocapture
cargo test --locked --features "inspector gpu-tests" --lib retail_inspector_camera_compose_and_depth_frames -- --nocapture
'
```

## 本分支门禁

- 原生 workspace 全目标检查与 wasm32 库检查均通过。
- workspace 测试 1,863 通过、0 失败、141 个显式忽略；启用 gpu-tests 后 717 通过、0 失败、116 个显式忽略。全包四项、真实区域射线、审计 CLI 与检查器的专用入口另行运行通过。动作导入工具的三个测试通过。
- Chromium/Dawn 编译 12 个 WGSL 模块，0 错误、0 警告。能力目录重建一致，Python 9 项与 Node 7 项通过。原有两处测试要求运行时绿项必须大于零，现已验证其计数为零，并继续检查非空过滤结果。
