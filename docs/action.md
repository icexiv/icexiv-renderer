# 从 Action ID 播放动作与特效

Web SDK 接收内容寻址清单。离线工具 `icexiv-action` 读取 `Action → ActionTimeline → TMB`，展开 C002，并保留每次 C010 动作引用和 C012 特效触发。

![Chromium WebGPU，飞石动作、春意礼服、群星手锯和独立副部件同场绘制](action-stone.png)

## 导出动作资源

```sh
cargo run --release --locked --manifest-path tools/action/Cargo.toml -- \
  --pack "$GAME/game/sqpack" 119 objects --actor 101 > stone.json

cargo build --release --locked --example export
echo 17180398476 | target/release/examples/export "$GAME/game" objects > weapon.json
```

`--actor 101` 选择 c0101 的基础 SKLB。导出器沿 TMB 路径探测 PAP，并检查 `bt_common/resident/action.pap`；只有包含请求记录名时才采用。缺失记录列入 `unresolvedClips`。也可以在 `--actor` 后显式列出 PAP 路径。

导出结果包含：

- `files`：逻辑路径到 SHA-256 的映射。
- `paps`：PAP 名称映射。
- `timeline`、`entry`：时间线和入口。
- `effects`、`clips`：C012 特效与 C010 动作引用。
- `props`：C198 与 PAP 内 `C043 type=8` 的手持道具窗口；两者按原始时间轴拼接。

只写入输出 CAS，不修改游戏。

## 播放

```js
await element.loadScene({
  entities: [{id: "caster", asset: actor}],
  actions: [{id: "stone", target: "caster", program: stone, preview}],
}, {source});
const {warnings} = await element.selectEntityAction("caster", "stone");
```

`source.read(logicalPath, {root, signal})` 返回校验过的 `Uint8Array`。返回的 `warnings` 是可继续播放的绑定或降级提示。

更新第二端点：

```js
await element.setActionTarget({
  target:{origin:2, kind:0, id:-1},
  position:[0, 0, -2],
  elements:[],
});
```

动作来自场景实体时，传入实体 ID：

```js
await element.setActionTarget(binding, "target-actor");
```

`preview` 提供时间单位、绑定对象、条件轨道和可选的地面、方向或控制器输入。常用字段：

| 字段 | 用途 |
| --- | --- |
| `units_per_second` | 动作时间轴单位 |
| `bindings` | 两端对象的位置、旋转、缩放和 ElementId |
| `enabled_tracks` / `condition_inputs` | 显式选择条件轨道 |
| `ground_triangles` | 宿主提供的碰撞三角形 |
| `directional_goals` | 方向目标的完整仿射矩阵 |
| `controllers` | C012 外部控制器输入 |

完整类型见 `web/icexiv-viewport.d.ts`。

## 播放控制

```js
element.pause();
await element.stepScene(1); // 前进一个 60 Hz 模拟步
element.play();
await element.seekEntityAction("caster", 0);
await element.selectEntityAction("caster", null);
```

`pause()` 冻结角色、常驻特效和动作时钟，相机仍可操作。暂停后先重播再步进，可以从出生帧检查。

## 浏览器示例

生成 SDK 后，从静态服务器打开：

```text
examples/action.html?owner=/weapon.json&action=/stone.json&preview=/examples/stone-scene.json&objects=/objects/
```

追加 `&actor=/actor.json&offhand=/offhand.json` 可同时显示着装角色和副手。URL 使用 `motion=off` 时只播放 C012 特效，不加载动作程序的 C010 片段。

WebGPU 需要 HTTPS 或 localhost。运行期提示通过组件的 `renderwarning` 提供。

## Native

Native 使用 `ActionPlayer::load` 读取时间轴，通过 `Scene::play_action` 绑定到实体，再调用 `Renderer::step_and_render` 推进并绘制场景。离线导出、逐帧诊断和独立验收脚本见 `tools/action/action-preview.md`。

C012 控制器、Smpl 槽位、Binder 查询顺序和实机比对输入见[文档归档](archive/README.md)。
