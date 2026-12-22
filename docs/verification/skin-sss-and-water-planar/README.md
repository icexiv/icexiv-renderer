# 皮肤跨像素扩散、面部动作与水面镜像

国服 Win32 SqPack `2026.11.25.0000.0000`，NVIDIA GeForce RTX 4070 Ti SUPER，Vulkan 620.73.04。下表每个链接均为 384×384 同机位三联图，依次显示控制、实验、逐通道绝对差放大 8 倍。数字依次是有变化的像素数、任一通道差至少 8 的像素数、最大通道差，统计使用放大前的 sRGB8，不计 alpha。关闭 bloom。本文验证预览器响应，缺少客户端同机位 HDR 真值。两条能力均保留 `partial / visual-verified`。

## 按需执行与 WebGPU 预算

资产上传时记录皮肤和候选水面。每帧按实例显隐、当前 LOD、主绘制角色、非空索引和 Final 模式筛选。只为命中的剔除模式建管线。视口变化后在下次使用时刷新附件及其绑定。已用过的管线可留在上下文缓存中，无命中帧不执行相应 pass。可见性以提交批次为准，未做 GPU 遮挡查询。

- `retail_30690_standalone_skips_diffusion_and_planar_passes` 用单件 #30690（c0101、131744、槽位 4）冷启动。普通模型管线非空，扩散、镜像与折射管线均未创建。
- `hidden_optical_batches_allocate_nothing_1x_4x` 隐藏同时含皮肤和水面的模型，检查两条路径对象均未构造、折射抓帧计数和模型管线数均为零。两项测试都分别新建 1× 与 4× 设备上下文。

| WebGPU 路径 | sampled textures | samplers | storage textures | bind groups | inter-stage locations |
|---|---:|---:|---:|---:|---:|
| 模型布局上界，含皮肤引导与镜像 | 16 | 16 | 1 | 4 | 14 |
| 水体折射与镜像合成 | 16 | 16 | 3 | 4 | 14 |
| 水深与焦散 resolve | 2 | 1 | 0 | 1 | 0 |
| 皮肤水平或垂直滤波 | 2 | 0 | 0 | 1 | 0 |

颜色数组的层数不增加绑定。模型模块跨入口合计 4 个 storage texture 声明，含仅贴花入口使用的附件。表中采用 `required_limits` 的 WebGPU 路径，原有高上限原生硬件 dissolve 变体独立于该预算。Chromium 无头 Dawn/Tint（SwiftShader）验证 13 个编译模块，含两种模型变体和新增的 sss，0 错误、0 警告。浏览器只做编译验证，图像来自 RTX。

## 皮肤

`src/render/model/sss.rs` 在不透明与镂空之后、折射抓帧和透明物之前执行。用同一蒙皮和裁弃逻辑、只读深度 Equal 重绘 skin.shpk，RGBA16F 存单位几何法线和线性视深，背景清零。4× resolve 后法线长度平方低于 0.98 的混合边界不参与。水平处理已解析 HDR，垂直写回主场景，非皮肤片元 discard，保留原多采样颜色。

`shaders/sss.wesl` 每轴各向两侧取至多 6 像素。遇到掩码外、法线点积低于 0.72 或相对深差超过 4% 立即停止。权重乘法线和相对深度衰减，再按 RGB 分别乘 exp(−k·距离²)，k 为 0.07、0.32、0.68。各通道独立归一化。红光最宽，局部亮暗边界双向变柔。固定屏幕像素核也会影响表面细节和高光，未按组织厚度或焦距标定。

### 表情映射的证据与限制

参考[原包 PS14 与采样器取证](../skin-water-crystal-materials/README.md)。六对权重依次影响 WrinklesMask.rgba 和 Normal2.ba，由副切线符号选择一侧。三个种族均读到 `chara/human/{race}/skeleton/face/f0002/skl_{race}f0002.sklb` 的 80 骨及 `animation/f0002/nonresident/{name}.pap`。测试在默认姿态上采样 `cfxf_{name}` 末帧，权重为 1。生产路径在姿态版本变化时使用已混合的 partial rig，包括 C010 动作与宿主局部姿态。它在叠加基础头骨前测量绑定点位移 d 和 X/Y 基向量最大变化 t，同组同侧取 clamp(110d + 1.8t − 0.002, 0, 1) 的最大值。

