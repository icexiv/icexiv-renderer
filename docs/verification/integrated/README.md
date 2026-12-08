#import "../../_components/assembly-report/lib.not" as assembly;

# 八项能力整合与全库回归

生产源码为 `a219cc9`，包含 Cube `83dd4fd`、顶点输入 `7369330`、模型 LOD `f44b377`（含阈值修正 `c2c2370`）、面部 C010 `9451309` 和垂直雾 `7d6d12f`。两次雾绘制都使用当帧普通网格使用的选档结果。`e09cd9f` 修正了测试中重建 MSAA 上下文后的抓取开关。

## 原八个稳定 ID

| 能力树 ID | 结论 | 整合构建的实测范围与待测条件 |
| --- | --- | --- |
| `review/unresolved-tex` | 部分 | 5 件晶体家具的原生两机位共 20 张 PNG 与 Cube 专项逐字节相同，WebGPU 默认及 16 纹理／16 sampler 两组均成功。客户端环境旋转、实例光照及同机位颜色待核。[Cube 实证](../model-cube/README.md) |
| `review/lod` | 部分 | #100 自动跨过两道阈值，双实例同帧可选不同档。#24624 自动与强制一致，#48143 强制 2 回退 1，#6475 始终只有 0。客户端对象距离、权重、驻留及过渡策略待核。[选档实证](../model-lod/README.md) |
| `assets/lod/1` | 完整 | 普通 MDL 有该档几何时按其网格、骨表、材质和索引绘制。#24624 的 LOD1 三批共 32,985 个索引，自动／强制同机位像素一致。[原生与浏览器](../model-lod/README.md) |
| `assets/lod/2` | 完整 | 同一普通 MDL 几何边界内，#24624 的 LOD2 三批共 17,988 个索引，LOD0 对照为 54,279。少档模型按可用档回退。[原生与浏览器](../model-lod/README.md) |
| `assets/vertex/4.2/type-13` | 部分 | #40675 河面 mesh1 共 74 顶点，TEXCOORD2 清零使 RTX／llvmpipe 分别改变 9,782／9,819 个像素。固定蓝通道后均为零。客户端河面最终合成待核。[河面实证](../mdl-extra-uv/README.md) |
| `assets/vertex/4.5/type-8` | 部分 | 0186 在 RTX 上切换邻边系数，LOD0／1／2 分别改变 0／3,451／3,678 个像素，llvmpipe 为 0／3,451／3,681，独立 CPU 位移对照零差。宿主逐帧邻接输入待核。[地形实证](../mdl-extra-uv/README.md) |
| `data/src/mdl/mod.rs/MeshRole/VerticalFog` | 部分 | 实际颜色／深度两遍在 0098 三档仅提交 mesh 8／17／26，各 96／36／27 个索引；0050 仅提交 9／19／27，各 30；0111 三档零提交。0098 的 1×／4× 画面均随雾开关改变。客户端动态噪声、天气和实例门控待核。[雾实证](../model-vertical-fog/README.md) |
| `review/facial-overlap` | 部分 | 284 同线交接、626 同记录异相位、5743 跨线口型与表情均做原始 PAP 骨矩阵对照。284 第 38 帧相对仅身体、旧轨、新轨分别相差 760、588、678 像素，倒回与重播一致。客户端逐帧权重、跨线次序及特殊标志待核。[面部实证与截图](../facial-overlap/README.md) |

浏览器使用生产 viewport、worker 和 WASM。四件物品核对 drawIndexed、强制档及对应的自动档；三张雾地图板另测三档可渲染。雾的逐遍提交数由原生 GPU 抓取。浏览器还对 0186 切换邻边输入，并在 #40675 保持材质相同的前提下修改 TEXCOORD2。定向读回与设备信息可下载。[整合运行记录](targeted.json)

## 默认 CPU 装配

原生 release 构建启用 `assembly-audit gpu-tests`，在 `/tmp/db-preview-64b506/db` 上以 8 个作业、16 个分片从头装配 51,228 个 ID，选首个目标、默认模式、首部件或形态、无染色。对照组为 main `05aa8b8` 归档的 `57274f4` 全量 JSONL 与已发布快照。两个原始文件逐 ID 对齐，旧版逐行导出的八列与已发布快照完全一致。[历史装配查询](../../render-inventory.md) · [指纹及逐 ID 差异](comparison.json)

| CPU 装配结果 | 历史 | 整合 |
| --- | ---: | ---: |
| 无预览配方 | 16,845 | 16,845 |
| 完成，无提示 | 29,729 | 29,730 |
| 完成，有提示 | 4,654 | 4,653 |
| 中断 | 0 | 0 |

