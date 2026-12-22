# 庭院植物波纹、水面镜像与白银乡夜空

国服 Windows 包 `2026.11.25.0000.0000`。原生图像来自 RTX 4070 Ti SUPER、Vulkan、驱动 620.85.02。每幅图从左到右为基准帧、实验帧、RGB 绝对差放大 8 倍。每帧 384 × 384，变化像素按任一 RGB 通道至少相差 1 计数。浏览器编译另用 headless Chromium 的 Dawn/Tint，适配器报告 SwiftShader。

## bgprop 的波场输入

`shader/sm5/shpk/bgprop.shpk` 的 SHA-256 为 `c70944a1a30d15c05e7ca63eb759399bf1634cc9cb924043102a76d33fa4b98b`。用国服包的 SHPK 程序目录定位 VS，跳过 8 字节的 VS 前缀，将 DXBC 交给 vkd3d-compiler 2.2，参数为 `-x dxbc-tpf -b d3d-asm --formatting=+signatures`。

在本目录运行 `python3 inspect_bgprop.py /path/to/bgprop.shpk --compiler vkd3d-compiler` 可用[检查脚本](inspect_bgprop.py)复核哈希、常量与程序绑定，并打印两份 VS 汇编。70 个 VS 中有 30 个使用当前波场。

| 程序 | DXBC 起点 / 长度 | 读点 |
|---|---|---|
| VS14 | 689872 / 4416 | 节点 12 的 pass e412a2d4，场景键 e5d84bef 从 d58b99e1 切到 e5038d76，读 COLOR1.x |
| VS18 | 708348 / 5220 | v4.x 控制位置偏移，法线和切线基仍按原始实例矩阵变换 |
| VS19–23 | 713576 起 | 同时绑定 g_WavingParam 与 g_DynamicWaveCompostInfo |
| VS28–31 | 757800 起 | 另取历史波场，预览未重建速度输出 |

VS14 的 cb0 为材质、cb1 为相机、cb2 为实例、cb3 为波场。cb0[21].y 对应 0xd67f62c8（默认 1），cb0[21].z 对应 0x12f6ab51（默认 3）。采样点取实例原点到世界顶点的线性插值，系数为前者。相机相对坐标还原后按 cb3[0].xz 和 w 映射到场内 UV。为复用场景只读存储缓冲，预览在顶点阶段对 RG 方阵做钳位双线性采样，等价于该寻址条件下的 mip 0。

```text
v = g_SamplerDynamicWave(uv).rg
q = saturate(length(v) / cb3[2].w)
a = (1 - (1 - q)^2) * 1.04719758
xz = sin(a) * v / (length(v) + 0.00001)
delta = (xz.x, cos(a) - 1, xz.y) * COLOR1.r * length(world.rowY.xyz) * cb0[21].z
```

VS14 没有内置时间频率。宿主用 `ModelRenderContext::set_dynamic_wave` 提交当前场，空切片关闭。场景内的 bgprop 共用本次输入的两个材质标量。未采集客户端逐实例选程、动态场演化或非默认材质覆写。原有 [BG VS11 风动](../bg-noise-env-shaders/README.md) 仍独立接受风向与相位。

样本为 `bgcommon/hou/outdoor/general/0117/bgparts/gar_b0_m0117.mdl`，同目录树 `material/gar_b0_m0117_0a.mtrl` 确含这两个值与 bgprop。保留原始顶点色。测试在 8 × 8 受控场上使用相位 0 和 π，半径 5，饱和阈值 1。移除场后逐字节恢复静止帧。该对照验证置换响应，无法证明客户端在这个庭院道具上实际启用了场景键。

![道具两相位与放大差值](prop-phases.png)

## 透明与粒子镜像

沿用[单主平面快照](../skin-sss-and-water-planar/README.md)。镜像先写不透明和镂空深度，再按反射视向及蒙皮后的三角形中心排序普通透明批次，单独上传索引流。水体与角色遮挡乘色批次排除。AVFX 对镜像视向重新排文档顺序，复用实例、贴图与混合模式，单采样管线按需创建。水面高度在深度偏移前算出并随法线 UV 的第三分量插值。曾用偏移后的深度反推位置，导致水下 Powder 错亮 922 个像素，改后 1× 和 4× 的水下差异均为零。

对照用受控水池、暗色池底、e6242 变体 1 的 c0101 `charactertransparency.shpk` 薄纱，以及 `vfx/ws/wax_ws_s15/eff/wax_ws_s15c3x.avfx` 在 1 秒的首个 Powder 和对应 ATEX。复制 12 个发光样本作环形排布，统一位置、大小与父基底，保留颜色、深度偏移和加法混合。分别将纱衣与粒子置于 y = 1.05 和 −0.65。关闭镜像时两组均与空池逐字节相同。开启后先比较空池与纱衣，再比较纱衣与纱衣加粒子。屏幕拷贝、投影贴花、软粒子深度淡出、多高度及陡斜河道仍有边界。主相机另有原包 r2d2 水池与庭院 0289 小溪回归。

![4× 薄纱](gauze-4x.png)
![4× 叠加发光粒子](avfx-4x.png)

