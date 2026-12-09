#import "./_components/capabilities/lib.not" as capabilities;

# 能力覆盖统计

按 `icexiv-renderer` 的真实渲染链路，对照当前锁定版 `icexiv-data` 与渲染器源码，梳理 FFXIV 模型、材质、动作、特效、场景与平台能力的实现进度与防虚绿核对深度。

#capabilities.view("../capabilities-data.json")

## 状态、核对深度与防虚绿门禁

- **四色主状态**反映代码实现与语义完成度：**完整支持**（核心与常规路径完整可用，且无开放缺陷与未通过核心契约）、**部分支持**（主路径可用但有明确缺口或近似）、**待实现**（机制明确但尚未实现）、**待调研**（游戏机制或冷门字段本身尚未逆向明确）。
- **防虚绿对齐深度（`parity`）**：每个叶节点都如实标注其可信度，防止“仅跑通不报错”被掩盖在绿项中：
  - **汇编/二进制核对（`assembly-verified`）**：已逐项核对原包 SHPK DXBC 汇编、二进制表结构或全量资产扫描语义；
  - **GPU 视觉实证（`visual-verified`）**：已完成真实原包样本 GPU 渲染对比实证，但尚未逐指令核对游戏汇编；
  - **仅运行时待核对（`runtime-only`）**：目前仅验证可解析或可运行不报错，绿项中的此类条目会在顶栏与条目上高亮提示，方便优先排查潜在虚绿风险。
- **四条硬门禁（`build.py --check` 强制校验）**：
  1. **开放缺陷拦绿**：存在 `knownIssues[].status == "open"` 的条目禁止标为 `supported`；
  2. **未通过契约拦绿**：存在 `contracts[].status != "pass"`（`gap` 或 `unverified`）的条目禁止标为 `supported`；
  3. **测试锚点真实性校验**：`tests` 与 `contracts[].test` 声明的函数名或脚本路径必须在仓库真实源码（`src/`、`crates/`、`tests/`、`scripts/`、`tools/`）中存在；
  4. **路径真实性校验**：条目引用的本地 `code` 与相对 `doc` 链接必须真实存在。
- **游戏覆盖面**引用锁定游戏版本（`Win32 2026.11.25.0000.0000`）原包扫描与 51,228 件物品装配审计（见[物品装配审计](render-inventory.md)与[八项能力整合回归](verification/integrated/README.md)）的实测统计。

## 更新与校验

能力目录按一级模块存放在 `tools/capabilities/catalog/*.json`，修改后运行构建与校验：

```sh
python3 tools/capabilities/build.py
python3 tools/capabilities/build.py --check
python3 -m unittest discover -s tools/capabilities -p 'test_*.py' -v
node --test tools/capabilities/test_tree.mjs
```
