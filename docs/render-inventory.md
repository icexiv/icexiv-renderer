#import "./_components/pele/lib.not" as pele;
#import "./_components/assembly-report/lib.not" as assembly;

# 物品装配审计

此页按 DB 默认预览保留 `57274f4` 的 CPU 装配快照。查询整合源码 `a219cc9` 的 51,228 件以及逐 ID 变化，见[当前整合装配](verification/integrated/README.md)。加载链路见[从物品到画面](renderer.md)。

#assembly.view("../item-assembly.json.gz")

## 与上一版快照的差异

本次全量审计使用 renderer `57274f4`、DB `ee1b8ed` 和 icexiv-data `eab4984`。与 `5171817` 的快照逐项核对，两版均有 51,228 个唯一物品 ID。原来中断的 295 件全部完成 CPU 装配，其中 243 件无提示，52 件有提示。此前完成的物品新增中断 0 件。

血盟幻术师木鞋（#13692）和血盟解放者铠靴（#21305）新增一条模型候选提示：默认角色使用第二候选模型，两件均已完成装配。另有 4 件从有提示转为无提示。16,845 件仍无默认预览配方。

模型 Cube 在后续源码 `83dd4fd` 有五件定向复测。五件的纹理诊断均已消失，四件仍有 PCB 提示。此页保留 `57274f4` 的全量记录和分母。[五件原生与 GPU 实证](verification/model-cube/README.md)

## 怎么统计的

原生程序 `icexiv-item-audit` 取网页的默认模式、首选目标和首件或首形态，保持未染色。它用随程序链接的 QuickJS 执行指定 DB 工作树的纯场景配方，用 Rust 的生产场景图、资源加载器、PAP 采样和 CPU 装配实现生成证据。SQLite、压缩 routes 和 VFS 均由原生代码读取。

#pele.diagram(r#"""
flowchart LR
    db_recipe["DB 默认配方"] --> scene_compile["编译场景"]
    scene_compile --> native_loaders["原生加载器"]
    vfs_read["VFS 实际字节"] --> native_loaders
    native_loaders --> audit_rows["逐件记录阶段和结果"]
"""#)

- **运行时记录。** VFS 回调记录查找和文件读取，加载器的审计钩子记录 MDL、MTRL、TEX 的候选选择与 SGB 读取，审计入口记录完成的阶段和原始错误。`src/scene/assembly_audit.rs`
- **输入指纹。** 物品读取自 DB 的权威 `cdn/data/icexiv.sqlite`，分流表读取自 `static/docs/item-routes.json.gz`；两者分别用 `cdn/data/manifest.json` 的数据库 SHA-256 和分流表自身 SHA-256 校验，避免混用不同快照。
- **报告归类。** “有提示”包括后续候选命中、回退或加载器诊断。“中断位置”先取失败的加载阶段，再用明确的错误文本细分。例如“角色局部 SKLB”来自加载器的 `matching partial SKLB required`。缺文件按本次 VFS 快照记录。原生加载器 panic 会保留实体、阶段、已完成步骤和资源读取记录；可用发布工具的 `--retry` 合并针对异常 ID 单独复跑的结果。`tools/publish_item_assembly.py`

## 复跑

在 renderer 仓库的 Nix 开发环境中运行。默认读取相邻的 `icexiv-db` 和它的本地 VFS。

```sh
cargo build --locked --release --features assembly-audit --bin icexiv-item-audit
target/release/icexiv-item-audit --db ../icexiv-db --jobs 8 --shards 8
python tools/publish_item_assembly.py --html target/item-assembly-report.html
```

用 `--items 45048,51778` 指定 ID，或用 `--min-id`、`--max-id` 限定闭区间。用 `--out` 指定 JSONL 路径。发布样本时请同时指定临时快照输出，例如 `python tools/publish_item_assembly.py target/sample.jsonl target/sample.json.gz`。

分片自动在 `<out>.parts` 续跑，也可以用 `--resume-dir` 指定目录。`--jobs` 控制并行线程数，每个线程独立保存有上限的资源缓存。`--interleave` 按轮询分配条目，`--shard 0/8` 可单独执行某个分片。续跑会校验可执行文件、配方模块、数据库、routes、VFS 根和所选 ID。切换输入后请使用新的输出路径与分片目录。

JSONL 首行的 `nativeSha256` 标识实际运行的二进制，`recipeSha256` 分别标识 DB 配方和随程序编入的 SDK/审计模块。复现时须保存对应 DB 代码、数据和 renderer 构建。QuickJS 和 SQLite 随可执行文件链接；运行时需要 DB 的 `src/client` 模块，不需要 Node、浏览器、GPU 或 WASM。

历史版本差分使用同一 SQLite、routes 和 VFS 根，在各自的 renderer 和 DB 配方版本上运行相同的 ID 集合，再执行 `python tools/compare_item_assembly.py old.jsonl native.jsonl`。它逐个核对状态、失败阶段、完成步骤、几何、候选和资源事件，并用发布脚本再次核对八列证据。只改变顺序的资源探测会单列 ID。新入口要求 DB 的 `preview-scene-builder.js` 提供网页共用的 `selectPreviewActor`；角色、动作目标与时间轴选择记录在行级 `selection` 中。
