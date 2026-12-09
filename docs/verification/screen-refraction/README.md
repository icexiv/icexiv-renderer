# 屏幕空间背景抓帧折射（`characterglass` 与 `water / river`）

Win32 原包版本为 `2026.11.25.0000.0000`。在 NVIDIA GeForce RTX 4070 Ti SUPER（Vulkan 驱动 `620.73.04`，强制 WebGPU 16 采样纹理 / 16 采样器上限）上，使用同一份 `examples/screen_refraction_probe.rs` 分别在 **1× MSAA**（上图）与 **4× MSAA**（下图）下对照基线 `e0a0547` 与本分支。每行三列依次为：修前（无折射扭曲）、修后（抓帧折射扭曲）、逐通道绝对 RGB 差放大 6 倍。每帧 512 × 512，差异计数基于放大前的 sRGB8。

| 原包样本 | 材质族与关键参数 | 1× MSAA 改变像素（≥1 / ≥8 / 最大差） | 4× MSAA 改变像素（≥1 / ≥8 / 最大差） | 观察 |
| --- | --- | ---: | ---: | --- |
| [眼镜 e6259 + 棋盘背景](glass-e6259-checker.png) | `characterglass.shpk`，`g_GlassIOR = 1.5`，`g_GlassThicknessMax = 0.01` | 5,899 / 4,179 / 171 | 6,070 / 4,266 / 169 | 红蓝米色格线进入双侧曲面镜片后出现清晰折射错位，镜框与镜片外像素完全不变、无前景漏色。 |
| [眼镜 e6259 + 角色头部](glass-e6259-face.png) | `characterglass.shpk` 佩戴于 `c0101f0001_fac.mdl` | 27,484 / 14,292 / 208 | 27,719 / 14,506 / 208 | 镜片后双眼、眼睑与颊部轮廓随曲面法线与折射率偏移，鼻梁与黑色镜框边缘零漏色。 |
| [学者帽镜片 e0133 + 棋盘背景](glass-e0133-checker.png) | `characterglass.shpk`，`g_GlassIOR = 1.5`，`g_GlassThicknessMax = 0.01` | 545 / 376 / 176 | 644 / 406 / 167 | 两片圆形镜片内的格线发生清晰偏移，学士帽、流苏与金色镜圈像素零变化。 |
| [r2d2 建筑水池](water-r2d2.png) | `water.shpk`（`Depth` 模式，`r2d2_a0_stc58.mdl`） | 18,659 / 18,614 / 150 | 18,942 / 18,892 / 147 | 水下石砖缝随动态水波实时扭曲，前景直立石柱经深度掩码完全防穿帮，屋顶与台基零变化。 |
| [庭院小溪 #40675](water-stream.png) | `water.shpk` + `river.shpk`（`gar_b0_m0289.mdl`） | 32,800 / 32,540 / 100 | 33,254 / 32,814 / 100 | 河道与水池下方石床随流动波纹折射并按实时水深吸收，白浪与岸边透明自然衔接。 |

## 原包参数核对与管线设计

- **原包 DXBC 核对**：
  - `characterglass.shpk`（`PS[1]`）：以 `1.0 / g_GlassIOR`（`cb0[15].z`）计算 Snell 折射光线、沿 `g_GlassThicknessMax`（`cb0[15].w`）推进并投影采样背景颜色（`g_SamplerFinalColor`），用场景深度比对拒绝前景遮挡像素。
  - `water.shpk`（`PS[2]`）与 `river.shpk`（`PS[10]`）：统一以水体折射率 `eta = 0.75`（IOR = 4/3）按动态波纹法线折射，按水深缩放位移采样抓帧背景（`g_SamplerRefractionMap`），拒绝水面以上前景像素后叠乘 `g_RefractionColor` 并按水深吸收过渡到 `g_WaterDeepColor`。
- **抓帧管线与 WebGPU 约束**：
  - 仅当本帧可见批次包含 `Final` 模式下的 `characterglass` 或 `water/river` 时触发抓帧（无折射物体时零分配、零拷贝、零额外 resolve）。
  - 在 `Opaque + Cutout`（及 `VerticalFog`）完成后、进入透明/玻璃通道前，将单采样 HDR 颜色（4× MSAA 先由硬件 resolve 至 `post.scene_texture`）拷贝到 `Rgba16Float` 只读存储纹理，并用单三角形全屏 pass 将场景深度（4× MSAA 取 4 样本最小深度以保守拒绝前景轮廓像素）解析到 `R32Float` 只读存储纹理。
  - 抓帧颜色与深度绑定在 Group 0（`@binding(3)` / `@binding(4)`）的只读存储纹理，使 `model.wgsl` 保持 **16 个采样纹理、16 个采样器、4 个 Bind Group、≤ 15 阶段间变量、3 个存储纹理（≤ WebGPU 下限 4）**，全部 12 份 WGSL 通过 Naga 与 Chromium Dawn/Tint 校验。
  - 折射采样使用深度感知 4-tap 双线性滤波（任何浅于折射表面的 texel 权重归零，全遮挡时回退当前像素），并随视口 resize 复用管线、仅重建尺寸相关快照目标。

## 复现

```sh
export XIV_GAME_DIR=/path/to/game
cargo run --locked --example screen_refraction_probe -- "$XIV_GAME_DIR" /tmp/refract_1x 1
cargo run --locked --example screen_refraction_probe -- "$XIV_GAME_DIR" /tmp/refract_4x 4
XIV_ALLOW_GPU_TESTS=1 cargo test --locked --lib --features gpu-tests refraction::tests -- --include-ignored
```
