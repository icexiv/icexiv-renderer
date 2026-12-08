# 面部 C010 重叠窗口

游戏数据版本为 `2026.11.25.0000.0000`，角色为 c0101，脸部模型和骨架为 f0002。下表来自同版本 SqPack 的 ActionTimeline、TMAL → TMAC → TMTR → C010 链和命名 PAP 记录。帧号为 30 Hz 的 TMB 时间，窗口含起点、排除终点。三个样本的下列轨道均属于 actor 2，均无条件脚本。

| ActionTimeline / TMB | 轨道 / 命令 | 时间窗 | PAP 记录、动作线 | C010 源帧 |
| --- | --- | --- | --- | --- |
| 284 · fishing/hooking | 5 / 11 | [10,42) | nonresident/flash.pap · cfxf_flash · 17 | 0→1 |
| 同上 | 6 / 12 | [35,60) | resident/face.pap · cfxf_salute · 17 | 0→1 |
| 626 · speak/whisper_short | 5 / 9 | [0,16) | resident/face.pap · cfxl_lip_wis2 · 19 | 0→10 |
| 同上 | 6 / 10 | [8,24) | 同一条口型记录 · 19 | 0→10 |
| 5743 · event/event_bt_cookie_ryne | 8 / 34 | [341,780) | nonresident/laugh_cl.pap · cfxf_laugh_cl · 17 | 0→1 |
| 同上 | 9 / 35 | [369,380) | resident/face.pap · cfxl_lip_sho2 · 19 | 0→10 |

三份最小输入仅保留原始命令链、PAP 和 SKLB 路径及源帧，可以用本地游戏包运行。284 的完整导出还包含两个相邻的身体窗口，均使用 `bt_fsh_emp/fishing/hooking.pap` 中的 `cblm_hook_fs`。626 的身体、胸部记录以及 5743 的部分身体、进食记录在该角色配置中未解析，这两项验收只使用表中已解析的面部片段。[钓鱼](../../../tests/fixtures/face/hooking.json) · [低语](../../../tests/fixtures/face/whisper.json) · [吃饼干](../../../tests/fixtures/face/cookie.json)

## 动作线、权重与适用边界

