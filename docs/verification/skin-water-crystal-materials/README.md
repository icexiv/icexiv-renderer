# 水下焦散与近场反射、面妆与皱纹、晶体环境旋转

取证使用国服 Win32 SqPack `2026.11.25.0000.0000`。各对照图从左到右为同机位的控制帧、启用帧、逐通道绝对差放大 8 倍。每帧 384×384，统计在放大前的 sRGB8 上进行，α 不计。GPU 为 RTX 4070 Ti SUPER，Vulkan 驱动 620.73.04。这里测量预览器对指定输入的响应。游戏客户端同机位 HDR 参考帧仍缺失。

## 水体

从原包程序表抽取 `water.shpk` PS2（DXBC 偏移 1658052）和 `river.shpk` PS10（406752），用 vkd3d-compiler 反汇编。777 个 water PS 中有 768 个声明 `g_SamplerCaustics`，79 个 river PS 中有 72 个。两份样本均在 LOD 0 采样 3D 纹理。

- Water 先以相机基底将背景位置投影到平面，再乘 0.28 并叠加 distortion。Z 坐标是 `32 * frac((0.25 * clock + 0.5 * noise) / 32)`，周期寻址。River 用两组平面基底、材质缩放、河道坐标与 distortion 得到 XY，Z 为 `32 * frac(0.0125 * clock)`。
- 体采样乘漫射光缓冲的亮度（0.29891、0.58661、0.11448），再乘 `1 − saturate(2 * depthRate * ΔviewZ)` 和约 100 世界单位内的平滑距离衰减。设所得值加一为 P，water 使用 `max(0.9 * P⁵ − 1, 0)`，river 使用 `max(0.5 * P⁶ − 1, 0)`。该增量乘材质 `g_CausticsPower`（0x7071F15D）与 WaterParameter[16].z，最后以 1 加增量乘水下颜色。water 的材质寄存器为 cb0[18].z，river 为 cb0[10].y。默认分别为 0.5、0.75。样本中 r2d2 水材质覆写为 0.1，#40675 的 0b/0d 分别为 0.5、0.25。
- 生产材质加载器自动随水材质解析 `common/graphics/texture/-caustics.tex`（L8、256×256×32、1 mip），每个模型复用同一索引，设备缓存按内容共享 D3 上传。抓帧 depth resolve 用逆视投影重建不透明接收面的世界坐标。在原深度目标的 Rg32Uint 两通道内同时保存原始深度位和两次独立的体采样（各 UNORM16）。4× MSAA 取最小深度，四点折射滤波对焦散和颜色使用同一前景拒绝权重。采样使用三线性、重复寻址。预览以世界 XZ 平面投影，使用场景主光与环境光估计水平接收面的入射光。独立 DXBC distortion/noise、河道局部投影和客户端每帧 WaterParameter 增益仍为近似。
- 近场反射在抓帧深度中沿反射射线最多推进 10 步，对第一次深度穿越做 5 次二分。重建的接收点须在水面以上且距离射线小于 2 个像素的估计世界足迹。命中颜色按原水面的菲涅尔权重混合。越界、背向或深度不连续时回退摄影棚或天气环境。单层抓帧无法覆盖屏外、遮挡后方及后绘透明物体。回归另以只有水下棋盘的场景验证两种 MSAA 下反射开关逐像素相同。
- model 的上限为 16 张 sampled texture、16 个 sampler、4 个绑定组、14 个阶段间变量（上限 15）。折射片元使用 3 张只读 storage texture。模块含其他入口时合计 4 张声明。独立 resolve 入口使用 1 张深度纹理、1 张 D3、1 个 sampler、1 个组。反射复用抓帧，焦散将原深度快照从 4 扩为 8 字节/像素，渲染目标数量不变。

