# TMB 演员视觉命令

本地 Win32 原包，NVIDIA GeForce RTX 4070 Ti SUPER，Vulkan，384 × 384。每张图从左到右是同一相机下的三个时间点。场景保持静止姿势，只播放导入清单的视觉命令。每组最后倒拖到第一帧，逐字节比较 RGBA。

| 命令 | SqPack 索引哈希 | 演员与原包时间单位 | 画面 |
|---|---|---|---|
| C094 | `171788b69cf3c089` | m0237 出场，15 / 19 / 22 | 从完全透明经过半透明到完整轮廓。 [帧对照](C094.png) |
| C093 | `d6226f99b7539106` | c0101，Shipuu，41 / 46 / 57 | 白色乘数过渡到 (2.25, 3, 1.5, 1)，再恢复原色。 [帧对照](C093.png) |
| C117 | `18ac9a022a17f9e6` | m0049 跨步，2 / 12 / 22 | 曲线 10 让面向画面左边的演员前进。 [帧对照](C117.png) |
| C177 | `2781cbb88a33b8b6` | c0101，后跳，0 / 11 / 21 | 曲线 25 让演员后退。 [帧对照](C177.png) |
| C202 | `a311b5f754134ff9` | m0899，24 / 25 / 52 | 第 25 单位隐藏带 C 标记的球，第 52 单位恢复 D 部件；后者在这个机位只改变 288 个像素。 [帧对照](C202.png) |
| C031 | `3ba49a0cfde389a7` | KillShot，0 / 1 / 16 / 0 | 第 1 单位派发目标 0、动画 17，第 16 单位子动画时间为 0.5 秒，倒拖到开头恢复空列表。 |

## 时间轴与宿主

时钟为每秒 30 个原包时间单位。演员整体颜色在线性空间逐分量插值，透明度复用屏幕空间 Bayer 覆盖率。相同通道由最后启动的命令接管，同一时间按导入顺序处理。子时间线受外层调用窗口限制。C117 / C177 的数值用作模型局部 Z 轴位移，父子变换、骨骼挂点和绑定到这些实体的特效随之移动。这两个样本的曲线都从 0 到 1，游戏实际移动距离仍需客户端对照。

C031 的宿主通过 Rust `ActionPlayer::visit_weapon_animations(seconds, callback)` 或 Web `entityState(entity).weaponAnimations` 读取每个目标当前的动画。用 occurrence 辨认同一命令，按 localSeconds 定位子动画，目标消失时恢复基础姿势。武器、召唤物实体和对应动画资源由宿主提供。

## 复现

从仓库根目录运行，`XIV_GAME_DIR` 指向包含 `sqpack` 的游戏目录。提取脚本用上表哈希定位原包，另读 C002 引用的 `battle/ability_end.tmb`。本地文件用命令号命名，便于逐份导入。

```sh
export XIV_GAME_DIR=/path/to/game
samples=$(mktemp -d)
python3 tools/action/extract-visual-samples.py "$XIV_GAME_DIR/sqpack" "$samples"
for tag in C094 C093 C117 C177 C202 C031; do
  nix develop --command cargo run --quiet --locked --manifest-path tools/action/Cargo.toml -- \
    "$samples" "$tag.tmb" --clips > "$samples/$tag.json"
done
nix develop --command cargo run --locked --example tmb_frames -- "$samples" "$samples/frames"
```
