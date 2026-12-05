#import "./_components/pele/lib.not" as pele;
#import "./_components/assembly-report/lib.not" as assembly;

# 物品装配审计

按 DB 默认预览统计，验证到 CPU 绘制批次与动作资源准备。加载链路见[从物品到画面](renderer.md)。

#assembly.view("../item-assembly.json.gz")

## 怎么统计的

用 `assembly-audit` 构建的 WASM 实际运行 renderer 加载器。脚本逐件取网页的默认模式、首选目标和首件或首形态，保持未染色。`tools/audit_item_assembly.mjs`

#pele.diagram(r#"""
flowchart LR
    db_recipe["DB 默认配方"] --> scene_compile["编译场景"]
    scene_compile --> wasm_loaders["WASM 加载器"]
    vfs_read["VFS 实际字节"] --> wasm_loaders
    wasm_loaders --> audit_rows["逐件记录阶段和结果"]
"""#)

- **运行时记录。** VFS 回调记录查找和文件读取，加载器的审计钩子记录 MDL、MTRL、TEX 的候选选择与 SGB 读取，审计入口记录完成的阶段和原始错误。`src/scene/assembly_audit.rs`
- **输入指纹。** 物品读取自 DB 的权威 `cdn/data/icexiv.sqlite`，分流表读取自 `static/docs/item-routes.json.gz`；两者分别用 `cdn/data/manifest.json` 的数据库 SHA-256 和分流表自身 SHA-256 校验，避免混用不同快照。
- **报告归类。** “有提示”包括后续候选命中、回退或加载器诊断。“中断位置”先取失败的加载阶段，再用明确的错误文本细分。例如“角色局部 SKLB”来自加载器的 `matching partial SKLB required`。缺文件按本次 VFS 快照记录。WASM 运行异常换进程复跑，并保留首轮记录。`tools/publish_item_assembly.py`

## 复跑

在 renderer 仓库的 Nix 开发环境中运行。默认读取相邻的 `icexiv-db` 和它的本地 VFS。

```sh
cargo build --locked --release --target wasm32-unknown-unknown --features assembly-audit -j 4
wasm-bindgen --target web --out-dir target/assembly-wasm target/wasm32-unknown-unknown/release/icexiv_renderer.wasm
node tools/audit_item_assembly.mjs --jobs 8 --shards 8
python tools/publish_item_assembly.py --html target/item-assembly-report.html
```

同一输出路径可从分片续跑。长审计建议使用多个短分片，降低单个 WASM 进程的内存累积；超大型颜色表索引贴图会跳过烘焙并保留未烘焙材质，而不是让进程 OOM。用 `--items 45048,51778 --out target/assembly-sample.jsonl` 查指定物品。全量 JSONL 按实体保留资源检查；文档快照提供实际模型路径、失败、回退与诊断。
