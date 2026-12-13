#import "../_components/audit/lib.not" as audit;

# FFXIV 7.x 还原度与渲染架构审查

- **日期**：2026-12-13
- **审计对象**：`icexiv-renderer` 合并基线 `6d2de4667d61722162df522b83a1dc2f181ec150`，含 Wave 4–9 和皮肤、毛发 Alpha 裁剪修复。下文行号均以此提交为准。
- **客户端基线**：国服 Win32 `ffxiv_dx11.exe` 与国服 `050000` 着色器包。
- **PE 存证**：SHA-256 为 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。rea 7.1.0 Evidence ID 为 `ev_ee075e0e43b07470eb92c87b5d8ed64c70ff5d5498eda62c16907b8d28090a1e`。

### 取证边界

本次归档沿用审查时的客户端证据。主机未配置 Ghidra、Kuna 或 IDA 原生反编译后端。rea 便携存证和 EXE 静态提取定位了 272 个 `shader/sm5/*`、60 个 `.shpk`、15 个 `PASS_*` 和 87 个 `Client.Graphics` / `ResourceHandle` 子系统条目。

通过 `vkd3d-compiler` 直接反汇编的核心 DXBC 包括 `directionallighting.shpk`、`subsurfaceblur.shpk`、`character.shpk` 的 G-Buffer 和 Composite，以及 `ToneMapping.shcd`、`ToneMapLut.shcd`、`GlareSource.shcd`、`BrightPassFilterUpdate.shcd`。另核对了 `pointlighting`、`spotlighting`、`planelighting`、`linelighting`、`furblur`、`skin`、`hair`、`bg`、`water` 和 `watercaustics` 的头部与资源绑定。

指令可确认采样、算术和输出语义。跨 pass 顺序依据读写依赖重建，子系统名称只能证明存在相关入口。缺少逐帧 GPU 捕获和 CPU 调度反编译，无法据此断言每个画质档都启用全部阶段，也无法测出运行耗时。下列四张图保留原审查快照，数值复核和限定条件紧随图文给出。

## 结论先行

**单品、角色、动作和特效预览约达到目标的 75–85%，完整 FFXIV 7.x 渲染引擎约 40–55%。** 前一个目标看资源能否装配、动作与特效能否同步、典型视角能否辨认材质。后一个目标还要考察不同光源、相机运动、湿润和曝光变化下是否保持相同的响应。这两个区间和七维分值都是工程估计，没有按像素拟合或加权求和。

共同瓶颈在于单通 Forward Ubershader。所有材质族共用 34 绑定的 `@group(1)`，片元阶段几乎没有剩余资源，光照和表面颜色又过早合并。前者迫使新贴图借槽，后者迫使依赖中间量的效果重画模型。

