# ENVB 色彩分级、景深与时间抗锯齿

RTX 4070 Ti SUPER，Vulkan，NVIDIA 620.73.04。各列都是固定机位下的 768 × 768 sRGB 输出，1× MSAA。前景是穿戴装备 #7540 的 c0101，姿态取自原包 idle.pap 的 750 ms；背景为室内家具模型 1503。左列关闭该项，右列只打开该项。

## 天气分级

上下两排分别使用利姆萨 s1t1.lvb 环境 0、owner 1 和 7，时间均为 06:01。同排光照、天空、雾保持一致。owner 1 开启 LUT 后，整帧平均红通道增加 14.0、蓝通道减少 5.8；owner 7 的蓝通道增加 13.0、红通道增加 2.5（8 位 RGB）。

![两种天气各自的原图与 LUT 分级](weather.png)

锁定版 icexiv-data@eab4984 解码轨道 0 的光色、环境饱和度及轨道 9 的适应速率、adapted_luminance_wxy 和 tone_map_yx。预览用主光色、环境饱和度以及 W、Y 两个标量构造 32³ 显示线性 RGB LUT；映射公式属于渲染器，未验证与客户端调色曲线等价。宿主可提供 2³ 至 64³ 的 RGB8 方格，红轴变化最快。Bloom 与 PBR Neutral 完成后，按 texel 中心做三线性采样，再合成自定义背景及编码 sRGB。

## 景深

焦平面距相机 3.411 场景单位，清晰带半宽 0.35。32 点圆盘采样以像素自己的主深度计算带符号的弥散圆，再按采样点的弥散圆剔除跨焦层的贡献。在原帧中，角色区域 (145,190)–(278,493) 的 RGB 完全相同；家具区域 (455,210)–(650,381) 的水平相邻像素差 RMS 从 16.0 降到 3.5（三通道各自计算后取平均）。主深度未写入的透明层沿用后方表面的焦深。

![前景保持清晰，背景晶体虚化](focus.png)

## 时间抗锯齿

右图积累静止姿态 32 帧。场景按 16 相 Halton(2,3) 序列偏移投影，历史颜色使用稳定像素网格的前后 VP 和主深度重投影，Catmull–Rom 重采样后以当前 3×3 邻域夹紧。历史权重从零渐增至 0.9。resize、场景切换、TAA 关闭、镜头跳切与显式重置都会丢弃旧历史。快速蒙皮动作与无深度写入的粒子仍可能拖影。

![单帧与 32 帧时间累积](temporal.png)

![肩部轮廓与衣领，原像素最近邻放大五倍](edges.png)

以同机 1536 × 1536 无 AA 帧经 2×2 像素平均为参考，肩部裁区 (185,238)–(272,300) 的平均 RGB 绝对误差从 2.29 降到 1.81，整帧从 0.94 降到 0.77。

## 启用、复跑与基线

三个效果均默认关闭。Rust 单帧可设 `ModelRenderOptions::{color_grade_strength, depth_of_field, taa_enabled}`，并用 `Scene::set_weather` 传入 `WorldEnvironment::sample`。Rust 和 Web 的持久设置 ID 为 `colorGradeStrength`（0–1）、`dofEnabled` 和 `taaEnabled`。宿主可通过 `set_color_lut` / `setColorLut` 替换天气 LUT，通过 `set_depth_of_field` / `setDepthOfField` 设置焦平面、焦深范围及近远模糊半径。

```sh
nix develop --command cargo run --locked --example game_post_fx -- "$XIV_GAME_DIR" /tmp/game-post-fx
nix develop --command env XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests --lib at_webgpu_ -- --ignored
```

时域与景深位于 AVFX 屏幕滤镜之后、Bloom 之前，独立绑定组最多采样三张纹理。分级合成额外绑定一个 3D LUT。RTX 回归将采样纹理、采样器都限为 16，覆盖 1×/4× MSAA、三种视口（含 1×1）及八种开关组合。

同机分别从 7181c76 与本分支构建 shadows_ssao，角色棚拍和家具两种天气的九张 PNG 均逐字节相同。WASM 已通过目标编译检查。两种完整 workspace 测试均仅有 C012 的 detached_controller_queues_one_trigger_and_outlives_its_command 失败；独立构建 7181c76 重现相同断言（实际 Detached，期望 Released）。
