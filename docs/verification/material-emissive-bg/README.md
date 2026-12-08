# 角色顶点色、BG 镜面与发光眩光

Win32 SqPack `2026.11.25.0000.0000`，NVIDIA GeForce RTX 4070 Ti SUPER，Vulkan。每组使用同一份原包 MDL、MTRL 与纹理。同一行从左到右是单项对照、原包设置、RGB 绝对差放大 8 倍。计数按原始 512 × 512 帧，任一 8 位 RGB 分量变化即计入。

| 对照图 | 样本与变化 | 变化像素 |
| --- | --- | ---: |
| [角色顶点色](character.png) | e0039 上衣。切换到发光模式后，腰扣和下摆的金黄色减弱。 | 7,462 |
| [角色顶点色](character.png) | e0040 上衣。暗色兜帽、肩甲和衣摆边缘的反射发生变化。 | 9,455 |
| [BG 镜面颜色](specular.png) | m0332 人偶。相对白色镜面，原包灰色系数 0.25 减弱了头部和四肢的冷色反光。 | 57,932 |
| [BG 镜面颜色](specular.png) | m0338 雕像。0a 材质的镜面色为 (4, 0.16, 0.16)，暖色高光沿躯干与翅膀分布。 | 32,647 |
| [BG 发光眩光](glare.png) | i0015 窗户。眩光强度从 1 调到原包 0.6，暖黄色窗格边缘的光晕收窄。 | 20,240 |
| [BG 发光眩光](glare.png) | m0044 吊灯。从 1 调到 0.7，灯罩下方的小灯光晕减弱。 | 2,069 |

关闭 bloom 后再切换眩光强度，窗户与吊灯的差异均为 **0 像素**。以上截图是本渲染器的同机位对照。

## 原包行为

- **角色**。`character.shpk` 的 VS2 在插值前将 COLOR0.rgb 自乘，保留原始 alpha。其余键固定时，PS1 的底色逐通道乘 RGB，PS117 改用绿色统一调制底色，蓝色乘颜色表镜面项并影响输出亮度。最终着色程序 PS120 同样把蓝色用于镜面和丝绒强度。颜色表第 2.5 列的自发光仍乘动态发光色与照明亮度下限 1。两件装备仅切换这个模式。
- **BG 镜面**。`bg.shpk` 的 PS3 按镜面颜色三分量是否相等选择编码。灰度系数先限于 0–1，再乘镜面图 R。彩色系数先乘 R，再经 `bg_composite.shpk` 解码平方。当发光占用第四张 GBuffer，合成程序改从 GBuffer1 取镜面系数。PS5 与 PS7 分别按顶点 alpha、法线图 alpha 与顶点 alpha 的组合插值双层材质的镜面输入。截图保留原包镜面贴图，以全 1 的材质镜面系数作为对照。
- **BG 眩光**。PS3 用底图的线性颜色、材质发光色和镜面图 A 生成发光。亮度为正时，第四张 GBuffer 的 W 写入眩光强度，最小为 2/255。`bg_composite.shpk` 将发光直接加到场景 RGB，按眩光强度缩放发光后与镜面贡献合成亮度比例。`BrightPassFilter.shcd` 将场景 RGB 乘以该比例。预览把这一步送入独立的 HDR 颜色附件，沿用预览的光照、亮部阈值、模糊与色调映射。场景透明度仍可独立参与合成。

## 复现

`GAME` 指向含有 `sqpack/` 的游戏目录。所有样本使用材质变体 1。相机使用 material_probe 的固定设置，yaw 0.55、pitch 0.18、zoom 2.7，时间 0.1 秒。

| 模型路径 | 代表材质文件 | 对照参数 |
| --- | --- | --- |
| `chara/equipment/e0039/model/c0101e0039_top.mdl` | `mt_c0101e0039_top_a.mtrl` | `vertex-mode-off` |
| `chara/equipment/e0040/model/c0101e0040_top.mdl` | `mt_c0101e0040_top_a.mtrl` | `vertex-mode-off` |
| `bgcommon/hou/indoor/general/0332/bgparts/fun_b0_m0332.mdl` | `fun_b0_m0332_0a.mtrl` | `neutral-specular` |
| `bgcommon/hou/indoor/general/0338/bgparts/fun_b0_m0338.mdl` | `fun_b0_m0338_0a.mtrl` | `neutral-specular` |
| `bgcommon/hou/craft/bil/03/0015/bgparts/wid_t4_i0015.mdl` | `win_t4_m0015_0a.mtrl` | `default-glare` |
| `bgcommon/hou/dyna/lmp/lp/0044/bgparts/lmp_s0_m0044.mdl` | `lmp_s0_m0044_0e.mtrl` | `default-glare` |

以窗户为例，在仓库根目录执行：

```sh
mdl=bgcommon/hou/craft/bil/03/0015/bgparts/wid_t4_i0015.mdl
nix develop --command cargo run --locked --example material_probe -- "$GAME" control.png "$mdl" 1 default-glare
nix develop --command cargo run --locked --example material_probe -- "$GAME" authored.png "$mdl" 1
```

用 `default-glare-no-bloom` 和 `no-bloom` 可复核关闭泛光后的两帧。
