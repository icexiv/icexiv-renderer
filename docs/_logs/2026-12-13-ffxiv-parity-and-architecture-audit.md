#import "../_components/audit/lib.not" as audit;
#import "../_components/pele/lib.not" as pele;

# FFXIV 7.x 还原度与渲染架构审查

- **日期**：2026-12-13
- **审查对象**：`icexiv-renderer` 合并基线 `6d2de466`（含 Wave 4–9 与皮肤、毛发 Alpha 裁剪修复）
- **对标基准**：国服 Win32 客户端 `ffxiv_dx11.exe` 与 `050000` 着色器包（通过 `rea` 便携取证与 `vkd3d-compiler` 一手 DXBC 反汇编核实）

## 结论先行

> **如果目标是「单品、角色、动作与特效预览」，当前还原度已经达到 75–85%；但如果对标「完整的 FFXIV 7.x 游戏渲染引擎」，整体差距仍在 40–55% 区间。**

这两个分数之所以拉开差距，是因为两类目标的门槛截然不同：预览器看重的是**资产装得对、动作与特效能同步、典型角度下材质一眼可辨**；而完整引擎考验的是**多光源、动态镜头、雨天湿润、进出暗室的曝光反馈下，物理与视觉响应能否始终一致**。

更重要的是，这两个目标眼下撞在了同一堵墙上——**整套渲染器仍是一条单通前向 Ubershader**。所有材质族挤在同一个 34 绑定的 `@group(1)` 里，片元阶段的硬件纹理和采样器槽已经贴顶；同时光照和表面颜色过早混在一起，导致新贴图只能四处借槽，需要中间缓冲的效果（如皮肤扩散、贴花、折射）只能反复重画模型。

