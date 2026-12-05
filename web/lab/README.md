# Render Lab

Render Lab 在浏览器中批量检查既有导出的物品模型、常驻特效和试穿效果。它是独立的开发工具。

## 使用

先准备已有的逐件物品导出目录。设置的路径是包含 `game-assets/` 的目录。单件预览使用数字物品 ID 的 JSON 清单，其中 `parts` 列出模型与材质，`files` 将游戏逻辑路径映射到 SHA-256。字节存放在 `objects/sha256/<哈希前两位>/<剩余哈希>`。试穿还需要角色清单及其引用的对象。

```text
export-root/
  game-assets/models/
    manifests/<item-id>.json
    objects/sha256/<prefix>/<rest>
    actions/actors/<actor>.json
```

在 renderer 目录运行以下命令。省略环境变量时，这些命令都从 `../icexiv-db` 查找上述导出。

```sh
nix develop
just build
export ICEXIV_DB=/path/to/archived-export
just lab                 # 建索引并启动检查台
just lab 9000            # 从指定端口开始查找空闲端口
just lab-effects         # 只列有常驻特效的物品
just lab-index           # 只生成 web/lab/index.json
just lab-effects-index   # 只生成特效物品索引
```

`just lab` 将 `pkg/`、`web/lab/` 和导出的 `game-assets/models/` 链接到临时目录，再用 `miniserve` 在 localhost 提供内容。服务启动后打开终端打印的地址，默认是 `http://127.0.0.1:8765/icexiv-renderer/web/lab/`。

当前 icexiv-db 发布的资源库使用 `cdn/assets/manifest.json`、`index/` 和 `blobs/`。在该仓库运行 `just verify-assets` 校验索引与对象。要用这套资源检查实际网页的物品预览，分别运行 `just serve-cdn` 和 `GAME_ASSETS_SOURCE=local bun run dev`，打开开发服务器上的物品页。[icexiv-db 开发说明](https://github.com/icexiv/icexiv-db#readme)

## 功能

- 左侧顶部按内容分页：`全部`、`特效`、`动作`、`可试穿`；切换 tab 会自动选中该分类第一项。
- 支持搜索、类型筛选，并分页加载大量清单。
- 默认按“渲染等价”去重：类型、部件 MDL、材质、常驻特效和动作记录都相同才合并；行尾的 `×N` 表示该组包含的物品数，悬停可看全部 ID。搜索任意原物品 ID 或名称仍能定位到对应组。
- 需要检查重复条目时可运行 `python3 tools/render_lab.py --keep-duplicates`，索引会保留全部物品。
- 单个 WebGPU 场景复用，避免为每个物品常驻一个画布。
- 打开多部件物品时，若清单没有指定默认部件，会自动选中有常驻特效的部件。
- 单件模式：
  - 静态模型与材质；
  - 特效通过 `loadScene()` 装配，支持开关、重播、暂停和逐帧步进；
  - 有动作的物品可播放/暂停/拖动。
- 试穿模式：读取导出中的角色/陆行鸟清单，合并物品 `effect.files` 后装配，能检查防具和武器特效是否跟随角色。
- 显示清单资源数、特效挂载路径、加载缺口、实际限制（`diagnostics`）和预览近似说明（`notes`）。
- URL hash 保存当前物品，`↑`/`↓` 切换，`/` 聚焦搜索。

## 索引选项

物品名称优先来自导出根目录中的 `inputs/game-export/items.json`，其次使用 `audit/render-check/model-audit.json` 或物品 ID。使用 `python3 tools/render_lab.py --db /path/to/archived-export --effects-only --keep-duplicates` 可以仅索引常驻特效并保留全部重复条目。