## 原包天空与世界坐标采样

白银乡 TerritoryType 641，`bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb` 引用 0、环境 0，指向 `bgcommon/env/global/ffxiv_genv/genv_est_e1/genv_e1_hou/genv_e1h1.envb`。Unix 秒 1400 的普通 owner 为 4。用 `RegionWeather::environment(source, Some(1))` 强制碧空，传 None 恢复预报，事件来源由宿主确定。

按原包路径和目录哈希核对，`bgcommon/nature/cloud/texture/cloud_001.tex` 至 `cloud_030.tex` 有 30 份顶云候选。轨 2 的 primary、secondary 在碧空样本为 [0, 19]，分别按顶云与侧云解释。核图发现 `cloud_019.tex` 是棋盘格占位，侧云使用 `bgcommon/nature/cloud/texture/cloudside_019.tex` 的 alpha。轨 12 提供三层强度，未确认独立星图索引。解码 `bgcommon/nature/star/texture/star0.tex` 到 `star3.tex` 可见稀疏星点、1024 × 512 银河图、颜色查找图和星芒。本次取 star1，月面来自 `bgcommon/nature/moon/texture/moon.tex`。轨 0 月光亮度按 (1 + cos θ) / 2 调制，月面按球面明暗分界着色。θ 由 `WeatherLighting::with_moon_phase` 输入，0 为满月。未证实客户端月历与投影参数。

将采样结果交给 `ModelRenderContext::load_weather_sky` 或异步版本，再以同一 weather 绘制。只在层索引变化时重载，缺资源或无匹配索引时保留程序化天空。天空层切换取较近的键，强度插值。尚未做双套云图跨天气交叉淡化或高频实时反射。

![白昼云层](cloud.png)
![晴夜星空](stars.png)
![满月到 2 弧度](phase.png)

`WorldEnvironment::sample_at` 按采样点到盒子最近面的内部距离，以 smoothstep 计算权重，重叠总权重大于 1 时归一化，其余由全局 SH 补足。测试盒中心 x 为 −1、1，半尺寸和衰减距离均为 2。世界采样点依次为 −1、0、1。先用 owner 4、7 的 LVB 环境，再用 [AMB 清单](../world-env-and-skinned-sort/amb-inventory.csv) 的 `ffxiv/020000.win32.dat0` 偏移 7090552576 和 7091974784、局部槽 1。逐系数验证中点各占一半，x = 3 恢复全局值。测试布局为受控输入，尚未自动解析地图探针体积。每次采样输出一组场景 SH，不支持同一帧逐像素跨区采样。

![局部 AMB 左侧到中点](amb-left.png)
![局部 AMB 中点到右侧](amb-right.png)

## 像素记录

| 对照 | 变化像素 | 差值 ≥ 8 | 峰值 |
|---|---:|---:|---:|
| [波场](prop-phases.png) | 34383 | 24770 | 136 |
| [薄纱 1×](gauze-1x.png) / [4×](gauze-4x.png) | 553 / 554 | 10 / 10 | 16 |
| [粒子 1×](avfx-1x.png) / [4×](avfx-4x.png) | 1767 / 1780 | 916 / 916 | 51 |
| 白昼 / 晴夜 | 142486 / 147454 | 127784 / 139364 | 139 / 246 |
| 月相 | 96340 | 40318 | 134 |
| [ENVB 左](probes-left.png) / [右](probes-right.png) | 147452 / 147454 | 97308 / 98832 | 21 / 25 |
| AMB 左 / 右 | 144658 / 144683 | 114090 / 115395 | 28 / 64 |

## 预算与复验

标准 model 模块按入口统计峰值为 15 sampled textures、6 samplers、2 storage textures、4 groups，表面输出 14 个位置。天空专用布局只用其中 4 个 2D 槽和 1 个采样器。波场复用 group 0 binding 2。vfx 模块共 14 sampled textures、10 samplers、0 storage textures、3 groups，顶点输出位置 0–13。#30690 单件测试在 1×/4× 断言波场与镜像粒子管线缓存容量为零，无天空纹理、天空管线、镜像或折射资源。

在本轨 Nix 开发环境内设置 XIV_GAME_DIR、XIV_ALLOW_GPU_TESTS=1，指定外置 CARGO_TARGET_DIR、TMPDIR 和 CARGO_PROFILE_DEV_DEBUG=0。将 XIV_OPTICS_IMAGES 指向空目录运行下列过滤测试可复现对照。

```sh
cargo test --locked --features gpu-tests --lib -- retail_bgprop_dynamic_field_phases retail_gauze_and_avfx_planar_clipping_1x_4x retail_cloud_stars_moon_and_probe_transition retail_30690_standalone_skips_diffusion_and_planar_passes --nocapture
```

### data.scene_env 整合建议

支持按世界坐标和宿主提供的包围盒混合局部 AMB 天气槽或 LVB 引用环境的九项球谐，支持显式事件天气 owner 覆写与恢复区域预报。探针体积、局部槽映射与事件来源仍需宿主提供，尚缺自动地图关联及逐像素跨区采样。