PAP 的 40 字节记录在偏移 32 保存 16 位类型，偏移 34 保存 Havok 绑定索引。实包 `chara/xls/animation/MotionLineTable.mlt` 将 `^cfxf_`、`^cfxb_`、`^cfxl_` 分别列为 17、18、19。上述记录的类型与相应动作线相符，Havok 绑定的 `blend_hint` 均为 1，骨映射指向该脸部骨架。两条低语命令虽共用字节和解码资源，各自有独立时钟。C010 payload 偏移 12 的时间控制字节为 1 时，16 和 20 的浮点数指定源起止帧。播放器使用 PAP 样条的帧间隔换算时间，C002 裁剪保留原片段的时间原点。[PAP 记录定义](https://github.com/0ceal0t/Dalamud-VFXEditor/blob/49012104303caae373ac4b37b385a3affedca472/VFXEditor/Formats/PapFormat/PapAnimation.cs) · [C010 字段定义](https://github.com/0ceal0t/Dalamud-VFXEditor/blob/49012104303caae373ac4b37b385a3affedca472/VFXEditor/Formats/TmbFormat/Entries/C010.cs)

同版本 Win64 客户端的静态检查给出了交接函数。下列均为映像基址 `0x140000000` 下的 VA。

- `0x1418d3463–0x1418d34ab` 的有序交接分支计算前一窗口结束减去后一窗口开始，检查进入时刻及标志。另一分支经 `0x1405f62b0` 查询组间过渡。MotionTimeline 行 391、413 属于组 21，行 452 属于组 35。在 MotionTimelineBlendTable，行 54/55 提供 21←0/2 的 5/10 帧，行 84/85 提供 35←0/2 的 3/10 帧。这两组都没有同组到同组条目。
- `0x1418d3743` 把正时长传给混合节点。虚表槽 `0x141942710` 将进度置零，并选择模式 1。函数表 `0x1428cda18` 的模式 1 进入 `0x1419429e0`，以经过帧数 / 时长推进进度。它在 `0x1419457b0` 计算 `g = u²(3−2u)`。在 `0x1419426ad–0x1419426dc`，新、旧子节点分别收到 `parentWeight × g` 和 `parentWeight × (1−g)`。控制器 `SetWeight` 在 `0x1401ff9a0` 写 Havok 控制权重。[控制器签名](https://github.com/aers/FFXIVClientStructs/blob/47f28fcb932d909dea87a03537b1c892081b3d7e/FFXIVClientStructs/FFXIV/Client/Graphics/Animation/AnimationControllerHandle.cs)
- 在 284 的预览中，`u = (帧−35)/7`。第 35 帧新轨权重为 0，第 38 帧为 135/343，第 41 帧为 324/343，第 42 帧只剩新轨。每条动作线独立分配权重。跨线的活动记录按线号升序叠在角色当前局部脸部姿态上，随后一次计算世界矩阵。平移和缩放从增量单位变换线性插值，旋转用最短弧归一化线性插值。身体、武器锚点和常驻脸部姿态使用各自原有的采样路径。

静态代码确认了上述交接分支、曲线和互补系数。三个样本缺少实机逐帧控制器或骨矩阵录制，故具体走到哪个条件分支、跨线加法顺序、旋转插值内核仍是预览的推断。重合起点时同线后列命令优先。多条同线重叠时，新轨按互补权重衰减当前的较早活动分支，内含窗口退出后重新采样仍活动的窗口。这些拓扑、特殊 C010 标志、组间默认缓入缓出和超出本次三组片段的骨架需要各自的实机对照。

## 骨与画面

以原始 PAP 绑定独立取样，在局部矩阵中从父节点向上组合，再与生产运行时的 80 个蒙皮矩阵逐一比较，最大允许分量误差为 `5e-5`。钓鱼第 38 帧按局部增量非恒等阈值 `1e-5` 计，4 根骨仅由 flash 移动（含 `j_f_ago`），3 根仅由 salute 移动（含 `j_f_dago`），59 根两者都动（含 `j_f_mayu_l`）。表中是生产蒙皮矩阵分量。下表和截图取自 `9451309`，像素数来自 256×256 RGBA 同帧、同相机、同身体 PAP 的对照。整合源码 `a219cc9` 复跑第 38 帧分别相差 760／588／678 个像素，重播与倒回仍相同。[整合运行记录](../integrated/README.md)

| 钓鱼帧 | 下颌平移 Z | 下颌 Y 轴的 Z 分量 | 左眉平移 X | 合成与身体 / 单 flash / 单 salute 不同的像素 |
| ---: | ---: | ---: | ---: | --- |
| 9 | 0 | 0 | 0 | 0 / 0 / 0 |
| 34 | −0.094661 | 0.058699 | −0.069580 | 560 / 0 / 560 |
| 35 | −0.094661 | 0.058699 | −0.069580 | 611 / 0 / 635 |
| 38 | −0.057444 | 0.035609 | −0.044839 | 762 / 592 / 682 |
| 41 | −0.005250 | 0.003253 | −0.010176 | 962 / 1014 / 363 |
| 42 | 0 | 0 | −0.006691 | 994 / 994 / 0 |
| 60 | 0 | 0 | 0 | 0 / 0 / 0 |

![钓鱼第 34、38、42 帧。前四列为相同裁剪的实际渲染，后两列为与对应单轨的 RGB 绝对差放大四倍](facial-overlap.png)

低语第 12 帧的两条记录各占 0.5，源帧分别为 7.5 和 2.5，下颌的平移 Z 为 −0.064624。第 16 帧首条退出，第二条单独取源帧 5，得到 −0.025639。第 24 帧复位。5743 在第 374 帧同时移动下颌（平移 Z −0.090881）与左眉（平移 X −0.045742）。第 380 帧短口型退出，下颌复位，左眉保持 −0.045742，直至第 780 帧长表情退出。另有一个受 C002 裁剪且循环的最小输入，用来检查源时间、不同线的叠加和未启用条件轨的跳过。逐帧例数和完整矩阵断言见原始 PAP 对照 `src/scene/actor/face/tests.rs`。

原生 GPU 验收对四种输入比较了手部世界矩阵，身体在动且同帧结果完全相同。重播和倒回第 38 帧均得到相同 RGBA。Chromium 158.0.8127.88 / WebGPU 上，实际 SDK 通过场景载入、单轨比较、向后定位、重播、混合动作循环时长、C002 面板范围和纯脸部结束帧断言。图像由预览器生成。原生画面对照 `tests/support/facial_overlap.rs` · 浏览器入口 `tools/action/verify-facial-overlap.html`

本次运行通过 618 项默认库测试，49 项按仓库配置跳过。时间线与条件轨测试共 8 项通过、2 项按配置跳过。另行运行的实包骨矩阵和原生 GPU 测试均通过，浏览器页返回 `Passed`。

## 复验

在仓库的开发环境中设置 `XIV_GAME_DIR` 为含 `sqpack/` 的游戏目录。以下命令只向新建的私有目录写入游戏文件和构建产物。

```sh
out=$(mktemp -d)
export CARGO_TARGET_DIR="$out/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
mkdir -p "$out/www/fixtures/objects" "$out/www/tools/action"
fixtures="$out/www/fixtures"
cargo build --locked --manifest-path tools/action/Cargo.toml
pack="$CARGO_TARGET_DIR/debug/icexiv-action"
"$pack" --pack "$XIV_GAME_DIR/sqpack" --timeline 284 "$fixtures/objects" --actor 101 --face 2 --weapon-style bt_fsh_emp > "$fixtures/hooking.json"
"$pack" --pack "$XIV_GAME_DIR/sqpack" --timeline 626 "$fixtures/objects" --actor 101 --face 2 > "$fixtures/whisper.json"
"$pack" --pack "$XIV_GAME_DIR/sqpack" --timeline 5743 "$fixtures/objects" --actor 101 --face 2 > "$fixtures/cookie.json"
cargo run --locked --example export_actor -- "$XIV_GAME_DIR" "$fixtures/objects" examples/c0101-actor.json > "$fixtures/actor.json"
cargo test --locked --lib retail_additive_windows -- --ignored --nocapture
FACE_CAPTURE_DIR="$out/png" cargo test --locked --test actor -- --ignored --nocapture
cargo test --locked --test timeline --test track_conditions
cargo check --locked --features assembly-audit --bin icexiv-item-audit

cargo build --locked --lib --target wasm32-unknown-unknown
wasm-bindgen --target web --out-dir "$out/www/pkg" "$CARGO_TARGET_DIR/wasm32-unknown-unknown/debug/icexiv_renderer.wasm"
cp web/*.js "$out/www/pkg/"
cp tools/action/{browser-fixtures.js,verify-facial-overlap.html} "$out/www/tools/action/"
python -m http.server --bind 127.0.0.1 --directory "$out/www" 0
```

用支持 WebGPU 的浏览器打开终端所示端口的 `/tools/action/verify-facial-overlap.html?fixtures=/fixtures/`。页面的 `window.ready` 完成后显示 `Passed`。原生测试会打印矩阵分量与像素差，并可选写出未裁剪的四组 PNG。像素统计依 GPU 栅格化而变化，测试断言相同帧相等、不同帧与控制组可区分。

### SHA-256

| 同版本输入 | SHA-256 |
| --- | --- |
| ffxiv_dx11.exe | `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4` |
| MotionLineTable.mlt | `35c0c5dd29336a31f7fc4d0a7e5e758fd05ced0c354efa7f551db0dd1e9abe13` |
| fishing/hooking.tmb | `b34f98c87d9c0f70fcdbc211b45a862ba41732f05387edab43c3218f7ec40756` |
| speak/whisper_short.tmb | `a43eee8f737fd306b5f3615b0e2dfa3ba08fbde1999ed16e1194b0328368a880` |
| event/event_bt_cookie_ryne.tmb | `3c3bb2fbd2a24cf52bf8e00fdc2d489d1bf5cc0dd24696fcf56d5b83535b55d6` |
| skl_c0101f0002.sklb | `d7a1f2598b4fc0cd58156380c499d4542a56fc37520faffc6303a24c0e0eeacc` |
| flash.pap | `9b0e697f067a752812603faac42103ff12bb356c5ba29d3fc67fda98bf8539c8` |
| face.pap | `6e6f48805c2dc262044f519502795b1654f53d7ef55d1482eeaa5a9d1d7335b3` |
| laugh_cl.pap | `d72b3b20f14163185fd9e8b2785ab14c6047f889378f7cceb1f36126298d2ede` |
| bt_fsh_emp/fishing/hooking.pap | `f5384953cec648c55a073fd83d82841cf95ce634179cd6e6c589e2b0c6fdc6e5` |