#audit.kpi_row(r#"""
[
  ["216.7k", "Rust 总行数（生产 115.8k / 测试 100.9k）"],
  ["16/16 · 14/15", "WebGPU 纹理/采样器/插值槽贴顶运行"],
  ["1,664 B", "单材质扁平 Uniform（104 个 vec4 / 34 绑定）"],
  ["1,200 行", "单帧编排函数 render_scene_with_vfx_batches"]
]
"""#)

**读数校正。** 按 `src/render/model/context.rs:1077-1098` 请求的 WebGPU 档位，纹理和采样器预算各 16。`shaders/bindings.wesl:152-252` 各声明 15 个采样纹理与采样器，叠加 `shaders/bindings.wesl:258-265` 的 overlay 才各达 16。`shaders/bindings.wesl:130-147` 占 14 个插值位置，图中 15 是对标预算。这些限制针对当前布局和目标设备档位。卡片原记 104 个 vec4，实际布局为 **97 个四分量槽、1,552 B**，计数见第二节。

[能力树](../capabilities.md) 的 133/133 项都有实证，其中 100/133 绿灯（75.2%）。它回答功能能否跑通、有无视觉对比。比如 `material.shpk.hair` 和 `material.feat.pbr` 能展示发丝与金属，仍不能验证三瓣散射。`pipe.bloom_tonemap`、`pipe.dir_shadow`、`pipe.game_post_fx` 能展示亮部、阴影与后期，也无法单独验证曝光反馈、级联数和运动向量。

#audit.score_bars(r#"""
{"title": "各维度对标 FFXIV 7.x 真实还原度评估", "subtitle": "区别于能力树\u0022功能跑通率(75.2%)\u0022的引擎级评估", "rows": [
  ["资产格式 / 角色装配", 88, "green", "强"],
  ["AVFX 模拟与渲染", 82, "green", "强"],
  ["材质表面解码 / ColorTable", 78, "blue", "良"],
  ["音频 / TMB / CUTB 播放", 75, "blue", "良"],
  ["物理 / 动画驱动系统", 55, "amber", "缺 KD/IK"],
  ["光照 / BRDF / IBL / 阴影", 48, "amber", "架构差"],
  ["后处理 / SSS / AA / 湿润", 40, "red", "差异大"]
]}
"""#)

## 一、帧管线与渲染语义对比：FFXIV 7.x 原包 vs icexiv-renderer

#audit.pipeline_compare(r#"""
{"title": "帧管线本质对比：FFXIV 7.x 原包（实测 DXBC） vs icexiv-renderer", "subtitle": "Light Pre-Pass 5-MRT vs Monolithic Forward", "rows": [
  {"name": "FFXIV 7.x 客户端（ffxiv_dx11.exe）", "tone": "info", "badge": "5-MRT 延迟光照", "steps": [
    ["real", "1. Z Prepass & 4-Cascade CSM / OmniShadow", "PASS_Z_OPAQUE · 硬件深度比较 + 云影 + 体积阴影 (VolumeShadow.shcd)"],
    ["real", "2. G-Buffer（5 MRT）", "法线+ShaderTypeID / 粗糙度+金属+湿润 / 反照率 / 速度向量(MV) / 切线"],
    ["real", "3. Compute Hi-Z + 6-Pass GTAO + TAA", "CreateHierarchicalZ → GtaoPrefilter/Main/Denoise/TAA"],
    ["real", "4. Deferred Lighting（不限光源数）", "directionallighting / point / spot / plane / line → LightDiffuse + LightSpecular；含 Marschner 头发三瓣 & 3-Gaussian 背光透射"],
    ["real", "5. Pre-Albedo SSS & FurBlur", "subsurfaceblur.shpk 仅模糊 LightDiffuse 辐照度，纹理/雀斑/高光完全锐利"],
    ["real", "6. PASS_COMPOSITE + CubeMapArray IBL", "乘 Albedo + 采样 g_SamplerReflectionArray + 输出 sqrt(HDR) 与 o0.w 逐像素辉光权重"],
    ["real", "7. 水面曲面细分 + SSR + 真实后处理", "WaterHS/DS + ReflectionRaytracingPS + AdaptLum + ToneMapLut + 时域 Glare + Disc DoF + TSCMAA/DLSS"]
  ]},
  {"name": "icexiv-renderer（6d2de466）", "tone": "warn", "badge": "单通前向 Ubershader", "steps": [
    ["hack", "1. 2-CSM + 2 点光阴影 + 8×3 SSAO → 拷入 Storage Buffer", "因 @group(1) 吃满 16 纹理槽，阴影/SSAO/风场全部 copy 进 visibility_words: array<f32> 手算 PCF"],
    ["hack", "2. 可选 MaterialDecal Seed 整场景重绘", "无 G-Buffer，为了投影贴花必须额外渲染一遍模型 + 写只读 StorageTexture"],
    ["approx", "3. 主通道 Forward Ubershader（全家族共用 34 绑定）", "34 绑定槽位俄罗斯方块 + flow0/1 劫持 + 软件双线性采样 sphere_pixels；仅 1 主光 + 2 点光(无高光) + 解析天空 IBL"],
    ["hack", "4. Post-Albedo SSS 补丁（重绘 fs_skin_guide + 糊最终画面）", "fs_skin_guide 跑完整 shade_material 仅取深度；sss.wesl 直接模糊已乘反照率和高光的 scene_view（仅 profile 0）"],
    ["hack", "5. 折射快照 StorageTexture + 平面镜像 + 透明段/WBOIT 切分", "手写深度过滤双线性采样 refraction_color；含非原包 WBOIT；反复 drop/load RenderPass"],
    ["good", "6. AVFX 粒子/软粒子/贴花/滤镜（还原度最高的模块）", "多阶段排序 + 软粒子深度拷贝 + 镜头震动/径向/色差滤镜（接近原包）"],
    ["approx", "7. 静态相机 TAA + Vogel DoF + 5-Tap Bloom + PBR Neutral", "TAA 无运动向量（动态易拖影）；Bloom 为单级 5-tap；色调映射为 Khronos PBR Neutral（非原包 ToneMapLut）"]
  ]}
]}
"""#)

### 从深度到显示输出

1. **可见性与表面。** `PASS_Z_OPAQUE` 建立深度。`PASS_G_OPAQUE` 同时写出 `GBuffer0..4`，依次承载法线和 ShaderTypeID、粗糙度及金属与湿润参数、反照率、速度向量 `o3.xy`、切线 `o4.xyz`。ShaderTypeID 按 128 B 步长索引 `g_ShaderTypeParameter`，同屏材质可在光照阶段选择不同参数。
2. **屏幕空间准备。** Compute `CreateHierarchicalZ` 构造层级深度。六个 `Gtao*` 阶段覆盖预滤、主估计、去噪与时域累积。另有 `VolumeShadow` 提供体积遮蔽。
3. **Light Pre-Pass。** directional、point、spot、plane、line 分别消费几何信息，累积 `LightDiffuse` 与 `LightSpecular`。图中“不限光源数”指灯数可随光照绘制扩展，仍受帧预算约束。`subsurfaceblur` 在乘反照率之前扩散漫反射，毛皮还有独立 FurBlur。
4. **表面合成。** `PASS_COMPOSITE_OPAQUE` 乘入 Albedo、合并高光并采样 `g_SamplerReflectionArray`（CubeMapArray）。输出 `sqrt(HDR)`，以 `o0.w` 保存逐像素辉光比。这使高亮物体可以具有不同的泛光强度。
5. **水面与镜头。** `WaterHS/DS` 细分，`ReflectionRaytracingPS` 做 SSR，`WaterCaustics` 单独投射焦散。显示链包括 AdaptLum、ToneMapLut、ToneMapping、时域 GlareSource、BrightPassFilterUpdate、StarBlur、Disc DoF 以及 TSCMAA / DLSS 等可选路径。

### 七项结构性差距

1. **皮肤扩散顺序。** 设 A 为反照率、D 为漫反射辐照度、S 为高光、K 为扩散核。原包的关键顺序可写成 `A × K(D) + S`。当前 `src/render/model/sss.rs:38-67` 把 scene_view 交给首遍，近似 `K(A × D + S)`，雀斑和高光会随光照一起变软。`shaders/sss.wesl:10-46` 固定 profile 0，取第 13–21 列作中心加双侧共 17 tap，半径上限 1/36。深度权重能防止跨轮廓串色，却不能恢复原纹理。`shaders/shading.wesl:286-315` 另做解析包裹漫反射，`shaders/shading.wesl:344-356` 用 0.18 混合宽窄两瓣高光。裁剪修复改善了覆盖率，未改变信号顺序。
2. **头发和透射。** 原包 `directionallighting.shpk` 的 PS[1] 可辨出 Marschner/Karis 的 R（表面反射）、TT（穿透）、TRT（内部反射再出射）及三高斯指数背光透射。按切线改变观察方向，三瓣峰值会分离。`shaders/lighting.wesl:71-123` 建各向异性框架并计算 GGX，`shaders/shading.wesl:268-285` 消费该分布。拉长同一高光无法重建逆光透射。
3. **灯与阴影。** 原包有 Point、Spot、Plane、Line、静态和动态全向阴影、4-CSM、CloudShadow 和 VolumeShadow。`shaders/camera.wesl:15-32` 限制为主光两级级联、两个点光及两个定向 effector。`shaders/camera.wesl:44-58` 的点光衰减为 `min(1, reach / distance^decay)`，乘法线余弦和可见度。`shaders/shading.wesl:380-381` 只把附加灯接进漫反射，移动灯经过金属时缺少跟随的高光。
4. **IBL、水面和湿润。** 原包反射探针数组随位置提供局部环境，`g_WetnessParameter` 与 `g_RoofParameter` 联动调制粗糙度。此处依赖 `studio_environment()` 与 `weather_sky()`（`shaders/lighting.wesl:129-159`、`shaders/world_environment.wesl:15-35`），材质的 environment_cube 仅由水晶采样（`shaders/crystal.wesl:15-25`）。水已有十步射线搜索和五轮二分（`shaders/refraction.wesl:99-130`）及平面镜像，仍缺原包细分和独立焦散流水线，也没有屋檐遮雨驱动的统一湿润系统。
5. **色调与泛光。** 原包采用 gamma 2.0 中间编码，AdaptLum 提供适应亮度。ToneMapLut 以亮度 L 求公共增益 `(1-(1-aL)^(adapted/a))/L`，按同一比例缩放 RGB 保留色相。辉光使用合成权重与历史反馈。`shaders/postprocess.wesl:48-74` 用阈值与单级可分离 5-tap 高斯核，中心权重 0.227027。`shaders/postprocess.wesl:91-97` 使用指定曝光，`shaders/postprocess.wesl:124-143` 的 Khronos PBR Neutral 在 0.76 开始压缩，去饱和系数 0.15。固定曝光不能重现进出暗室的时间响应。
6. **AO、AA 与透明。** GBuffer3 / ScreenSpaceVelocity 让 GTAO 历史、TAA、TSCMAA 或 DLSS 能追踪移动物体。`shaders/ssao.wesl:1-70` 做世界空间 8 方向 × 3 步及双边滤波。`shaders/lens.wesl:23-76` 用深度和相机矩阵重投影，缺少独立物体运动，转头时容易拖影。景深使用 Vogel 采样（`shaders/lens.wesl:83-99`）。本次原包证据未见 WBOIT，当前加权透明属于预览扩展。
7. **着色器和驱动覆盖。** 对照 `src/assets/model.rs:1269-1310` 的材质族分派，尚无 `charactermultitile.shpk`、`bgdecal.shpk`、`bgskin.shpk`、`grass.shpk`、`grassdynamicwave.shpk`、`furblur.shpk`、`cloud.shpk`、`weather.shpk` 八包的独立接入。天气、动态波纹等已有局部替代。PHYB 链模拟也不能覆盖 Bonamik、KineDriver、LookAt / AutoShake IK、GPU `SkiningConnectionVertex` 及 `g_ShapeDeform*` 的完整驱动语义。

## 二、“奇怪的 Hack”清点清单

表内保留原评语，“消灭 80%”和“6–10 槽”是设计预期。下文按实际声明和调用点复核。

#audit.diagnosis_table(r#"""
{"title": "代码架构与“奇怪 Hack”核心诊断表", "subtitle": "严重度按维护成本与架构扭曲度排序", "rows": [
  ["单一 34 绑定大一统材质组", "bad", "P0 根源", "16 纹理槽爆满 → 阴影/SSAO/风场塞进 `visibility_words`，sphere 手写软件双线性，tile/detail 强拼 2D 图集，refraction 退化 StorageTexture，同槽多义复借", "按材质族拆 4–5 套独立 `@group(1)` + 管线，每套仅占 6–10 纹理槽，连带消灭 80% 衍生 Hack"],
  ["VertexOutput flow0/1 劫持", "bad", "P0 脆弱", "`main.wesl:114-147` 塞副切线/水晶发光/6路皱纹/面妆UV/水深进同一插值槽，并特判 `!debug_flow`", "随材质族拆分独立 VS/FS 入口与精简 `VertexOutput`"],
  ["1,200 行帧主函数 & 68 字段上下文", "bad", "P0 泥球", "`context.rs` 反复 `drop(render_pass)`、4 处重复 MSAA resolve 判定、每帧新建 BindGroup 与无条件全屏拷贝", "引入轻量 Pass 编排器 + 持久化 BindGroup 缓存 + 按需拷贝"],
  ["Post-Albedo SSS + 重跑全着色", "warn", "P1 语义错", "`fs_skin_guide` 调完整 `shade_material` 只取深度；`sss.wesl` 糊最终含反照率与高光的画面", "引导 pass 只走裁剪路径；若升级 G-Buffer/双目标，改为乘反照率前模糊辐照度"],
  ["巨文件与 API 组合爆炸", "warn", "P1 债务", "`playback.rs` 34.4k 行 / `model.rs` 8.6k 行；`ModelMaterial` 135 扁平字段；`VfxPlayback` 16 个 `update_to_with_*`", "拆测试至独立文件；`MaterialKind` 枚举化；收敛为单一 `VfxFrameInputs`"],
  ["双轨装配与历史命名残留", "info", "P2 整洁", "`outfit.rs` 同时维护合并版与逐件版；核心渲染层大量残留 `weapon_*` 命名；含非原包 WBOIT", "统一遮蔽规则内核；清理历史命名；明确区分“原包对齐”与“预览扩展”"]
]}
"""#)

### 1. 阴影、SSAO 和风场共用一维地址空间

`shaders/visibility.wesl:1-58` 在 `@group(0) @binding(2)` 声明 `visibility_words: array<f32>`。级联 PCF 手算接收平面偏移，再按层、边长、行距寻址。`src/render/model/visibility.rs:245-265` 和 `src/render/model/visibility.rs:483-515` 把阴影与过滤后的 AO 复制到缓冲区。风场另由队列写入尾部，`src/render/model/visibility.rs:598-606` 用浮点数保存字偏移。`shaders/main.wesl:35-62` 从 `camera.material_optics.z` 转回 u32。修改任一布局都要同步 CPU、顶点和片元三处地址约定。

### 2. 34 个绑定如何互借

`shaders/shading.wesl:126-142` 和 `shaders/surface.wesl:295-320` 分别对 sphere_pixels 做四次解包和双线性插值，前者钳位，后者环绕。合并实现时要保留寻址差异。Tile 和 Detail 将成对纹理按左右半幅和层号拼成 2D 图集，还要手算梯度（`shaders/arrays.wesl:73-101`、`shaders/arrays.wesl:184-232`、`shaders/arrays.wesl:273-282`）。折射颜色和深度用只读 StorageTexture，逐点 textureLoad 后按深度筛选、插值（`shaders/refraction.wesl:10-11`、`shaders/refraction.wesl:38-90`）。

以下行号均指 `src/render/model/material/bind_groups.rs:70-1358`。先按材质建组，再由效果覆盖，故仅检查初始资源不足以判断最终采样内容。

| 绑定或选择器 | 常态与借用顺序 | 行号 |
| --- | --- | --- |
| 9 · `tile_properties_texture` | Tile 属性，双层材质改读第二层底色 | 880–898 |
| 10 · `sheen_properties_texture` | 皱纹法线优先，随后为水面第二波、第二层法线、Sheen | 934–946 |
| 11 · `sphere_properties_texture` | 丝袜底层皮肤漫反射、第二层镜面或 Sphere 属性 | 999–1018 |
| 15 · `colorset_diffuse_texture` | 丝袜皮肤法线优先，其次非存储型颜色坡道，空缺回落到 face_view，Aura 可覆盖 | 85–87、1120–1135、1340 |
| 16 · `multi_map_texture` | 丝袜皮肤遮罩、皱纹遮罩、Toon 坡道、Scroll 眼神光、原 Multi | 329–345、1136–1145 |
| `dissolve_slots` | 噪声优先借 Tile，扭曲优先借 Detail，均可回退到 Multi | 88–100、338–345、398–400 |

选择器 1、2、3 分别对应 Tile（纹理 17 / 采样器 29）、Detail（18 / 30）和 Multi（16 / 28）。两者同时请求空闲 Multi 时噪声优先，0 表示禁用。后两分量记录原 Multi 和存储型坡道。

### 3. flow0 / flow1 随材质改变含义

`shaders/main.wesl:114-147` 先透传，再给丝袜写副切线框架和顶点色，给水晶写发光和增益，给皮肤写六路皱纹权重及面妆 UV。调试模式 26、27 触发 `!debug_flow` 保护条件跳过这些改写。水深另占 flow1.w，位于保护范围之外。顶点和片元必须对材质分支有完全相同的认识。

### 4. 皮肤引导依赖整套着色

`shaders/main.wesl:318-324` 调用 `shade_material` 以继承 dissolve 和 Alpha discard，丢弃其颜色，返回覆盖、投影尺度 P00/P11 与线性深度。图中“仅取深度”省略了前三个分量。编译器可能消除无用算术，不能据此断言 GPU 执行了全部指令。应让主表面、阴影和 guide 共享独立覆盖判定，并用雀斑覆层逐像素检查边缘。

### 5. Uniform 的跨度与更新频率

`shaders/bindings.wesl:6-110` 和 `src/render/model/material/bind_groups.rs:1430-1537` 各有 95 个字段，whitecap_layers 占三槽，故为 `(95 + 2) × 16 = 1,552 B`。原图的 1,664 B 不能由本基线声明复现。movement_shaft 把移动限制和光柱下限并排，cloth_params 混合球图层数、布料、虹膜和宽度。负 W、-1 和浮点枚举又参与分派。另有 128 个 `vec4<u32>` 的静态 bg_noise_table（2,048 B）随 Camera 布局更新，见 `shaders/camera.wesl:30-36` 和 `src/render/model/context.rs:4207-4215`。常量表宜独立于每帧相机矩阵。

### 6. 热路径建组与历史拷贝

`src/render/model/context.rs:3271-3299` 在计算 has_screen_copy 后直接新建 scene_copy_bind_group，即使 VFX 为空也会执行。贴花分组另见 `src/render/model/context.rs:3310-3378`。帧尾 `src/render/model/context.rs:4085-4103` 无条件把整个 scene_texture 复制到 previous_scene_texture。应按视图版本缓存组，并由跨帧消费者声明历史需求，切换时显式初始化，避免首帧采到陈旧画面。

### 7. 重绘和透明分段

在启用两个阴影级联、AO 深度、贴花种子、主颜色和皮肤 guide 的场景里，同一可见皮肤模型可能被提交六遍，进入平面镜像则为七遍。该例未计点光阴影，裸预览也不会固定支付这些成本。见 `src/render/model/context.rs:3385-3414`、`src/render/model/context.rs:3496-3573` 和 `src/render/model/context.rs:3575-3595`。缺少可复用的表面缓冲会增加取材质和引导数据的次数，G-Buffer 也无法省掉不同视角的阴影与镜像。WBOIT 在透明序列中另开累积目标、合成再恢复绑定（`src/render/model/context.rs:3708-3772`），使透明排序与资源切换耦合。

## 三、代码架构简洁性与工程品味审查

### 体量与变化

统计范围为仓库 `src/` 和 `crates/` 下的 Rust 物理行，含注释、空行和内联测试。独立集成测试、示例、工具与根构建脚本不在该口径内。

| 原审查分类 | 行数 | 占比 |
| --- | ---: | ---: |
| 生产 | 115,800 | 53.4% |
| 测试 | 100,924 | 46.6% |
| 合计 | 216,724 | 100% |

复核得到 src 118,749 行、crates 97,975 行。原审查未附逐行分类脚本，生产与测试拆分沿用快照。为让下表可复算，单独按近似生产行数排序。剔除 tests 目录、`tests.rs` 和以 `_tests.rs` 结尾的文件，扣除顶层 `#[cfg(test)]` 紧接的内联 mod 至行首闭括号（含首尾），保留独立辅助函数、外置模块声明及测试支持代码。此口径得到 120,062 行，不能与快照中的生产数直接相加。

| 前十个生产文件（基线全范围） | 近似生产行 | 文件总行 | 相对 12/04 总行 |
| --- | ---: | ---: | ---: |
| `crates/avfx/src/sim/playback.rs:1-34432` | 8,348 | 34,432 | +292 |
| `crates/avfx/src/sim.rs:1-17097` | 6,861 | 17,097 | +21 |
| `crates/avfx/src/parser.rs:1-12295` | 6,468 | 12,295 | +7 |
| `src/assets/model.rs:1-8647` | 5,212 | 8,647 | +1,260 |
| `src/render/model/context.rs:1-4890` | 4,693 | 4,890 | +890 |
| `crates/avfx/src/sim/trace.rs:1-4913` | 3,311 | 4,913 | — |
| `src/render/model/vfx.rs:1-4287` | 2,929 | 4,287 | — |
| `src/assets/loaders/material.rs:1-3061` | 2,919 | 3,061 | — |
| `crates/avfx/src/sim/particle_curves.rs:1-2503` | 2,503 | 2,503 | — |
| `src/render/model/vfx_attachments.rs:1-7522` | 2,168 | 7,522 | +540 |

“—”表示[12 月 4 日审计](2026-12-04-renderer-tech-debt-audit.md)未单列。彼时 17,732 行的 game_data 加载器已移出榜单。现在增量集中在模型语义和 GPU 帧组织，AVFX 的大文件更多受历史测试体量影响。

### 值得保留的边界

- 旧 EffectPlayer 有 37 个字段。现在 Assets 管资源身份，Scene 管实体和时钟，Renderer 管 GPU 生命周期（`src/assets/store.rs:982-1000`、`src/scene/runtime.rs:142-165`、`src/render/api.rs:159-180`）。共享资产可以独立于每个场景实例存活。
- `src/scene/physics.rs:170-219` 的扫掠与投影是局部几何运算，`src/scene/world_environment.rs:344-403` 分离天气过渡和时间采样，`src/audio/hca/decoder.rs:396-457` 将头部、格式块和错误传播逐层组织。三者都能用小输入定位失败。
- 测试体量约 46.6%，为迁移提供了大量行为样本，行数本身不等于覆盖率。v0.2.3 的懒编译方向也应保留，按当前帧需要创建管线（`src/render/model/context.rs:2215-2261`、`src/render/model/context.rs:2359-2415`），拆族后仍应避免一次预热所有组合。

### 五个维护瓶颈

1. **帧状态与调度混合。** `src/render/model/context.rs:623-692` 的 ModelRenderContext 有 68 个字段。`src/render/model/context.rs:3005-4203` 的 render_scene_with_vfx_batches 约 1,200 行。主颜色、雾后、透明和 OIT 结束分别判断 MSAA resolve（`src/render/model/context.rs:3421-3432`、`src/render/model/context.rs:3609-3616`、`src/render/model/context.rs:3645-3650`、`src/render/model/context.rs:3761-3767`）。Opaque 与 Cutout 复制相似循环，DitherDepth 又分散在 `src/render/model/context.rs:3545-3573` 和 `src/render/model/context.rs:3660-3690`。
2. **文件边界跟不上职责。** 播放器前 8,348 行已包含推进、采样和绑定，随后还有约 2.6 万行测试。模拟、解析与模型文件也混有大型用例。拆测试时要保留解析器尾部生产代码（`crates/avfx/src/parser.rs:12116-12295`），不能在首个测试模块处截断。
3. **材质扩展跨八个文件。** 原图记 135 字段，`src/assets/model.rs:746-1044` 实数为 142 个 pub 字段。典型功能要贯通加载（`src/assets/loaders/material.rs:401-450`）、模型和预处理（`src/assets/model.rs:2409-2464`）、默认值（`src/render/model/material/params.rs:151-297`）、上传（`src/render/model/material/bind_groups.rs:397-435`）、布局（`shaders/bindings.wesl:6-110`）、插值（`shaders/main.wesl:114-147`）、采样（`shaders/surface.wesl:471-480`）及着色（`shaders/shading.wesl:286-315`）。多个布尔和哨兵允许构造互斥状态。
4. **入口按参数组合增长。** `crates/avfx/src/sim/playback.rs:921-1106`、`crates/avfx/src/sim/playback.rs:1225-1235` 和 `crates/avfx/src/sim/playback.rs:1444-1569` 合计 16 个公开 advance / update 入口，严格以 `update_to_with_` 开头的只有 4 个。ModelRenderer 在 `src/render/model/context.rs:750-890` 有 6 个构造和 5 个设置入口。调用方不得不根据骨架、相机和 Binder 状态挑选名称。
5. **重复语义和历史命名。** `shaders/main.wesl:359-471` 的 fs_refract 与 shade_material 重复表面处理。合并模型与逐件加载各自组织穿搭（`src/assets/loaders/outfit.rs:340-400`、`src/assets/loaders/outfit.rs:1042-1112`），容易使遮蔽和默认身体槽规则漂移。通用渲染层仍保留 `weapon_*`（`src/render/model/context.rs:908-994`），给调用者造成仅限武器的印象。

## 四、分阶段演进与重构路线

### 第一阶段 · 先解除绑定与编排耦合

按材质族拆 BindGroupLayout、VS/FS 入口和 MaterialKind，仅共享相机、基础采样及覆盖判定。先记录每族实际用量，再决定释放的资源如何分配。

| 材质族 | 独立负责的输入 |
| --- | --- |
| CharacterPbr | 装备、ColorTable、Tile 和 Detail |
| CharacterOrganic | 皮肤、头发、虹膜、皱纹与面妆 |
| EnvironmentBg | BG 双层、植被、动态波纹与天气 |
| Optical | 水、玻璃、水晶、反射与折射 |
| Special | 光柱、垂直雾和特殊覆盖 |

预期有五项连锁收益。第一，阴影可用深度比较采样，AO 与风场分开。第二，sphere、Tile、Detail 可逐族恢复数组和硬件过滤。第三，光学材质可独占快照采样器，保留必要的深度拒绝。第四，按族声明插值，消除 flow 调试特判。第五，缩减 Uniform，显式分配溶解资源，在建组时验证冲突。

将 ModelRenderContext 拆为持久设备与管线缓存、按尺寸管理的目标、单帧输入。轻量 Pass 编排器声明读写、覆盖、历史依赖和最后写入者，集中决定 resolve、load 与复制。用无 VFX、皮肤裁剪、镜像水面、透明交叉四类场景比较提交次数、复制字节和图像差异。

VfxPlayback 改收单一 VfxFrameInputs，统一推进语义。拆开模型数据、预处理和内联测试，按职责改名 `weapon_*`，同步迁移调用者、示例、测试与文档，删除旧入口。合并与逐件输出共用一次穿搭遮蔽计划。

### 第二阶段 · 缩小预览画质差距

先做 Marschner BSDF 与 KineDriver 驱动骨，用固定发型的逆光转台和关节极限姿势检查峰位和形变。皮肤另写 Irradiance MRT，按 profile 扩散后再乘 Albedo、加高光。对照同一张脸的雀斑边缘、鼻翼和侧逆光，同时验证阴影与 guide 裁剪一致。增加可选的原包 ToneMapLut + ToneMapping 模式，用暗室出门序列检查适应速度、肤色和辉光比。

### 第三阶段 · 按完整场景与过场需求投入

需要多灯、连续运镜或室内外过渡时，再引入 Light Pre-Pass G-Buffer 和延迟多光源。保留前帧骨骼与变形，输出 MV 驱动 TAA 和 GTAO TAA。接入 CubeMapArray 探针、屋檐遮雨与湿润系统。用移动金属高光、快速转头、雨天进屋三组镜头检查时域稳定性，并单独记录 MRT 带宽和低端设备预算。若目标仍为单品预览，可在第二阶段止步。
