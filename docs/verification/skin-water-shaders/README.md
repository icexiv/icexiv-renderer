# 皮肤侧逆光与水深取色

Win32 原包版本为 `2026.11.25.0000.0000`。用同一台 RTX 4070 Ti SUPER、Vulkan 驱动 620.73.04 和同一份材质探针分别绘制 `48539c5` 与本分支。每组三列依次是旧版、新版、逐通道绝对 RGB 差放大 6 倍。每帧 512×512，差异计数使用放大前的 sRGB8。比较对象是两个预览器版本。

| 原包样本 | 至少一通道改变的像素 | 观察 |
| --- | ---: | --- |
| [Midlander 男脸，浅肤色](skin-light.png) | 正面光 106,471，侧逆光 106,478 | 额头的集中亮点减弱，背光一侧还能辨认颊部轮廓。 |
| [同一张脸，深肤色](skin-dark.png) | 正面光 106,033，侧逆光 106,013 | 发际线附近的白色高光减弱，明暗交界仍保留肤色。 |
| [庭院小溪 #40675](stream.png) | 14,913 | 浅处可见石床，水流段与池面使用各自的法线。单独将材质时钟从 0.1 推至 2.1 秒，13,014 像素改变。 |
| [r2d2 建筑水面](water-depth.png) | 3,761 | 建筑下部水面的深色变为能透出背景的蓝绿色，屋顶和立柱保持原样。 |
| [a2f2 独立河流网格](river-depth.png) | 20,165 | 无同模型河床时使用材质衰减长度，斜视角与波纹改变表面反射。 |
| [r2d3 岸边白浪材质](shore-foam.png) | 70,889 | 同一片水面出现随法线变化的细纹；该材质启用深度白浪键。 |
| [r2f1 地形板块 0186](terrain.png) | 8,233 | 河床与河面来自同一 MDL，河道内的取色发生变化。 |

## 原包输入与实现边界

**皮肤。** `chara/human/c0101/obj/face/f0001/material/mt_c0101f0001_fac_a.mtrl` 绑定 base、norm、mask，覆盖 `g_LipRoughnessScale = 0.7`。`skin.shpk` 的 PS191 读取法线 B 作为肤色混合权重，读取法线 A 乘唇妆权重，并由材质寄存器 3.w 调制 mask G 粗糙度。预览沿用 mask B 作为散射权重，以肤色过滤 RGB 环绕光和边缘透射光，几何法线柔化漫反射，纹理法线与 mask R/G 控制双瓣高光。原包未提供独立的 SSS 颜色常量或厚度图。预览没有实现跨像素扩散、运行时皱纹权重和面妆 UV 变换。

**水体。** 两包的颜色 pass 都有三种取色程序。在一组相同的其他键下，water 的距离、深度、水柱深度分别选 PS2/8/12，river 分别选 PS2/10/16。深度程序使用视空间深度差，水柱深度程序另加相机基底投影的垂向差。材质寄存器 water 9.w、river 5.w 直接乘差值。逐份解析本机两包 1,112 份 MTRL 得到下表。

| MTRL 包 | 距离模式（未覆盖键） | Depth（08404ec3） | WaterDepth（e6a6ad27） |
| --- | ---: | ---: | ---: |
| water.shpk | 128 | 356 | 255 |
| river.shpk | 129 | 128 | 116 |

全包另有一份 bg.shpk 使用 WaterDepth，该项计入初筛的 372。

- `ex1/020101:c0474f4c1af6bcac` 对应 `r2d2_a0_wat01a.mtrl`，取 Depth，衰减系数 1/6、反射强度 0.125、主波时钟 0.02。
- `ex1/020103:4190bc7d20fec235` 对应 `a2f2_w1_wate1a.mtrl`，取 WaterDepth，系数 0.002、反射强度 0.25、时钟 0.066。初筛报告给出的 `ex1/020102:2a0f4ff4e6673d1c` 实际读取为 `bguvscroll.shpk`。
- #40675 的 0d/0b 分别引用 river/water，均使用距离模式。两者的衰减系数均为 0.03125、近处偏移为 10、反射强度为 0.125；0d 还绑定三层白浪使用的 TEX。0186 的 river 材质则显式选择 Depth。

water 的岸边白浪由 ApplyDepthWhitecapOn 开启。PS16 从白浪图两组坐标读取 R/G，以 COLOR0.r、COLOR0.b、水深和白浪颜色 A 合成。预览用流动法线近似原程序的噪声扰动。`r2d3_u0_wat01a.mtrl` 的白浪缩放为 0.05、速度为 100、距离系数为 0.1。

预览在上传时求水面顶点到同一 MDL、同一 LOD 的最近下方不透明三角面的垂直距离，用插值的水柱和视角估计光程。未命中河床时取一个材质衰减长度。深浅颜色按通道吸收过渡，浅水透明度由光程和软边系数决定。反射来自当前天气天空或摄影棚环境。跨实体动态场景深度、周围物体的实时镜像和背景抓帧折射扭曲仍有缺口。

## 复验

从本分支运行以下命令。复现旧版时，将本分支的 `examples/material_probe.rs` 复制到 `48539c5` 的独立检出，其余源码保持该提交版本。深浅两组肤色使用指定的测试乘色；模型、贴图和材质均直接读取本地 SqPack。相机 yaw 0.55，zoom 2.7，脸部 pitch 0.18，水面 pitch 0.78。侧逆光固定 light_yaw 2.8 弧度。

```sh
export XIV_GAME_DIR=/path/to/game
nix develop --command cargo test --locked --lib retail_skin_and_water_optical_parameters -- --ignored
nix develop --command cargo run --locked --example material_probe -- "$XIV_GAME_DIR" /tmp/face.png chara/human/c0101/obj/face/f0001/model/c0101f0001_fac.mdl 1 skin-dark-back
nix develop --command cargo run --locked --example material_probe -- "$XIV_GAME_DIR" /tmp/stream.png bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl 1 stream
```

其余脸部控制值为 `skin-dark-front`、`skin-light-front`、`skin-light-back`。其余水面都使用 `stream`、variant 1，MDL 分别为 `bg/ex1/01_roc_r2/dun/r2d2/bgparts/r2d2_a0_stc58.mdl`、`bg/ex1/03_abr_a2/fld/a2f2/bgparts/a2f2_w1_wat08.mdl` 和 `bg/ex1/01_roc_r2/fld/r2f1/bgplate/0186.mdl`。岸边白浪样本使用相同控制值，MDL 为 `bg/ex1/01_roc_r2/dun/r2d3/bgparts/r2d3_w0_wat03.mdl`。本分支的 `stream-later` 可复查时钟对照。
