# 角色材质与光柱的原包 GPU 对照

本次对照使用 Win32 SqPack `2026.11.25.0000.0000`，在 NVIDIA GeForce RTX 4070 Ti SUPER 上通过 Vulkan 渲染。每行从左到右依次为对照帧、开启帧、放大 8 倍的 RGB 绝对差。标题中的计数使用原始 512 × 512 帧，任一 RGB 通道变化至少 1 级即计入。这里对比的是本渲染器的两个输出。

| 能力 | 结果与实现边界 | 截图 |
| --- | --- | --- |
| Sheen 与 SphereMap | `missing → supported`。着色器用颜色表控制丝绒强度、染色与掠射角曲线。球面图随视空间法线投影，按颜色表行选层，正遮罩叠加，负遮罩调制间接光。角色加载器按需读取共用图集。 | [两件上衣、怪物和眼镜](sheen-sphere.png) |
| 顶点风动与 AO | `missing → partial`。角色顶点依照第二组顶点色、材质幅度和最大长度摆动，主通道与轮廓共用位移。材质 SSAO 权重控制间接漫反射与环境高光。风向和遮蔽值由调用方提供，仍缺场景风场与逐像素 SSAO。 | [两种发型、庭具和室内家具](wind-ao.png) |
| 角色玻璃 | `partial → partial`。菲涅尔边光在透明镜片上仍可见，折射方向与厚度决定近似吸收光程，镜框不受玻璃处理影响。镜片后的场景图像还不会随折射扭曲。 | [两副眼镜](character-glass.png) |
| 体积光柱 | `partial → partial`。按视角、顶点透明度和相机到实例的距离衰减，主纹理与滚动投影纹理相乘后加色，保留目标透明度。Type1 依赖的太阳朝向和日照颜色尚未接入。 | [同一副本的两束光](lightshaft.png) |

| 单项开关或旧版基线 | 两个样本各自变化的 RGB 像素数 |
| --- | --- |
| Sheen | e6115 **21,619**，e6154 **24,191** |
| SphereMap | m0257 **883**，e5502 **519** |
| 顶点风动 | h0114 **4,382**，h0175 **2,194** |
| AO 权重 | m0127 **29,209**，m0390 **40,149** |
| 玻璃光学 | e0703 **4,443**，e5543 **31,175** |
| 光柱 | shaf1 **52,707**，shaf2 **49,326** |

武器 w9207 的 h 材质带有 0 层、遮罩 1 的颜色表行，但在这个视角关闭球面贡献得到 0 个差异像素。上表采用能直接观察到反射的 m0257 与 e5502。

## 原包样本

下表给出原包 MDL 路径和对应材质。角色 MTRL 位于模型的同级 `material/v0001/` 目录（e5502 使用 `v0004`），文件名以 `mt_` 开头。场景和家具 MTRL 位于 `bgparts/` 的同级 `material/` 目录。

| 对照 | 模型路径 | 代表 MTRL 与真实输入 |
| --- | --- | --- |
| 衣身 e6115 | `chara/equipment/e6115/model/c0101e6115_top.mdl` | `mt_c0101e6115_top_a.mtrl` 的颜色表包括 Sheen（强度、染色、光圈）`(0,0,2)`、`(0.2,0.3,3)`、`(1,1,2)`。 |
| 衣身 e6154 | `chara/equipment/e6154/model/c0101e6154_top.mdl` | `mt_c0101e6154_top_a.mtrl` 包括 `(0.1,0.2,5)`、`(0.5,0.2,3)` 和 `(0.7,0.5,5)`。 |
| 怪物 m0257 | `chara/monster/m0257/obj/body/b0004/model/m0257b0004.mdl` | `mt_m0257b0004_a.mtrl` 在有反射的行使用球面图第 1 层，遮罩 0.5。 |
| 镜片 e5502 | `chara/equipment/e5502/model/c0101e5502_met.mdl` | `mt_c0101e5502_met_b.mtrl` 在有反射的颜色表行使用第 1 层，遮罩约 0.4。 |
| 发型 h0114 | `chara/human/c0101/obj/hair/h0114/model/c0101h0114_hir.mdl` | `mt_c0101h0114_hir_a.mtrl` 的位移幅度与长度上限均为 1。原包 MDL 的 COLOR1 红通道区分可动顶点。 |
| 发型 h0175 | `chara/human/c0101/obj/hair/h0175/model/c0101h0175_hir.mdl` | `mt_c0101h0175_hir_a.mtrl` 同样使用 1 和 1，位移沿发梢分布。 |
| 庭具 m0127 | `bgcommon/hou/outdoor/general/0127/bgparts/gar_b0_m0127.mdl` | `gar_b0_m0127_0b.mtrl` 的 `g_SSAOMask` 为 0.2，0a 为 1。 |
| 家具 m0390 | `bgcommon/hou/indoor/general/0390/bgparts/fun_b0_m0390.mdl` | `fun_b0_m0390_0a.mtrl` 至 `_0f.mtrl` 的 `g_SSAOMask` 均为 0.5。 |
| 镜片 e0703 | `chara/equipment/e0703/model/c0101e0703_met.mdl` | `mt_c0101e0703_met_b.mtrl` 使用折射率 1、最大厚度 0.01，另有球面反射色表。 |
| 镜片 e5543 | `chara/equipment/e5543/model/c0101e5543_met.mdl` | `mt_c0101e5543_met_b.mtrl` 同样使用 1 和 0.01，球面遮罩为零。 |
| 白光 shaf1 | `bg/ffxiv/sea_s1/dun/s1d4/bgparts/s1d4_u2_shaf1.mdl` | `s1d4_u2_shaf1.mtrl` 的 RGB 为 `(0.621,0.621,0.621)`，U 轴为 `(-0.5,0,0)`。 |
| 蓝光 shaf2 | `bg/ffxiv/sea_s1/dun/s1d4/bgparts/s1d4_u2_shaf2.mdl` | `s1d4_u2_shaf2.mtrl` 的 RGB 为 `(0.228,0.653,1)`，U 轴为 `(0,0,-0.5)`。 |