#audit.kpi_row(r#"""
[
  ["216.7k", "Rust 总行数（生产约 116k / 测试约 101k）"],
  ["16/16 · 14/15", "WebGPU 纹理 / 采样器 / 插值槽贴顶"],
  ["1,552 B", "单材质扁平 Uniform（97 vec4 / 34 绑定）"],
  ["1,200 行", "单帧编排函数 render_scene_with_vfx_batches"]
]
"""#)

和[能力覆盖树](../capabilities.md)相比（133 项已全部实证、100 项绿灯、跑通率 75.2%），下面的七维评估看的是**引擎级渲染语义的对齐深度**——例如头发、阴影和后处理在能力树上都已经“能出画面”，但在三瓣散射、多级联阴影与自动曝光上和原包仍有本质差别：

#audit.score_bars(r#"""
{"title": "各维度对标 FFXIV 7.x 真实还原度评估", "subtitle": "引擎级语义对齐评估（区别于能力树 75.2% 功能跑通率）", "rows": [
  ["资产格式 / 角色装配", 88, "green", "强"],
  ["AVFX 模拟与渲染", 82, "green", "强"],
  ["材质表面解码 / ColorTable", 78, "blue", "良"],
  ["音频 / TMB / CUTB 播放", 75, "blue", "良"],
  ["物理 / 动画驱动系统", 55, "amber", "缺 KD/IK"],
  ["光照 / BRDF / IBL / 阴影", 48, "amber", "架构差"],
  ["后处理 / SSS / AA / 湿润", 40, "red", "差异大"]
]}
"""#)

## 一、帧管线对比：FFXIV 7.x 原包 vs icexiv-renderer

把国服客户端的 DXBC 着色器和 EXE 里的渲染阶段串联起来，就能看出两条管线在出发点上的根本分歧：FFXIV 7.x 是标准的 **5-MRT 延迟光照（Light Pre-Pass）管线**，先把几何和材质属性落到 G-Buffer，再独立计算光照与次表面散射，最后才乘上反照率合成画面；而我们当前是在一个前向大着色器里一次性把表面、光照、雾和透明全都算完。

#audit.pipeline_compare(r#"""
{"title": "帧管线本质对比：FFXIV 7.x 原包（实测 DXBC） vs icexiv-renderer", "subtitle": "Light Pre-Pass 5-MRT vs Monolithic Forward", "rows": [
  {"name": "FFXIV 7.x 客户端（ffxiv_dx11.exe）", "tone": "info", "badge": "5-MRT 延迟光照", "steps": [
    ["real", "1. Z Prepass & 4-CSM / 全向阴影", "PASS_Z_OPAQUE · 硬件深度比较 + 云影 + 体积阴影 (VolumeShadow.shcd)"],
    ["real", "2. 5-MRT G-Buffer", "法线+ShaderTypeID / 粗糙度+金属+湿润 / 反照率 / 运动向量(MV) / 切线"],
    ["real", "3. Compute Hi-Z + 6-Pass GTAO + TAA", "CreateHierarchicalZ → GtaoPrefilter / Main / Denoise / TAA"],
    ["real", "4. 延迟光照（多类型光源）", "Directional / Point / Spot / Plane / Line → LightDiffuse + LightSpecular；含 Marschner 三瓣头发"],
    ["real", "5. 乘反照率前的 SSS & FurBlur", "subsurfaceblur 仅模糊 LightDiffuse 辐照度，雀斑纹理与高光完全锐利"],
    ["real", "6. PASS_COMPOSITE + CubeMapArray IBL", "乘 Albedo + 采样局部反射探针数组 + 输出 sqrt(HDR) 与逐像素辉光权重 o0.w"],
    ["real", "7. 水面细分 + SSR + 真实后处理", "WaterHS/DS + ReflectionRaytracing + AdaptLum + ToneMapLut + 时域 Glare + Disc DoF + TSCMAA/DLSS"]
  ]},
  {"name": "icexiv-renderer（6d2de466）", "tone": "warn", "badge": "单通前向 Ubershader", "steps": [
    ["hack", "1. 2-CSM + 2 点光阴影 + 8×3 SSAO → 拷进 Storage Buffer", "因材质组吃满 16 纹理槽，阴影、SSAO、风场被迫全拷进 visibility_words 手算 PCF"],
    ["hack", "2. 可选 MaterialDecal Seed 整场景重绘", "没有 G-Buffer，投影贴花必须额外重画一遍模型并写只读 StorageTexture"],
    ["approx", "3. 主通道 Forward Ubershader（34 绑定大一统）", "槽位俄罗斯方块 + flow0/1 劫持 + 软件双线性采 sphere_pixels；仅 1 主光 + 2 点光（无高光）"],
    ["hack", "4. 乘反照率后的 SSS 补丁", "fs_skin_guide 重跑 shade_material 仅拿引导数据；sss.wesl 直接糊含反照率和高光的最终画面"],
    ["hack", "5. 折射快照 StorageTexture + 平面镜像 + WBOIT 分段", "手写深度筛选双线性采折射；含非原包 WBOIT；反复开关 RenderPass"],
    ["good", "6. AVFX 粒子 / 软粒子 / 贴花 / 滤镜（最接近原包）", "多阶段排序 + 软粒子深度拷贝 + 镜头震动、径向与色差滤镜"],
    ["approx", "7. 静态相机 TAA + Vogel DoF + 5-Tap Bloom + PBR Neutral", "无运动向量导致转头拖影；单级 Bloom；固定曝光 + Khronos PBR Neutral 色调映射"]
  ]}
]}
"""#)

### 原包是怎么走完一帧的？

1. **深度预通与 5-MRT 几何铺底**：`PASS_Z_OPAQUE` 先立好深度，随后 `PASS_G_OPAQUE` 一次写出五张 G-Buffer，分别装下法线与 `ShaderTypeID`、粗糙度/金属度/湿润度、反照率、屏幕空间运动向量和切线。因为每个像素都记住了 `ShaderTypeID`（按 `128 B` 步长索引 `g_ShaderTypeParameter`），后面的光照阶段就能对皮肤、金属和头发自动分流。
2. **屏幕空间遮蔽**：计算着色器 `CreateHierarchicalZ` 先建出层级深度，再由 6 个 `Gtao*` 阶段接力完成预滤、主估算、去噪与时域累积，配合 `VolumeShadow` 提供大尺度体积阴影。
3. **延迟光照与乘反照率前扩散**：方向光、点光、聚光、面光与线光分通道累加进 `LightDiffuse` 和 `LightSpecular`。接着 `subsurfaceblur` **只对漫反射辐照度做跨像素扩散**，毛皮则走独立的 `FurBlur`——此时还没乘反照率，所以皮肤纹理和雀斑纹丝不动。
4. **表面合成与局部 IBL**：`PASS_COMPOSITE_OPAQUE` 把扩散好的漫反射乘上反照率、叠上高光并采样局部 `CubeMapArray` 反射探针；输出采用 `sqrt(HDR)` 中间编码，并用 `o0.w` 单独记录逐像素辉光权重，让不同发光体可以拥有独立的泛光强度。
5. **水面与显示链**：水面走硬件曲面细分（`WaterHS/DS`）、屏幕空间反射与独立焦散；后处理则串联起自动曝光 `AdaptLum`、保色相查表 `ToneMapLut`、带历史反馈的星芒泛光、圆盘景深，以及 TSCMAA / DLSS 抗锯齿。

### 肉眼可见的七道画质差距

把两条管线逐段拆开后，最终落在画面上的核心差距集中在七处：

1. **皮肤次表面散射顺序颠倒**：设反照率为 `A`、漫反射辐照度为 `D`、高光为 `S`、扩散核为 `K`。原包做的是 `A × K(D) + S`；而我们当前把已经合成好的画面直接喂给 `sss.wesl`，相当于做了 `K(A × D + S)`——而且固定在 profile 0（17-tap 核，半径上限 `1/36`）。虽然深度权重挡住了轮廓串色，但雀斑、毛孔和高光仍会被一并糊软。
2. **头发缺少三瓣散射与逆光透射**：原包 `directionallighting.shpk` 实现了 Marschner 头发模型，包含表面反射（R）、穿透（TT）、内部反射再出射（TRT）以及三高斯背光透射，顺着发丝转动视角时三组高光峰会自然分离。我们目前用的是单瓣各向异性 GGX，能拉长高光却造不出逆光通透感。
3. **多光源与阴影能力受限**：原包支持五种光源、4 级 CSM、全向点光阴影、云影与体积阴影。我们当前限死为 1 盏主光（2-CSM）+ 2 盏点光 + 2 个定向 effector，而且**附加点光只参与漫反射、不产生高光**——移动灯光掠过金属盔甲时，表面不会跟着亮起高光。
4. **局部反射探针与湿润系统缺位**：原包靠 `CubeMapArray` 探针随空间切换环境反射，并用 `g_WetnessParameter` 和 `g_RoofParameter` 联动屋檐遮雨与雨天粗糙度。我们除了水晶材质采样环境立方体之外，其余材质都依赖解析天空 IBL；水体虽有屏幕折射与平面镜像，但尚未接入硬件细分与独立焦散通道。
5. **自动曝光与色调映射语义不同**：原包用 `AdaptLum` 做时间自适应曝光，再用 `ToneMapLut` 按亮度求公共增益 `(1 - (1 - aL)^(adapted/a)) / L` 等比缩放 RGB，能很好保住高饱和度物体的色相；泛光也结合了逐像素权重和历史帧。我们目前是固定曝光 + Khronos PBR Neutral（从 `0.76` 开始压缩、去饱和系数 `0.15`）+ 单级 5-tap 高斯 Bloom，无法还原进出暗室的瞳孔适应感。
6. **缺少运动向量拖累时域算法**：没有 G-Buffer 运动向量，TAA 只能靠深度和上一帧相机矩阵反推重投影——相机不动时很稳，一旦角色转头或快速运镜就容易拖影。另外，当前支持的加权混合透明（WBOIT）在原包证据中并未出现，属于预览器自己的扩展能力。
7. **尚未独立接入的着色器包与驱动系统**：还有 8 个原包着色器尚未独立建模（`charactermultitile`、`bgdecal`、`bgskin`、`grass`、`grassdynamicwave`、`furblur`、`cloud`、`weather`），目前多由邻近路径近似替代；物理与动画侧，PHYB 链模拟也还覆盖不到 Bonamik、KineDriver 驱动骨、LookAt/AutoShake IK 以及 GPU 蒙皮连接变形。

## 二、“奇怪的 Hack”清点清单

为什么渲染器里长出了这么多别扭的实现？几乎每一处都能追溯到同一个起点：**单材质组把 WebGPU 的 16 个纹理槽和 16 个采样器槽吃干抹净了**。

#audit.diagnosis_table(r#"""
{"title": "代码架构与“奇怪 Hack”核心诊断表", "subtitle": "按维护成本与架构扭曲程度排序", "rows": [
  ["单一 34 绑定大一统材质组", "bad", "P0 根源", "16 纹理槽贴顶 → 阴影/SSAO/风场塞进 `visibility_words`，sphere 手写软件双线性，tile/detail 拼 2D 图集，折射退化为 StorageTexture，同槽多义互借", "先迁 GPU ColorTable 减压，再按材质族拆 5 套独立 `@group(1)`，每套压到 6–10 槽"],
  ["VertexOutput flow0/1 劫持", "bad", "P0 脆弱", "`shaders/main.wesl` 把副切线、水晶发光、6 路皱纹、面妆 UV、水深全塞进同一插值槽，并靠 `!debug_flow` 特判防冲突", "随材质族拆分独立 VS/FS 入口，各自声明干净的 `VertexOutput`"],
  ["1,200 行帧主函数与 68 字段上下文", "bad", "P0 泥球", "`context.rs` 反复 `drop(render_pass)`、4 处重复 MSAA resolve 判定、热路径每帧建 BindGroup、帧尾无条件全屏拷贝", "按生命周期拆上下文 + 引入轻量 Pass 编排器 + 缓存 BindGroup 与按需拷贝"],
  ["Post-Albedo SSS + 重跑全着色", "warn", "P1 语义错", "`fs_skin_guide` 调用完整 `shade_material` 只为借用裁剪和深度；`sss.wesl` 直接糊最终含反照率与高光的画面", "引导通道拆出轻量裁剪路径；若升级双目标/G-Buffer，改为乘反照率前扩散辐照度"],
  ["巨型文件与 API 组合爆炸", "warn", "P1 债务", "`playback.rs` 34.4k 行、`model.rs` 8.6k 行；`ModelMaterial` 142 扁平字段；`VfxPlayback` 16 个推进入口", "拆分内联测试至独立文件；`MaterialKind` 枚举化；收敛为单一 `VfxFrameInputs`"],
  ["双轨装配与历史命名残留", "info", "P2 整洁", "`outfit.rs` 同时维护合并版与逐件版穿搭规则；通用渲染层仍遍布 `weapon_*` 历史命名；混杂非原包 WBOIT", "抽取统一遮蔽规划核；全面去 `weapon_*` 命名；明确区分原包对齐与预览扩展"]
]}
"""#)

下面逐一拆开这七类典型 Hack，看清它们到底别扭在哪：

### 1. 阴影、SSAO 和风场挤进一维 `visibility_words`

因为片元阶段已经拿不出纹理槽给阴影图和 SSAO 图，渲染器只能在渲染完阴影和 AO 之后，把它们从纹理里拷进 `@group(0) @binding(2)` 的一维浮点数组 `visibility_words: array<f32>`，再把风场数据追加到数组尾部、拿一个浮点字段记录字偏移。着色器里不得不自己算级联地址和手工 PCF；往后只要改动任意一段布局，CPU、顶点和片元三处地址偏移必须同步修改，极易出错。

### 2. 34 个绑定里的“槽位俄罗斯方块”

为了把二十来种材质塞进同一套 `@group(1)`，渲染器发展出两套权宜之计：一是**软件模拟硬件采样**——`sphere_pixels` 被手动解包做软件双线性插值（而且两处调用分别需要 clamp 和 wrap），Tile/Detail 把成对贴图拼成 2D 大图集再手算梯度，折射则退化成只读 StorageTexture 逐像素 `textureLoad`；二是**同一个绑定槽根据材质类型轮流扮演四五个角色**：

| 材质绑定槽 | 常态角色与借用优先级 |
| --- | --- |
| `binding 9` · `tile_properties` | Tile 属性 → 双层材质改读第二层底色 |
| `binding 10` · `sheen_properties` | 皱纹法线优先 → 水面第二波 → 第二层法线 → Sheen |
| `binding 11` · `sphere_properties` | 丝袜底层皮肤漫反射 → 第二层镜面 → Sphere 属性 |
| `binding 15` · `colorset_diffuse` | 丝袜皮肤法线优先 → 颜色坡道 → 回退到 `face_view` → Aura 可覆盖 |
| `binding 16` · `multi_map` | 丝袜皮肤遮罩 → 皱纹遮罩 → Toon 坡道 → Scroll 眼神光 → 原 Multi |
| `dissolve_slots` 借槽 | 噪声优先借 Tile（17/29），扭曲优先借 Detail（18/30），空闲时回退 Multi（16/28） |

因为先按材质建组、再由特效覆盖，单看某一份结构声明根本判断不出一个槽位在运行时装的到底是谁。

### 3. `VertexOutput` 的 `flow0 / flow1` 多义劫持

顶点到着色器的插值槽只剩 `14 / 15`，`shaders/main.wesl` 于是把 `flow0` 和 `flow1` 变成了“万能杂物箱”：丝袜往里写副切线和顶点色，水晶往里写发光增益，皮肤往里塞 6 路皱纹权重和面妆 UV，水深又另占 `flow1.w`。更尴尬的是，为了不破坏流向调试视图（模式 26、27），代码还专门加了 `!debug_flow` 保护分支——顶点和片元两端只要对分支理解差一点，画面就会静默错乱。

### 4. `fs_skin_guide` 为了一步裁剪重跑整套着色

皮肤扩散引导通道只需要覆盖率、投影缩放 `P00/P11` 和线性深度，但为了复用 dissolve 和 Alpha discard 的裁剪逻辑，`fs_skin_guide` 直接调用了完整的 `shade_material`，算完再把颜色丢掉。即便着色器编译器能裁掉一部分死代码，这种写法在结构上依然极不健康——主表面、阴影和引导通道本该共用一个独立的轻量覆盖判定函数。

### 5. 1,552 B 扁平大 Uniform 与静态表绑死相机

材质 Uniform 在 WGSL 和 Rust 两端各铺了 95 个字段（含占 3 槽的 `whitecap_layers`，实为 **97 个 `vec4`、1,552 B**），到处充斥着多义复用与魔法哨兵值（例如 `cloth_params` 同时混装球图层数、布料、虹膜和宽度，靠负 `w`、`-1` 和浮点枚举做分支）。另外，一套完全静态的 2,048 B 建筑噪声表 `bg_noise_table` 被塞进了每帧更新的相机 Uniform 布局里，本应拆出独立静态缓冲。

### 6. 热路径每帧重建 BindGroup 与无条件全屏拷贝

主渲染循环里，即使场景里根本没有 VFX，每帧还是会新建一次 `scene_copy_bind_group`；帧尾更是**不管有没有下一帧消费者**，一律把整张 `scene_texture` 全屏拷贝进 `previous_scene_texture`。这两处都应该改为按视图版本缓存、按需声明历史依赖。

### 7. 反复重绘与透明分段耦合

在一个同时开启 2 级方向光阴影、AO 深度、贴花种子、主颜色和皮肤引导的场景里，同一个可见皮肤模型一帧最多会被提交 **6 遍**（如果落入水面平面镜像则是 **7 遍**）。同时，WBOIT 累积和合成被硬插在透明物体排序循环中，反复打断并重建 RenderPass，让“透明怎么排”和“帧目标怎么切”死死纠缠在一起。

## 三、代码架构的简洁性与工程品味

截至 `6d2de466`，整个仓库（`src/` + `crates/`）共有 **216,724 行 Rust 代码**，生产与测试体量大致各占一半（约 11.6 万行生产代码、10.1 万行测试代码）。对比 [12 月 4 日技术债审计](2026-12-04-renderer-tech-debt-audit.md)，当年最臃肿的 1.7 万行旧数据加载器已经彻底移出榜单，现在增长最快的体量转移到了**模型语义和 GPU 帧编排**：

| 前十大生产文件 | 近似生产行 | 文件总行 | 较 12/04 变化 |
| --- | ---: | ---: | ---: |
| `crates/avfx/src/sim/playback.rs` | 8,348 | 34,432 | +292 |
| `crates/avfx/src/sim.rs` | 6,861 | 17,097 | +21 |
| `crates/avfx/src/parser.rs` | 6,468 | 12,295 | +7 |
| `src/assets/model.rs` | 5,212 | 8,647 | +1,260 |
| `src/render/model/context.rs` | 4,693 | 4,890 | +890 |
| `crates/avfx/src/sim/trace.rs` | 3,311 | 4,913 | — |
| `src/render/model/vfx.rs` | 2,929 | 4,287 | — |
| `src/assets/loaders/material.rs` | 2,919 | 3,061 | — |
| `crates/avfx/src/sim/particle_curves.rs` | 2,503 | 2,503 | — |
| `src/render/model/vfx_attachments.rs` | 2,168 | 7,522 | +540 |

### 值得守住的好设计

推倒重来并不明智，仓库里已经有三块非常扎实的设计边界，重构期间必须守住：

- **三层核心职责清晰**：比起早期 37 个字段大杂烩的 `EffectPlayer`，现在 `Assets` 管共享资源身份、`Scene` 管实体与时钟、`Renderer` 管 GPU 生命周期，共享资产已经能独立于单个场景存活。
- **纯算法模块高度内聚**：像 `physics.rs` 的碰撞扫掠、`world_environment.rs` 的天气时间采样、`audio/hca/decoder.rs` 的分层解码，都可以用极小的独立输入精准定位问题。
- **管线懒编译方向正确**：`v0.2.3` 引入的按需编译大幅降低了浏览器首帧卡顿，将来按材质族拆分后，依然必须坚持按需编译，绝不一次性预热所有管线组合。

### 五个真正拖慢迭代的维护瓶颈

1. **帧状态与编排搅成一锅粥**：`ModelRenderContext` 膨胀到 68 个字段，核心主函数 `render_scene_with_vfx_batches` 长达约 1,200 行；MSAA resolve 在主颜色、雾后、透明和 OIT 四处各判一遍，Opaque 与 Cutout 几乎复制了相同的绘制循环。
2. **文件边界跟不上职责**：`playback.rs` 前 8,300 行是模拟逻辑，后面拖着 2.6 万行内联测试；打开文件检索、做局部重构都很沉重（拆 `parser.rs` 时需注意尾部 180 行仍是生产代码，不能在首个测试块处截断）。
3. **新增一个材质特性要横穿八个文件**：`ModelMaterial` 已经堆了 **142 个公开扁平字段**，靠一堆布尔值和哨兵字段拼凑材质类型（甚至允许构造互相矛盾的状态）。每次加一个小特性，都要从加载器、模型预处理、默认参数、绑定上传、WGSL 布局、顶点插值、采样一直改到着色器，全链八个文件无一幸免。
4. **入口按参数组合爆炸**：`VfxPlayback` 累计了 **16 个公开推进/更新入口**（其中 4 个以 `update_to_with_` 开头），`ModelRenderer` 也有 6 个构造和 5 个设置入口，调用方不得不对着骨架、相机、Binder 的排列组合选函数名。
5. **重复逻辑与历史命名残留**：`fs_refract` 和 `shade_material` 重复写了一遍表面处理；`outfit.rs` 同时维护“合并模型”与“逐件加载”两套穿搭组织，遮蔽与默认身体槽规则极易漂移；通用渲染层里依然残留着 `weapon_*` 命名，很容易误导新读者。

## 四、分阶段演进路线

结合“架构清爽度”和“预览/引擎画质目标”，后续演进分成节奏分明的三步走：

#pele.diagram(r#"""
flowchart TB
    p1["第一阶段 · 去 Hack 架构清理<br/>GPU ColorTable → 拆上下文与编排 → 五族材质与硬件纹理 → 清理 API 与命名"]
    p2["第二阶段 · 缩小预览画质差距<br/>Marschner 三瓣头发 · KineDriver 驱动骨 · Pre-Albedo SSS · 原包 ToneMapLut"]
    p3["第三阶段 · 迈向完整引擎（按需投入）<br/>Light Pre-Pass G-Buffer · 运动向量驱动 TAA/GTAO · CubeMapArray 与湿润系统"]

    p1 -->|"卸下槽位与泥球包袱"| p2
    p2 -->|"仅在需要完整场景 / 多灯 / 过场时"| p3