| 原包样本、对照 | MSAA | 改变像素 | 至少一个通道差 ≥8 | 最大差 |
|---|---:|---:|---:|---:|
| [r2d2_a0_stc58 · 焦散 0.35 秒](pool-1x-0.png) | 1× | 10,313 | 0 | 7 |
| [r2d2_a0_stc58 · 焦散 1.75 秒](pool-1x-1.png) | 1× | 10,295 | 0 | 7 |
| [r2d2_a0_stc58 · 近场反射 0.35 秒](pool-1x-reflection.png) | 1× | 93 | 0 | 1 |
| [r2d2_a0_stc58 · 焦散 0.35 秒](pool-4x-0.png) | 4× | 10,284 | 0 | 7 |
| [r2d2_a0_stc58 · 焦散 1.75 秒](pool-4x-1.png) | 4× | 10,257 | 1 | 8 |
| [r2d2_a0_stc58 · 近场反射 0.35 秒](pool-4x-reflection.png) | 4× | 82 | 0 | 2 |
| [gar_b0_m0289 #40675 · 焦散 0.35 秒](stream-1x-0.png) | 1× | 18,028 | 12,254 | 51 |
| [gar_b0_m0289 #40675 · 焦散 1.75 秒](stream-1x-1.png) | 1× | 18,001 | 11,686 | 42 |
| [gar_b0_m0289 #40675 · 近场反射 0.35 秒](stream-1x-reflection.png) | 1× | 836 | 0 | 2 |
| [gar_b0_m0289 #40675 · 焦散 0.35 秒](stream-4x-0.png) | 4× | 17,654 | 12,169 | 51 |
| [gar_b0_m0289 #40675 · 焦散 1.75 秒](stream-4x-1.png) | 4× | 17,649 | 11,644 | 42 |
| [gar_b0_m0289 #40675 · 近场反射 0.35 秒](stream-4x-reflection.png) | 4× | 828 | 0 | 2 |

焦散对照只把控制帧的原包焦散强度置零。反射对照在焦散关闭时切换近场射线。两件样本的反射权重较低，约 82–836 个像素改变，峰值 1–2 色阶。

## 面妆、皱纹和散射

`skin.shpk` 的 384 个 PS 中，240 个声明面妆采样器。VS0 将四分量 TEXCOORD 原样传递，PS0 / PS14 使用后两个分量，按 `u' = u * Customize[2].w + Customize[3].w` 变换 U，保留 V。PS191 直接使用 zw。逐条核算全部 240 个采样指令的资源 swizzle 与目标写掩码，实际读取的均为红通道，其中 144 个从临时寄存器读取处理后的 UV，96 个直接读取输入 UV。PS0/14/191 将红通道乘 DecalColor.a 后向 DecalColor.rgb 插值。预览按材质使用线性单通道遮罩。显式指定 RGBA 模式时保留彩色贴花的 RGB 乘色与 alpha 权重，这项扩展没有对应的国服 skin 采样变体。角色镜像位映射为 `1 − u`，随后应用每实例 XY 缩放与偏移。负缩放支持翻转，默认缩放为一、偏移为零。`set_face_paint_uv` 可在上传后更改同一实例。

PS14 的 t2/t3/t4 分别为主法线、`g_SamplerNormal2` 和 `g_SamplerWrinklesMask`。共有 48 个 PS 同时声明皱纹遮罩及 `g_WrinklessWeightRate`。cb4 三行给出六对权重，由 VS 传入的副切线 W 符号选择两侧。前四个权重乘遮罩 RGBA，后两个乘 Normal2.ba，取最大值并饱和后控制第二层法线强度及与主法线的混合。实现从 MTRL 采样器角色解析贴图，复用第二法线与 multi 贴图槽。`set_wrinkle_weights` 提供每实例六对左右权重，零值保持静止表情。c0801f0209 实测读取 `c0801f0209_fac_b_norm.tex` 和 `c0801f0209_fac_b_mask.tex`。c0101/c0201 的普通脸没有这两个输入。自动从客户端表情求权重仍缺来源。

PS14 将 mask B 经 tile 调制或直通写入 o1.z，并将 shader type 索引编码入 o0.w，所查的脸部材质 pass 没有跨像素扩散采样。预览在表面光照中近似散射。窄瓣沿柔化后的着色法线计算，较宽的红色波瓣沿几何法线计算，按 mask B 与两法线的夹角调整混合量。此处的波瓣半径是预览参数。原包脸部法线 B/A 的肤色与唇妆权重、材质唇部粗糙度及双瓣高光继续使用原有路径。尚无跨像素扩散或客户端光谱参数标定。

| 同机位单项对照（1×） | 改变像素 | ≥8 | 最大差 |
|---|---:|---:|---:|
| [c0101f0001 · 面妆 UV](c0101-paint.png) | 14,963 | 298 | 27 |
| [c0201f0001 · 面妆 UV](c0201-paint.png) | 15,182 | 252 | 23 |
| [c0101f0001 · 侧逆光散射](c0101-diffusion.png) | 80,601 | 5,571 | 13 |
| [c0201f0001 · 侧逆光散射](c0201-diffusion.png) | 80,724 | 9,351 | 12 |
| [c0801f0209 · 皱纹权重](c0801-wrinkle.png) | 44,274 | 394 | 34 |

两张 Midlander 脸使用原包 `chara/common/texture/decal_face/_decal_26.tex` 与同一组测试肤色、面妆颜色。面妆对照将单位 UV 变为缩放 (−1, 0.9)、偏移 (1, 0.04)。散射对照单独将 broad lobe 权重从 0 调至 1，侧逆光 yaw 固定为 2.4。皱纹对照将六对权重从全零改为 (0.8, 0.2)。

## 晶体

`crystal.shpk` 的 211 个 PS 中有 64 个声明环境 Cube。节点样本 VS5 / PS3 在世界空间重建材质法线，将反射向量与 cb2[55–57].xyz 分别点乘，归一化后显式采样 Cube 的 LOD 0。环境 RGB 平方后按 cb0[22].y 与底图混合。`ModelRenderOptions::env_rotation` 用单位四元数表示世界到环境的旋转。

PS3 仅在材质具有正发光时，以实例寄存器第 5 行的 W 在材质发光和实例 RGB 间插值，再乘第 4 行 W、混合底色平方及镜面图 alpha。预览保存线性结果，对应原包发光 MRT 编码开方前的值。`set_crystal_emission` 默认保留材质 RGB、实例增益 1。PS3 输出延迟渲染材质目标，核对的实例寄存器控制发光。主光和环境光由场景提供。用已知颜色的六面、两个 mip 合成 TEX 另做绝对取样标定，GPU 探针的 24 个 RGBA8 结果逐通道等于期望值。该 pass 的立方图混合量来自材质常量，没有发现由 IOR 或物体内部光程计算的折射。现有表面高光使用渲染器菲涅尔模型。

| #6600 水晶家具（gar_b0_m0022a，1×） | 改变像素 | ≥8 | 最大差 |
|---|---:|---:|---:|
| [固定机位，环境绕 Y 轴转 1.2 弧度](crystal-yaw.png) | 1,419 | 1,339 | 175 |
| [实例发光 RGB=(0.1, 0.8, 1)，权重 0.8，增益 0.6](crystal-instance.png) | 1,422 | 1,415 | 62 |
| [固定实例，主光转向 2.4，主光/环境光强度改为 0.4/0.6](crystal-light.png) | 39,563 | 36,802 | 207 |

此前的实证记录覆盖肤色与唇妆、前景折射拒绝，以及五件晶体家具。[皮肤和水材质](../skin-water-shaders/README.md) · [抓帧折射](../screen-refraction/README.md) · [晶体 Cube](../model-cube/README.md)

## 原包测试样本

| 用途 | SqPack MDL（variant 1） | 材质或纹理 |
|---|---|---|
| 水池 | `bg/ex1/01_roc_r2/dun/r2d2/bgparts/r2d2_a0_stc58.mdl` | `r2d2_a0_wat01a.mtrl` |
| 庭院小溪 #40675 | `bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl` | `gar_b0_m0289_0b.mtrl`、`gar_b0_m0289_0d.mtrl` |
| 男脸 | `chara/human/c0101/obj/face/f0001/model/c0101f0001_fac.mdl` | `chara/common/texture/decal_face/_decal_26.tex` |
| 女脸 | `chara/human/c0201/obj/face/f0001/model/c0201f0001_fac.mdl` | 同一张面妆 TEX |
| 皱纹 | `chara/human/c0801/obj/face/f0209/model/c0801f0209_fac.mdl` | `c0801f0209_fac_b_norm.tex`、`c0801f0209_fac_b_mask.tex` |
| 晶体家具 #6600 | `bgcommon/hou/outdoor/general/0022/bgparts/gar_b0_m0022a.mdl` | `gar_b0_m0022_0a.mtrl`，BC1 环境 Cube |

## 复核

[核对脚本](audit.py) 直接从当前安装的 050000 SqPack 提取指定 DXBC，列出各程序绑定、包哈希并写出完整反汇编。以下四个 SHA-256 对应本次样本。

| SHPK | SHA-256 |
|---|---|
| water | `40b749201ceea5332d60500ea37df61bae43372f8db55f23982ac5c5dbfe69fd` |
| river | `f63dedda2e8d02f93403ee0ddfb6197c856528a2bea13c190f04eb279b3f3f25` |
| skin | `4e2f77df0399de59af5e6383358cb7d071ca0c7734f2e161504b086239593e57` |
| crystal | `4ae055715e8826802136d6bc0e95085823ae8ac7a840ba8b16aeda78c6ad975b` |

用本机 vkd3d-compiler（支持 dxbc-tpf → d3d-asm）生成汇编。GPU 回归每次从 SqPack 重新加载 MDL、MTRL、TEX。设置输出目录后会同时生成上表拼图。

```sh
python3 docs/verification/skin-water-crystal-materials/audit.py \
    /home/azurice/LinuxGames/ffxiv/game /tmp/material-assembly --compiler /path/to/vkd3d-compiler

nix develop --command bash -lc '
set -euo pipefail
unset NIX_LDFLAGS NIX_CFLAGS_LINK NIX_CFLAGS_COMPILE
export CARGO_TARGET_DIR=/home/azurice/Files/orca/cargo-targets/wave6-skin-water-crystal-materials
export TMPDIR=/home/azurice/Files/orca/tmp CARGO_PROFILE_DEV_DEBUG=0 XIV_ALLOW_GPU_TESTS=1
export XIV_GAME_DIR=/home/azurice/LinuxGames/ffxiv/game XIV_OPTICS_IMAGES=/tmp/material-images
mkdir -p "$XIV_OPTICS_IMAGES"
cargo test --locked --features gpu-tests --lib material_optics_tests -- --nocapture --test-threads=1
cargo test --locked --features gpu-tests --lib water_reflection_rejects_submerged_receivers
'
```


## 门禁与目录记录

能力目录只改动 `material.shpk.water`、`material.shpk.skin` 和 `material.shpk.crystal`。三项均维持 `partial`，`parity` 为 `visual-verified`。各项的 `contracts` 和 `tests` 指向下面的回归，`knownIssues` 和 `gap` 分别记录抓帧可见性、表情权重与跨像素扩散、实例光照与客户端帧标定的边界。

| 新增 GPU 回归函数 | 检查内容 |
|---|---|
| `retail_water_caustics_project_on_captured_beds_at_two_phases` | 两种 MSAA，三份材质强度，共享 32 层纹理，两种时间的焦散增量、近场反射开关 |
| `water_reflection_rejects_submerged_receivers_in_1x_and_4x` | 仅有水下接收面时开关反射，两次抓帧逐像素相等 |
| `retail_face_paint_transform_and_side_lit_diffusion` | 男／女脸部面妆缩放、偏移与翻转，侧逆光散射，恢复恒等 UV 后与基线逐像素相等 |
| `retail_wrinkle_mask_controls_second_face_normal` | 两侧不同的皱纹权重，更改后可见，归零后与基线逐像素相等 |
| `retail_crystal_cube_rotation_and_instance_emission` | 保持机位和 MTRL，独立更改环境旋转、实例发光和场景主光／环境光 |

| 验收命令 | 结果 |
|---|---|
| `cargo check --locked --workspace --all-targets` | 通过 |
| `cargo check --locked --target wasm32-unknown-unknown --lib` | 通过 |
| `cargo test --locked --workspace` | 1,863 通过，0 失败，137 个声明忽略 |
| `XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests` | RTX Vulkan，721 通过，0 失败，112 个声明忽略。本轨 5 个新回归均在默认测试集中运行 |
| `node scripts/check-webgpu-wgsl.mjs --deny-warnings` | Chromium Dawn/Tint（最终验收为 NVIDIA Lovelace），12 个 WGSL 模块，0 错误、0 警告 |
| `python3 tools/capabilities/build.py --check` | 合并后的能力数据与目录一致 |
| `python3 -m unittest discover -s tools/capabilities -p 'test_*.py'` | 9 通过 |
| `node --test tools/capabilities/test_tree.mjs` | 7 通过 |

另显式运行已声明忽略的晶体 Cube 颜色探针、脸部贴花 GPU 绑定，以及三个抓帧折射回归（玻璃前景拒绝、水面波纹及 resize、普通场景按需抓帧）。五项均通过。PNG 三联图的两张原始图由独立程序重算 RGB 绝对差，20 张的像素统计及放大后的右栏均与归档一致。