### 着色器键与采样绑定

- 两件上衣的 `character.shpk` 材质均使用 `D2777173=F35F5131`，各自绑定 `v01_c0101e####_top_{norm,mask,id}.tex`。m0257 使用 `D2777173=4242B842`、`B616DC5A=600EF9DF`，绑定 base、norm、mask、id。e5502 镜片使用下文的 Dither 键，绑定 norm、mask、id。两者均从 `chara/common/texture/sphere_d_array.tex` 取相应层。颜色表 A/B 的强度可混合，层号离散选择。
- 两个 `hair.shpk` 材质均绑定同编号的 `hir_norm.tex`、`hir_mask.tex`，没有 MTRL 键覆盖。原包 SHPK 的场景键 `ApplyVertexMovement`（`87D8F48A`）默认关闭（`F8CA223F`），开启值为 `A657DE89`。对照使用程序生成的风相位，红色权重平方，绿色权重的五次方控制空间频率，长度上限按原包系数 0.01 换算。
- 庭具 0b 的 `bg.shpk` 使用 `4F4F0636=BD94649A`，绑定 `gar_b0_m0127_0a_d.tex`、`dummy_n.tex`、`dummy_s.tex`。室内家具 0a 沿用默认键，绑定 `fun_b0_m0390_0a_{d,n,s}.tex`。原包角色最终像素着色器用 `0.85 × g_SSAOMask` 混合遮蔽，本渲染器将同一材质级权重用于家具的间接光。另一个 `g_AmbientOcclusionMask` 在检查的 `character.shpk` 中没有常量绑定。
- 两个 `characterglass.shpk` 镜片均设置 `DrawDepthMode=Dither`（`E8DA5B62=7B804D6E`）。e0703 绑定 `v01_c0101e0703_met_{n,m,id}.tex`，e5543 绑定 `v01_c0101e5543_met_{norm,mask,id}.tex`。玻璃像素着色器提供五次方边缘项、0.04 基值、折射率倒数与厚度，预览用工作室环境估计反射色。
- 两个 `lightshaft.shpk` 文件均沿用默认 Type0（`0DA8270B=B1064103`）。两个采样槽依次绑定 `s1d4_u2_shaf1_d.tex` 和 `s1d4_u2_shaf2_d.tex`，角度下限均为 0，近裁系数为 0.25，滚动速度为 `(0,250)`。原包像素着色器只采样这两张图，深度遮挡由深度测试完成。另查到 Type1（`C6017195`）的顶点着色器还使用太阳参数。

## 复现

`examples/material_probe.rs` 从给定游戏目录加载完整 MDL，固定相机朝向、距离和时间 0.1 秒。以第一件上衣为例，在仓库根目录运行以下命令，`GAME` 指向含 `sqpack/` 的目录。

```sh
nix develop --command cargo run --locked --example material_probe -- "$GAME" on.png chara/equipment/e6115/model/c0101e6115_top.mdl 1
nix develop --command cargo run --locked --example material_probe -- "$GAME" off.png chara/equipment/e6115/model/c0101e6115_top.mdl 1 no-sheen
```

丝绒对照只将强度清零，球面对照只将遮罩清零，均保留完整颜色表布局。`no-sphere` 也将虹膜的标量层号置为禁用。风动对照使用默认零风与 `wind` 两帧。AO 对照用 `ao-off` 与 `ao`，两帧的环境可见度同为 0.35，只改变材质遮罩。玻璃、光柱使用提交 `c8e9413` 的渲染器作为旧版基线。镜片两侧都用 `glass-control` 清除丝绒和球面贡献，光柱两侧均使用原材质。
