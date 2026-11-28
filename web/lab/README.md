# Render Lab

本地检查台，用来连续查看大量物品的模型、常驻特效和试穿效果。它不是文档站的一部分，也不会被 `just build` 复制进 SDK。

## 使用

```sh
# 在 renderer 目录
nix develop
just build           # 首次或 SDK 变更后
just lab             # 生成 index.json，并用 miniserve 启动服务
```

`just lab` 会从相邻的 `../icexiv-db` 读取清单和对象，并创建一个最小临时目录，只链接以下三项，然后用 `miniserve` 启动并打印地址：

- `icexiv-renderer/pkg/`
- `icexiv-renderer/web/lab/`
- `icexiv-db/game-assets/models/`

例如：

```text
Render lab: http://127.0.0.1:8765/icexiv-renderer/web/lab/
```

端口被占用时会自动往后找。也可以指定起点：

```sh
just lab 9000
```

只看带常驻特效的物品：

```sh
just lab-effects 8765
```

只生成索引、不启动服务：

```sh
just lab-index
```

不要在 renderer 根目录直接 `miniserve .`：页面还需要读取 `icexiv-db` 的模型清单。`just lab` 已经处理好了这个最小目录结构。

## 功能

- 左侧顶部按内容分页：`全部`、`特效`、`动作`、`可试穿`；切换 tab 会自动选中该分类第一项。
- 支持搜索、类型筛选，并分页加载大量清单。
- 默认按“渲染等价”去重：类型、部件 MDL、材质、常驻特效和动作记录都相同才合并；行尾的 `×N` 表示该组包含的物品数，悬停可看全部 ID。搜索任意原物品 ID 或名称仍能定位到对应组。
- 需要检查重复条目时可运行 `python3 tools/render_lab.py --keep-duplicates`，索引会保留全部物品。
- 单个 WebGPU 场景复用，避免为每个物品常驻一个画布。
- 打开多部件物品时，若清单没有指定默认部件，会自动选中有常驻特效的部件。
- 单件模式：
  - 静态模型与材质；
  - 有特效的物品走 `openItem()`，支持开关、重播、暂停、1/6 帧步进；
  - 有动作的物品可播放/暂停/拖动。
- 试穿模式：复用站点相同的角色/陆行鸟清单，合并物品 `effect.files` 后装配，能检查防具和武器特效是否跟随角色。
- 显示清单资源数、特效挂载路径、加载缺口、实际限制（`diagnostics`）和预览近似说明（`notes`）；当前特效清单的 `diagnostics` 已清零。
- URL hash 保存当前物品，`↑`/`↓` 切换，`/` 聚焦搜索。

## 数据来源

`tools/render_lab.py` 读取：

- `../icexiv-db/game-assets/models/manifests/*.json`
- `../icexiv-db/game-assets/models/objects/sha256/`
- `../icexiv-db/game-assets/models/actions/actors/*.json`
- 物品名称优先来自 `inputs/game-export/items.json`，回退到审计文件或 ID。

如果 db 不在默认位置：

```sh
ICEXIV_DB=/path/to/icexiv-db just lab
```

只生成索引时可以直接传：

```sh
python3 tools/render_lab.py --db /path/to/icexiv-db --effects-only
```

`--effects-only` 只把带特效的物品写入索引，适合快速检查 VFX。