五件各移除一条 TEX 未选中和一条 TEX 解码提示。#6600 变为无提示，#8785、#46134、#48143、#50422 仍各有一项独立 PCB 提示。其余 51,223 件的八列证据完全相同。整合结果没有新增提示或装配失败。[新快照下载](item-assembly.json.gz)

原始 JSONL 有 34,320 件与历史不同，其中 34,319 件的准备批次、顶点或索引数随多档几何增加。这些是 CPU 为全部档准备的数据；实际每帧只提交所选档。剔除几何计数后，162 件还有加载记录差异。除五件 Cube 外，157 件有新增材质槽或重复选取记录，其中 19 件还读入了新增资源。例如 #7126 的较低档使用原先未读取的 `gar_b0_m0052_0c.mtrl`。逐实体核对旧资源读取、原有材质名和路径、批次／顶点／索引数，均未发现减少；五件 Cube 原来的失败选择均已成功解析。其余 16,908 件原始记录相同。[逐 ID 模型计数，依次为目标、阶段、批次、顶点、索引](model-counts.json.gz)

| 输入或构建 | 标识 |
| --- | --- |
| Win32 游戏 / DB 源码 / CSV | `2026.11.25.0000.0000` / `ee1b8ed` / `ae29be8b21a32329e3356709422427540bf7e364` |
| VFS 根 | `a762d151d3202e868a3d8fc29b9aff571bf33641afb794de525122f895f460c6` |
| SQLite / 压缩 routes SHA-256 | `4e56e2ccf30adf1f0fa55fbe99420701b7708d394e3c6c9278a50146a0d73142` / `b3dd33d5b1bb708154fa579163e17fa81f397a73783560bc21e5c8910725118b` |
| 整合原生 ELF / WebGPU WASM SHA-256 | `1d5dae1551461d392c2ef847e0ca1a08d976b01b5d363601a260f9b9597a1036` / `88137272f19b38ca43ab6d7062d352bec7d4cd03fd3e3ebf948d1da013fecd5a` |
| 新旧 JSONL SHA-256 | 整合 `052f6d9a321aad170a12281b735132677cdfdb3edc7cd91f8b4e16ffff00823d`；历史 `cb00de84f823cf07e66b8b2e748da940b4270ad05c33d474522fa09264ed78c4` |

SQLite、routes、VFS、默认选择和四个共享配方模块指纹相同。原生二进制和内嵌的 `audit.js` 指纹改变。后者仅为面部片段传入独立调度标志。完整来源头以及各自的 SHA-256 列在差异文件中。复跑时用 `icexiv-item-audit --db "$DB" --jobs 8 --shards 16 --out current.jsonl`，再用 `python tools/compare_item_assembly.py baseline.jsonl current.jsonl` 核对原始记录，用 `python tools/publish_item_assembly.py current.jsonl current.json.gz` 生成可查询的八列证据。

#assembly.view("item-assembly.json.gz")

## 8018 能力树

原清单 2,917 个稳定 ID 全部保留。整合清单 2,930 项，包括完整 4、部分 435、缺失 0、未知 2,491。原八项中两条普通 MDL 档位几何为完整，余六条保留各自的客户端或宿主边界。以 390×844 移动视口逐个打开八个原深链接，每次只匹配一条、展开其祖先和叶项，均可直接打开专项实证。当前与历史装配查询各搜 #6600，分别显示无提示与有提示。8018 实供的 30 个证据附件和数据下载逐字节核对通过。能力树 gzip SHA-256 为 `540eec7957d513a47bfe6f4fc1ed0fee107c004c5dbf8278de3ad9ac93fdd040`，整合装配 gzip 为 `c0c87bb8f7807af249f25dd2fe3bb7efc75e821d656ac85446badd4d2ddad8e3`。[能力树](../../capabilities.md)

## C012 控制器

同机 release、相同 `assembly-audit gpu-tests` 特性、同一份 `examples/stone-preview.json` 和游戏包，分别从 `83dd4fd` 与整合生产源码构建并运行含忽略项的 C012 三个测试。两版均通过全部八种标志组合的独立查询。两处失败一致。

- `tests/c012_controller.rs:142` 的构造输入中，结束命令后推进至 2 秒，occurrence 2 仍为 Detached，断言期望 Released。
- 第 217 行复跑真实动作 3829。窗口内已产生特效几何、脱离命令的检查已通过。在恢复 manager 输入并推进至第 33 帧时，结束且空采样的联合断言仍失败。该路径涉及特效控制器的释放及尾部寿命。

这两个用例均在 CPU 上运行。它们限定了现有 C012 释放行为的验证范围。定向面部、LOD 与雾的上述结论基于各自独立的绘制与采样对照。release 库测试 624 项通过，另有 74 项默认忽略。
