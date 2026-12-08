#import "./_components/capabilities/lib.not" as capabilities;

# 能力覆盖统计

按 `icexiv-renderer` 的真实渲染链路，对照当前锁定版 `icexiv-data` 与渲染器源码，梳理 FFXIV 模型、材质、动作、特效、场景与平台能力的实现进度。

#capabilities.view("../capabilities-data.json")

## 状态与验证说明

- **四色主状态**仅反映代码实现程度：**完整支持**（核心与常规路径完整可用）、**部分支持**（主路径可用但有明确缺口或近似）、**待实现**（机制明确但尚未实现）、**待调研**（游戏机制或冷门字段本身尚未逆向明确）。
- **验证深度**（源码核对 / 单元测试 / CPU 装配 / GPU 渲染 / 实机对照）作为独立标签展示，不降级主状态。
- **游戏覆盖面**引用锁定游戏版本（`Win32 2026.11.25.0000.0000`）原包扫描与 51,228 件物品装配审计（见[物品装配审计](render-inventory.md)与[八项能力整合回归](verification/integrated/README.md)）的实测统计，帮助评估优先级。

## 更新与校验

能力目录按一级模块存放在 `tools/capabilities/catalog/*.json`，修改后运行构建与校验：

```sh
python3 tools/capabilities/build.py
python3 tools/capabilities/build.py --check
python3 -m unittest discover -s tools/capabilities -p 'test_*.py' -v
node --test tools/capabilities/test_tree.mjs
```
