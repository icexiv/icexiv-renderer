# 皮肤 Alpha 裁剪与维斯纳雀斑覆层

维斯纳的鼻梁和两颊由同一份皮肤材质绘制底脸与雀斑。旧路径把覆层上 Alpha 为零的棕色底垫也写入了颜色和深度。恢复原包不透明通道的裁剪后，底脸露出，雀斑保留。

![维斯纳 4×，左为旧路径，中为裁剪后，右为差值放大八倍](c0801f0209-4x.png)

## 同机位回归

国服 Win32 2026.11.25.0000.0000，RTX 4070 Ti SUPER，Vulkan 620.85.02。每格 384×384，左图仅将第一份皮肤材质设回 Opaque，中央使用加载器结果，右图为绝对差 ×8。启用全部脸部属性和屏幕空间扩散，关闭 bloom。每个链接的三个数依次为 RGB 改变像素数、最大通道差至少 8 的像素数、峰值，均在放大前统计。

| 样本 | 1× | 4× |
|---|---|---|
| 维斯纳 c0801f0209，ENpcBase 1058085 | [13237 / 8400 / 87](c0801f0209-1x.png) | [13180 / 8502 / 87](c0801f0209-4x.png) |
| 玩家 c0101f0001 | [7839 / 2594 / 60](c0101f0001-1x.png) | [7854 / 2581 / 60](c0101f0001-4x.png) |
| 玩家 c0201f0001 | [1472 / 380 / 33](c0201f0001-1x.png) | [1469 / 388 / 33](c0201f0001-4x.png) |
| 维斯纳独立参照，左图移除覆层 | [3135 / 246 / 55](spots-1x.png) | [3126 / 252 / 65](spots-4x.png) |

![玩家脸疤痕的透明底色与裁剪效果](c0101f0001-4x.png)

`retail_skin_alpha_cutout_1x_4x` 在 LOD0 mesh 0、submesh 0 的 9852 个索引中去掉末尾 180 个三角形，得到底脸参照。为隔离相邻像素扩散，另关闭 SSS，筛出旧图和底脸最大通道差 ≥8 的像素。新图与底脸误差 ≤2 的有 8072 / 8196 个，与旧覆层误差 ≤2 的有 247 / 247 个。前者检验底脸露出，后者防止误删整层雀斑。设置 `XIV_OPTICS_IMAGES` 为已有目录可重建图组。

[angry_wrk 的皱纹与扩散](../skin-fog-shaft-stockings/README.md)及[独立皱纹权重](../skin-water-crystal-materials/README.md)均已重新渲染。4× 下眉心和眼周皱纹开关改变 25911 像素，SSS 开关改变 51806 像素。

## 客户端与原包

客户端 SHA-256 为 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。以下为静态反汇编的 RVA，未抓取客户端运行帧。

1. `266e79` 经指针表取得 `g_AlphaThreshold`，CRC 为 `29ac0223`。材质构造时 `2667b0–266864` 用零比较匹配的常量，严格大于零才将运行时对象 `+52h` 的位 `04h` 置一。此处跳过的包由 `2b8182–2b81e4` 的表定位到 `(10a90h-10910h)/8 = 48`，即 characterstockings。这个派生位与 MTRL 原始 flags 分开，文件中的 0x04 或 0x08 均不能单独用作皮肤裁剪开关。
2. `2811c2–281220` 初始化场景键 ApplyAlphaClip（dcfc844e）及 Off（7d5081df）、On（59c4e6db）。`282f18–282f69` 取运行时 bit 2 选择相距 16 字节的键值记录。ApplyDitherClip 另取状态。维斯纳的材质键 `380caed0=f421d264`，flags 0x0d，没有 0x10 半透明标志。主 G-buffer 使用裁剪开启的 PS44，写不透明深度，1×/4× 均采用硬裁剪。
3. 用 icexiv-data 解析 ShPk 节点、资源槽及全部 384 份像素程序，用 vkd3d-compiler 的 dxbc-tpf → d3d-asm 核对采样掩码与比较。[逐 PS 明细](variants.csv) 中 248 份绑定 g_SamplerDiffuse，20 份只取 RGB，228 份取 Alpha。A 为过滤后的漫反射 Alpha，T 为 cb0[0].w（默认 0），shadowT 为 cb0[1].w（d925ff32，默认 0.5）。scale 表示 T > 0 时输出 saturate(A/T)，否则输出 A。表内只列 Alpha 判据，省略独立的抖动等逻辑。

