# 物品常驻特效

`effects/` 的常驻 AVFX 播放原本只接入武器。现在同一套 IMC → AVFX → 绑点链路覆盖所有会随模型加载的物品：武器、防具、饰品、面部配饰、陆行鸟装甲，以及坐骑／宠物／时尚配饰。家具的 SGB 场景特效和技能触发的 AVFX 仍由动作播放器负责，不在单件模型预览的范围内。

## 资产来源

| 物品 | IMC（`VfxId`） | AVFX | 绑点 / 骨架 |
| --- | --- | --- | --- |
| 武器 | `chara/weapon/w####/obj/body/b####/b####.imc` | `.../vfx/eff/vw####.avfx` | 武器 MDL 的 ElementId + 武器 SKLB |
| 防具 / 面部配饰 | `chara/equipment/e####/e####.imc` | `chara/equipment/e####/vfx/eff/ve####.avfx` | 角色 `.eid` + 角色 SKLB |
| 饰品 | `chara/accessory/a####/a####.imc` | `chara/accessory/a####/vfx/eff/va####.avfx` | 角色 `.eid` + 角色 SKLB |
| 陆行鸟装甲 | `chara/demihuman/d####/obj/equipment/e####/e####.imc` | `.../vfx/eff/ve####.avfx` | `d####` 的 `.eid` / SKLB |
| 坐骑 / 宠物 / 时尚配饰 | `chara/monster/m####/obj/body/b####/b####.imc` | `.../vfx/eff/vm####.avfx` | `m####` 的 `.eid` / SKLB |

每条 IMC 记录按物品的 variant（packed model id 的高 16 位）和部位（`met/top/glv/dwn/sho` 或饰品槽）选择。`VfxId = 0` 表示没有常驻特效，不产生额外文件或网络请求。

角色骨架的 `.eid` 与 MDL 的 ElementId 使用同一套绑点语义：条目的父骨骼名、`id`、平移和欧拉旋转直接构造 `VfxBindPoint`，AVFX Binder 的 `BPID` 按 `id` 查找。防具通常只在 `.eid` 中定义绑点（例如 `e0806` 的 `BPID 28 → j_sebo_c`），因此不能只读装备 MDL。

## 浏览器接入

单件预览使用同一个 `<icexiv-equipment-canvas>`：

```js
await canvas.openItem(part.effect, (path, sha) => read(path, sha));
await canvas.setEffectEnabled(true);
```

`effect.kind === "standalone"` 时，`effect.standalone` 是 `StandaloneSpec`（`equipment` / `chara`），资源仍由 `effect.files` 的路径 → SHA-256 表提供。武器清单保持原 `openWeapon` 入口；`openItem` 会自动转交。

试穿模式把选中部件的 `effect.files` 合并进角色/陆行鸟资源包，`DressedActor` 在装配防具时解析 IMC、AVFX 和角色 `.eid`。武器试穿通过 `addProp` 加载同一武器的常驻特效。挂载目标在每个角色姿态更新时重新求值，特效与装备共用相机和深度。

## 导出

`effects/examples/export` 现在接受 JSON 所有者描述，每个输入行输出一个效果闭包（或 `null`）：

```text
{"kind":"equipment","main":66342,"slot":4,"race":101,"model_path":"chara/equipment/e0806/model/c0101e0806_top.mdl"}
{"kind":"chara","model":23,"base":2,"variant":1,"demihuman":false,"chara_kind":"mount","model_path":"chara/monster/m0023/obj/body/b0002/model/m0023b0002.mdl"}
```

旧的十进制 packed 武器 ID 行继续有效。导出器先读取 IMC 的 `VfxId` 预检，只有确实挂载特效时才加载模型、材质、AVFX、ATEX、SKLB 和 `.eid`。`scripts/pipeline/weapon_effects.py` 会为所有清单部件生成 `effect` 字段；武器、防具、饰品、面部配饰、陆行鸟装甲、坐骑、宠物和时尚配饰走同一条路径，家具维持静态模型预览。

## 验收

```sh
# 单件防具效果（渲染开启/关闭对照）
echo '{"kind":"equipment","main":66342,"slot":4,"race":101,"model_path":"chara/equipment/e0806/model/c0101e0806_top.mdl"}' \
  | effects/target/release/examples/export "$GAME/game" objects > e0806.json
effects/target/release/examples/snapshot_item e0806.json objects out

# 试穿角色上的同件防具；需要 GPU
XIV_GAME_DIR="$GAME/game" cargo test --manifest-path effects/Cargo.toml \
  --test armor_effect --release -- --ignored
```

`ARMOR_FIXTURE_OUT` 可保存开启/关闭特效的两帧。预览把 `EnvT`/`DirT`、`AvfxMain` 光源选择、`bAFg`/全局雾连接到相机主光和中性棚雾，并接入逐粒子/全局裁剪、Decal 软粒子、主手 Aura 和 `Efct` 点光；这些是预览规则，不声称等同 Apricot 场景。色调开关、Binder 变换选项和已接管的诊断会从清单中过滤。当前 2034 个带特效物品的 `diagnostics` 为 0，剩余 `notes` 只记录 ICSK、方向曲线、地面继承、Linear binder 和越界纹理回退。