| 组 | 预览驱动骨（省略 j_f_ 和左右后缀） | c0101 flash | c0201 laugh | c0801 smile |
|---|---|---|---|---|
| R | mayu、mmayu | .321/.189 | .253/.253 | .112/.112 |
| G | dmiken、miken_01/02 | .908/.830 | .817/.817 | .329/.329 |
| B | mab、mabup_01、mabdn_01 | .144/.141 | .445/.445 | .285/.285 |
| A | dmemoto、hoho、shoho | .364/.364 | .644/.644 | .290/.290 |
| Normal2.b | hana、dhoho | .158/.158 | .448/.448 | .107/.107 |
| Normal2.a | dslip、uslip、ulip_01 | .653/.653 | 1/1 | .923/.923 |

左/右对应负/正副切线是预览约定。PAP 给出骨骼轨迹，未确认客户端六通道分组、左右约定或权重曲线。没有单独验证闭眼和皱眉动作。宿主可用 `Scene::set_actor_wrinkle_weights(id, Some(pairs))` 覆写，传 None 恢复。直接绘制可用 `ModelInstance::set_wrinkle_weights`。单测 `wrinkle_pairs_follow_face_locals_and_resume_after_override` 检查左右隔离、覆写、恢复和回到中性。

### 皮肤图像

下表的 c0801 smile 为修复前的历史记录。当前回归改用 [angry_wrk 和雀斑覆层对照](../skin-alpha-cutout/README.md)。

`retail_expression_diffusion_and_wrinkles_1x_4x` 固定表情。扩散只切换 `skin_screen_diffusion`，保留双瓣表面光照。皱纹对照关闭扩散，只将六对权重由零改为表中值。c0101 与 c0201 普通脸无皱纹输入，权重开关逐像素一致。前两张脸侧逆光 yaw 2.4，c0801 侧光 1.6。

| 对照 | 1× | 4× |
|---|---:|---:|
| c0101f0001 flash 扩散 | [53,968 / 1,509 / 54](c0101-flash-sss-1x.png) | [53,313 / 1,176 / 51](c0101-flash-sss-4x.png) |
| c0201f0001 laugh 扩散 | [39,424 / 1,538 / 73](c0201-laugh-sss-1x.png) | [38,705 / 1,251 / 75](c0201-laugh-sss-4x.png) |
| c0801f0209 smile 扩散 | [55,452 / 2,030 / 63](c0801-smile-sss-1x.png) | [55,000 / 1,565 / 64](c0801-smile-sss-4x.png) |
| c0801f0209 smile 皱纹 | [60,836 / 1,610 / 44](c0801-smile-wrinkles-1x.png) | [60,931 / 1,580 / 41](c0801-smile-wrinkles-4x.png) |
| c0101 + h0001 侧脸扩散 | [23,663 / 629 / 56](hairline-1x.png) | [23,334 / 477 / 47](hairline-4x.png) |

侧脸耳廓、鼻尖与脸颊能看到细微红色柔化。下表是各区域的 RGB 绝对差总和，坐标以单幅左上角为原点，右下界不含。1× 与 4× 的眼内和发丝采样区均无变化。图中发际线仍保留原 hair 镂空抖动。该检查只覆盖所列区域和机位。

| 区域 | 矩形 x₀,y₀,x₁,y₁ | 1× RGB | 4× RGB |
|---|---|---|---|
| c0101 耳 | 249,183,298,242 | 9373 / 2867 / 1270 | 8862 / 2568 / 1099 |
| 鼻 | 54,220,90,247 | 1286 / 486 / 200 | 1308 / 485 / 206 |
| 脸颊 | 106,225,185,273 | 2054 / 881 / 367 | 2056 / 890 / 367 |
| 头发 | 165,52,265,128 | 0 / 0 / 0 | 0 / 0 / 0 |
| c0201 眼部 | 182,197,205,203 | 0 / 0 / 0 | 0 / 0 / 0 |

## 水面

`src/render/model/planar_reflection.rs` 按水网格三角形的水平投影面积计算中心，累加朝上面积向量，保留法线 Y 至少 0.95 的近水平面。实例变换后按面积选一个主平面 (n,d)。镜像相机用 VP 右乘 x ↦ x − 2n(n·x + d)，同步反射眼位置和相机基向量、翻转剔除绕序，关掉主视图 SSAO。独立单采样 Depth24Plus，重绘不透明和镂空物体，片元裁掉水下部分，排除水体自身。