| 客户端 pass 及 CRC | Off / On 数 | 维斯纳所在变体组 |
|---|---:|---|
| PASS_G_OPAQUE 03ac862e | 20 / 20 | PS14 只读 RGB。PS44 从 t1.w 减 T，lt 0 后 discard_nz，等于 T 保留 |
| PASS_Z_OPAQUE e412a2d4 | 8 / 8 | PS4 不取 A。PS34 从 t0.w 取 A，A × v1.w < shadowT 丢弃，VS6 直通顶点颜色 |
| PASS_COMPOSITE_OPAQUE 955c0b73 | 64 / 64 | PS2 / PS32 无漫反射采样，开启时用 1 与 T 比较 |
| PASS_G_SEMITRANSPARENCY 6006067f | 20 / 20 | PS15 输出 scale。PS45 先丢弃 A < 16/255，再输出 scale |
| PASS_COMPOSITE_SEMITRANSPARENCY c885bbd3 | 80 / 80 | PS16 输出 scale。PS46 保留 1/255 ≤ A < T 并输出 scale |

PS15 的输出属于半透明 pass，单凭输出值无法推断固定功能 Alpha-to-Coverage。国服皮肤样本均未设置半透明标志，渲染器未为它们新增混合或 Alpha-to-Coverage 通道。

## 全量普查

按所有配对的 index 和 index2 枚举唯一 DAT 位置（含 synonym），解压标准资源，解析 111954 份带 ShPk 的 MTRL。以 sampler ID 115306be 找到漫反射，按路径去重，用 Tex 解码 mip 0 的 RGBA8。[570 份皮肤材质清单](skin.csv) 按路径列出 index2 哈希、原始 flags、阈值及 Alpha 分桶。

| 原始 flags | T = 0 | T = 0.5 | T = 0.75 |
|---|---:|---:|---:|
| 0x01 | 2 | 36 | 1 |
| 0x0d | 55 | 473 | 3 |

513 份开启裁剪，57 份维持不透明。401 条独立贴图路径中 236 条有 A < 255，217 条有 A < 128，后者对应 359 份材质。290 条脸部路径中 215 条有非全白 Alpha，198 条有 A < 128。维斯纳的 131072 个 texel 中 13990 个全透明，860 个为 1–127，233 个为 128–254，115989 个全白。其他候选含 c0101f0211、c0801f0203 和尾部 c0801t0201。纹理统计不代表实际可见面积，UV、属性开关和视角都会影响结果。

| 其他角色族 | 总数 | 正阈值 | 处理 |
|---|---:|---:|---|
| character / legacy / inc / scroll | 7029 / 31633 / 13 / 74 | 6703 / 31402 / 12 / 73 | 已有角色裁剪和透明优先级 |
| hair | 1187 | 1187 | 1177 份有 0x10，保留既有处理。补齐其余 10 份的法线 Alpha 硬裁剪 |
| reflection | 26 | 26 | 对应不透明变体不按纹理 Alpha 裁剪 |
| glass / transparency | 722 / 299 | 14 / 2 | 正阈值样本均有 0x10 |
| stockings / iris / tattoo / occlusion | 53 / 354 / 180 / 302 | 0 / 0 / 0 / 0 | 无正阈值样本 |

10 份无半透明标志的 hair 材质引用六张 etc_norm，涉及 c0501f0002、c0501f0003、c0801f0003、c1001f0002、c1001f0004、c1701f0002。hair PS1 取法线纹理 Alpha，乘重映射的顶点 Alpha 后比较 T。这六个脸模 LOD0 的 21 个 etc 网格顶点颜色 Alpha 全为 255，乘数为 1。此次只将这类材质接入硬裁剪，沿用现有毛发 UV 与 mip 采样。

## 通道一致性

加载器将正阈值皮肤设为 Mask，准备阶段选择 BaseColorAlpha 和 Cutout，沿用现有不透明管线。主着色、SSS 的 Equal 深度重绘、平面镜像与折射共用裁剪函数。可见性深度沿用相同判据，级联阴影和点光阴影另按 PS34 取独立阈值。未开启裁剪的皮肤沿用 Opaque，主着色没有新增皮肤分支。点光阴影在已有着色器中按材质条件采样。未新增绑定、附件或管线。

`skin_clip_is_derived_from_threshold_independently_of_mtrl_flags` 覆盖标志、零阈值及纹理推断。`resize_visibility_targets_at_webgpu_binding_limits` 读取实际深度与阴影贴图，检查 0、128、255，主阈值 128/255、阴影阈值 0.75。此项需显式运行 ignored 测试。`retail_30690_standalone_skips_diffusion_and_planar_passes` 检查 1×/4× 按需分配。
