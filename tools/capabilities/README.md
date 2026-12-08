# 能力覆盖统计维护说明

能力树按一级渲染链路模块拆分为 `catalog/01-*.json` 到 `catalog/07-*.json`，顶层基线与状态定义在 `catalog/meta.json`。

## 维护步骤

1. 在 `catalog/*.json` 中新增或更新对应能力条目：
   - `status`：`supported`（完整支持）/ `partial`（部分支持）/ `missing`（待实现）/ `investigate`（待调研）。
   - `partial`、`missing`、`investigate` 必须填写一句通俗易懂的 `gap`。
   - `verification` 为独立验证标签数组（`源码核对` / `单元测试` / `CPU 装配` / `GPU 渲染` / `实机对照`），不影响主状态。
   - `coverage` 仅在有实测原包或全库审计数字时填写，无精确数据时留空。
   - `code` 填写相对源码路径，构建脚本会自动校验仓库内路径是否存在。
2. 生成前端消费 JSON 并执行校验与测试：

```sh
python3 tools/capabilities/build.py
python3 tools/capabilities/build.py --check
python3 -m unittest discover -s tools/capabilities -p 'test_*.py' -v
node --test tools/capabilities/test_tree.mjs
```