折射抓帧 RGBA16F 改为数组，第 0 层仍接收主视图 HDR，第 1 层仅在平面可用时分配，直接用作全分辨率镜像目标。波纹法线相对平面法线的偏移投影到相机右、上轴，扰动投影 UV。四点双线性读取颜色和覆盖率，越界、无覆盖或偏离主平面时淡回近场射线与环境，再由原菲涅尔公式混入泡沫、折射和 32 切片焦散。单平面不能同时处理分层水池、陡斜河道。透明物体与 VFX 尚未进入镜像。沿用主视图 LOD 及提交给渲染器的物体集合，上游已剔除的物体无法恢复。

### 原包水池与小溪

`retail_planar_reflections_1x_4x` 只切换 `water_planar_reflections`，保留近场反射和原材质配置。r2d2 石柱和屋檐在低机位比俯视更明显。#40675 小溪变化较弱，峰值只有 1–3 色阶。

| 对照 | 1× | 4× |
|---|---:|---:|
| r2d2_a0_stc58 俯视 · 0.35 s | [3,838 / 2 / 15](pool-planar-1x-0.png) | [3,832 / 2 / 15](pool-planar-4x-0.png) |
| r2d2_a0_stc58 俯视 · 1.75 s | [3,611 / 3 / 12](pool-planar-1x-1.png) | [3,491 / 1 / 11](pool-planar-4x-1.png) |
| r2d2_a0_stc58 低机位 · 0.35 s | [2,086 / 237 / 20](grazing-planar-1x-0.png) | [2,092 / 240 / 20](grazing-planar-4x-0.png) |
| r2d2_a0_stc58 低机位 · 1.75 s | [1,941 / 247 / 28](grazing-planar-1x-1.png) | [1,942 / 238 / 28](grazing-planar-4x-1.png) |
| gar_b0_m0289 #40675 · 0.35 s | [242 / 0 / 3](stream-planar-1x-0.png) | [266 / 0 / 2](stream-planar-4x-0.png) |
| gar_b0_m0289 #40675 · 1.75 s | [153 / 0 / 1](stream-planar-1x-1.png) | [162 / 0 / 1](stream-planar-4x-1.png) |

### 屏外与遮挡隔离

`planar_recovers_offscreen_and_occluded_objects_1x_4x` 固定相机与包围球，使用合成水床和洋红色面片，反射强度设为 1。面片在画面上方，或在悬空遮挡板背后。关闭镜像时加减面片的 RGBA 完全一致。下图两帧均开启镜像，仅实验帧加入面片，两时刻的倒影差图不同。水下棋盘另由 `water_reflection_rejects_submerged_receivers_in_1x_and_4x` 验证无泄漏。

| 对照 | 1× | 4× |
|---|---:|---:|
| 上方屏外 · 0.35 s | [3,328 / 413 / 25](offscreen-1x-0.png) | [3,335 / 419 / 25](offscreen-4x-0.png) |
| 上方屏外 · 1.75 s | [3,407 / 2,783 / 102](offscreen-1x-1.png) | [3,400 / 2,779 / 102](offscreen-4x-1.png) |
| 遮挡板后 · 0.35 s | [2,192 / 465 / 25](occluded-1x-0.png) | [2,184 / 466 / 25](occluded-4x-0.png) |
| 遮挡板后 · 1.75 s | [2,043 / 1,657 / 107](occluded-1x-1.png) | [2,043 / 1,659 / 107](occluded-4x-1.png) |

## 复测

在仓库的 Nix 开发环境中设置外置 CARGO_TARGET_DIR、TMPDIR、CARGO_PROFILE_DEV_DEBUG=0、XIV_GAME_DIR 和 XIV_ALLOW_GPU_TESTS=1。将 XIV_OPTICS_IMAGES 指向已有的输出目录后运行 `cargo test --locked --features gpu-tests --lib 1x_4x -- --nocapture` 可生成全部 30 张三联图。去掉过滤器运行完整测试集时请取消图片输出变量。

## 门禁结果

- `cargo check --locked --workspace --all-targets` 和 `cargo check --locked --target wasm32-unknown-unknown --lib` 通过。
- `cargo test --locked --workspace` 共 1,875 通过、142 忽略。`XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests` 共 743 通过、118 忽略。两组均为零失败。
- 额外以 `--ignored` 运行原有的管线懒建、无折射零开销、玻璃前景拒绝和水面缩放测试，4 项通过。
- `node scripts/check-webgpu-wgsl.mjs --deny-warnings` 通过。能力目录 build.py --check 通过，Python 9 项和 Node 7 项测试通过。另从 PNG 重新计算全部 30 组 RGB 差异，表格与放大差图均匹配。