"""#)

### 第一阶段：解除绑定与编排耦合（已落地为「去 Hack 架构重构」系列）

这一阶段不追求引入炫酷新特效，目标是把最扭曲架构的根源债一口气还清。详细执行与每步实测已经独立拆解至[去 Hack 架构重构](../refactoring/README.md)专区：

- 先把 ColorTable 迁回 GPU 实时查表并收拢共享采样器（[Step 0](../refactoring/00-gpu-color-table.md)），从源头释放显存和采样器预算；
- 再把 `ModelRenderContext` 按生命周期拆成“持久设备与管线缓存 / 尺寸相关目标 / 单帧输入”，引入轻量 Pass 编排器集中管理 resolve、load 与按需历史拷贝，并剥离 `fs_skin_guide` 的轻量裁剪路径；
- 随后按五大材质族拆分独立的 `@group(1)` 布局、入口与 `MaterialKind` 枚举，让阴影、SSAO、球图、图集和折射回归硬件原生采样，顺带终结 `flow0/1` 劫持：

| 材质族 | 独立负责的材质与输入 |
| --- | --- |
| `CharacterPbr` | 装备、ColorTable、Tile 与 Detail |
| `CharacterOrganic` | 皮肤、头发、虹膜、皱纹与面妆 |
| `EnvironmentBg` | BG 双层、植被、动态波纹与天气 |
| `Optical` | 水体、玻璃、水晶、反射与折射 |
| `Special` | 光柱、垂直雾与特殊覆层 |

- 最后收敛 `VfxFrameInputs` 单一推进入口、统一 `outfit.rs` 遮蔽规划核、拆出巨型测试文件并清理 `weapon_*` 历史命名。

### 第二阶段：补齐预览画质最显眼的短板

架构理顺之后，如果希望角色和装备预览再上一个台阶，性价比最高的四项投入依次是：

1. **Marschner 头发与 KineDriver 驱动骨**：用固定发型的逆光转台和关节极限姿势检验三瓣高光峰位与形变自然度。
2. **Pre-Albedo 皮肤扩散**：将漫反射辐照度拆进独立 MRT，按原包 profile 扩散后再乘反照率、加高光，彻底保住雀斑边缘与鼻翼锐度。
3. **可选原包 `ToneMapLut` 色调映射**：补齐暗室出门等亮度过渡序列的色相保持与辉光比。

### 第三阶段：仅当走向完整场景与过场时再投入

如果未来需要支持大地图多光源、连续运镜或雨天进出室内的无缝过渡，再引入完整的 Light Pre-Pass G-Buffer、基于前帧骨骼输出的运动向量（服务 GTAO / TAA）以及 `CubeMapArray` 与屋檐湿润系统；如果产品定位始终聚焦于单品与角色预览，在第二阶段优雅止步即可。

---

## 附录：取证边界、统计口径与代码索引

- **客户端取证存证**：
  - 国服 `ffxiv_dx11.exe` SHA-256：`15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`；`rea 7.1.0` Evidence ID：`ev_ee075e0e43b07470eb92c87b5d8ed64c70ff5d5498eda62c16907b8d28090a1e`。
  - 便携 PE 提取定位了 272 个 `shader/sm5/*`、60 个 `.shpk`、15 个 `PASS_*` 和 87 个 `Client.Graphics` / `ResourceHandle` 条目。
  - 使用 `vkd3d-compiler` 一手反汇编了 `directionallighting.shpk`、`subsurfaceblur.shpk`、`character.shpk`（G-Buffer / Composite）、`ToneMapping.shcd`、`ToneMapLut.shcd`、`GlareSource.shcd`、`BrightPassFilterUpdate.shcd`，并核对了 `pointlighting`、`spotlighting`、`planelighting`、`linelighting`、`furblur`、`skin`、`hair`、`bg`、`water`、`watercaustics` 的头部与资源绑定。
  - **边界说明**：本机未配置 Ghidra / IDA 等原生反编译后端，跨 Pass 顺序基于读写依赖重建，未能采集真实游戏逐帧 GPU Capture 与耗时；顶层的百分比区间与七维分值为工程综合判断。
- **代码行数统计口径**：
  - 仓库总行数 `216,724` 为 `src/`（118,749 行）与 `crates/`（97,975 行）的物理行总计（含注释、空行与内联测试，不含独立集成测试、示例、工具与根脚本）。
  - 十大生产文件表采用“剔除 `tests` 目录、`*tests.rs` 及顶层 `#[cfg(test)]` 内联模块”的可复算口径（全库约 `120,062` 行，故与快照生产/测试拆分存在少量口径差）。
- **核心代码位置索引（均指向基线 `6d2de466`）**：
  - 资源上限与绑定：`src/render/model/context.rs:1077–1098`、`shaders/bindings.wesl:6–265`、`src/render/model/material/bind_groups.rs:70–1537`
  - `visibility_words` 与 `flow0/1`：`shaders/visibility.wesl:1–58`、`src/render/model/visibility.rs:245–606`、`shaders/main.wesl:35–147`
  - 皮肤引导与 SSS：`shaders/main.wesl:318–324`、`src/render/model/sss.rs:38–67`、`shaders/sss.wesl:10–46`
  - 上下文与帧主函数：`src/render/model/context.rs:623–692`、`3005–4215`
  - 材质字段与入口膨胀：`src/assets/model.rs:746–1044`、`crates/avfx/src/sim/playback.rs:921–1569`、`src/assets/loaders/outfit.rs:340–400` / `1042–1112`
