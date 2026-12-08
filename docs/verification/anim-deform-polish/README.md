# 动作边界与跨种族装备对照

游戏包版本 `2026.11.25.0000.0000`。两组画面使用同一游戏目录、相机、材质和 NVIDIA GeForce RTX 4070 Ti SUPER（Vulkan，驱动 620.73.04）。上排是 `7181c76`，下排是本次改动。时间线帧率为 30 Hz。画面取自渲染器，未采集客户端逐帧画面。

## C012 · 管理器释放

原包 ActionTimeline 3829 的命令 13，标志 1，生成 `cmab_shoot1c.avfx`。第 2 帧采样后提前结束命令，第 3 帧外部实例仍能绘制，第 4 帧模拟管理器返回可回收。两版第 2、3 帧逐像素相同，第 4 帧有 207,746 个像素变化（原图 512×512）。自然结束另测了第 31 帧脱离、第 32 帧等待、第 33 帧释放。

![3829 绑定、脱离和管理器回收](controller-c012.png)

基线默认测试在 `tests/c012_controller.rs:142` 得到 Detached，期望 Released。管理器能根据句柄状态决定回收，旧实现额外要求 AVFX 执行文档终止指令，测试夹具没有该指令。现在宿主查询结果直接决定回收；未提供查询时，直接调度 END 或终止文档的 KILL 的触发轨可等到尾段完成。间接触发链或多个 Scheduler 的实际就绪时刻可以由宿主给出。粗步进跨过整条外部命令会补算出生与脱离。原包与合成测试同时覆盖重复结束、旧命令句柄失效及重放。

## C010 · 两条表情交接时加入口型

原包 5748 的 smile 与 blush 在第 140–159 帧交接，第一条短口型在第 151 帧进入。MotionTimeline 的动作组 21 和 35 在 MotionTimelineBlendTable 中分别有 5 帧和 3 帧的中性过渡。每条 PAP 动作线独立调权，重叠片段之间沿用互补平滑曲线，离开所有重叠片段时用同一时长回到中性。倒拖回第 152 帧得到相同像素。

![5748 第 151、152、155 帧及放大的脸部像素差](facial-c010.png)

第 152 帧新口型权重为 7/27，第 155 帧已达全权重，与基线图相同。第 152 帧有 2,097 个像素变化。284、626、5743 还以原始 PAP 独立采样核对了 80 根骨的蒙皮矩阵。特殊动作组、客户端退出分支与跨线优先级仍缺逐帧实机控制器对照。

## PBD / EQDP · 同一件额饰

e0149 头部槽位在拉拉菲尔男 c1101 与鲁加男 c0901 均借用 `c0101e0149_met.mdl`。基线按两副骨架的绑定姿态差移动额饰，鲁加额饰几乎完全陷入头部。PBD 变形后额饰贴在两族额前，中央装饰和两侧花纹均可辨认。图中每列的上下两帧采用同一裁剪。

![拉拉菲尔与鲁加穿戴同一 c0101 额饰](eqdp-pbd.png)

用锁定的 icexiv-data@eab4984 解码了装备、配饰的独立 EQDP 位表和 human.pbd 主表。实包单测独立计算了 c0101 左上臂一点到 c1101、0901、0701、1301、1401、1801 的结果，包含经 c0201 的两步乘积。PBD SHA-256 为 `1554d92ddc14be5610eab20f6235a5f1b85b8440ada6fc0449475214f162c27c`。EPBD 外观选择参数尚未接入。顶点按绑定姿态离线烘焙，在多骨强弯曲姿势下仍可能和逐影响骨施加 PBD 有差异。

另试穿 e0084 躯干，强制套在鲁加上仍可见肩颈穿插；尚未核实该套装的游戏内穿戴资格。此样本仅记录剩余限制。

## 复验

设置 `XIV_GAME_DIR` 为含 `sqpack/` 的目录。`polish_capture` 使用导出清单与原包直接生成 512×512 PNG；将同一示例复制到基线即可重拍上排。

```sh
out=$(mktemp -d)
mkdir -p "$out/objects"
for id in 5748 3829; do
  nix develop --command cargo run --locked --manifest-path tools/action/Cargo.toml -- \
    --pack "$XIV_GAME_DIR/sqpack" --timeline "$id" "$out/objects" --actor 101 --face 2 > "$out/$id.json"
done
nix develop --command cargo run --locked --example polish_capture -- "$out" "$out/frames"
nix develop --command cargo test --locked --test c012_controller -- --include-ignored
nix develop --command cargo test --locked --lib retail_additive_windows -- --ignored
nix develop --command cargo test --locked --lib retail_prebone_geometry -- --ignored
nix develop --command cargo test --locked --lib probe_e6016_race_variants_and_eqdp -- --ignored
```

默认 `cargo test --locked` 通过 651 项。显式 `--workspace` 通过 1,822 项；再启用 `--features gpu-tests`、设置 `XIV_ALLOW_GPU_TESTS=1` 后通过 1,826 项，三次均为 0 失败。另行运行了原包控制器、面部骨矩阵、装备与配饰 EQDP、PBD 及真实角色 GPU 测试。`wasm32-unknown-unknown --lib` 检查、能力树生成校验、Python 和 Node 能力树测试均通过。本机的全局 mold 链接配置引用 glibc 2.44，原生测试在 Nix 开发环境中用宿主 glibc 2.44 的动态加载器启动。
