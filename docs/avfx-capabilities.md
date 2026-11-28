# AVFX 诊断与预览能力

常驻特效清单把解析器和播放器的提示分成两类：`diagnostics` 是实际未接通或被跳过的路径，`notes` 是预览已经选择并记录的近似或回退行为。两者都不等同于视觉验收。下表按类别列出责任层和预览处理方式。

| 诊断 | 数据层 | 渲染层 | 预览处理 |
| --- | --- | --- | --- |
| `bATM=1` 无逐粒子色调阶段 | 解析开关 | `compose_color` 按组标志应用曝光倍率 | 宿主可传 `setParticleTone`；未传时使用中性曝光。解析器旧诊断被过滤 |
| `EnvT`／`DirT` 光照选择 | 解析类型 | scene 组标志在预览主光下调制粒子 RGB | 使用相机主光，不声称等同 Apricot 场景 |
| `bAFg=1` 粒子雾 | 解析开关 | scene 组标志与中性棚雾 | 距离雾为预览近似，不含客户端场景参数 |
| `AvfxMain.DLST/PL1S/PL2S`、`bLTS` | 解析光源选择 | scene 将全局光源接入组标志 | 预览主光；不是逐光源复刻 |
| Binder `bFTO`／`bTSc`／`bVSd`／`bTSd` 等 | 仿真已消费 | 通过 binder target/缩放链 | 旧解析诊断被过滤 |
| `Bind[].PrpS.Pos` 位置动画 | 仿真已消费曲线 | 通过 binder target | 旧解析诊断被过滤 |
| `Bind[].Data` 完整 motion | 保留原始数据 | 只使用已实现的 spring／carry 等字段 | 仍保留诊断 |
| `DOTy`／`DpOf` 深度偏移 | 写入 packet | Quad、Mesh、Disc、Polygon、Line、Laser、Polyline、Decal、DecalRing 的顶点偏移 | 这些几何的旧警告被过滤；`ModelSkin` 整体跳过，不单独计数 |
| `bNea`／`bFar`、`bOSt` 裁剪 | 解析并随定义携带 | 按相机或效果根（`FaBP`）计算 1.5 次方近/远淡出；全局 `NCB/NCE/FCB/FCE` 用线性 ramp | 顶点/实例颜色按 fade 缩放；旧警告被过滤 |
| `DsSp` 软粒子 | `SPFR` 随文件/定义携带 | Quad/Mesh/Polyline 走场景深度软淡出；Decal/DecalRing 在投影深度重建后同样淡出 | 旧警告被过滤 |
| `ICSK` 黏着系数 | 解析并保留 | 目前按 `PICd` 完整跟随 | 归入 `notes`（预览近似） |
| `VRY` 等方向曲线 | 连续积分近似 | 使用采样结果 | 归入 `notes`（预览近似） |
| `Efct[].Data` 点光/平行光 | 保留 payload | 采样为两个预览点光，作用于角色模型与 VFX 粒子着色 | 其他 effector（模糊、色散、相机震动）仍保留诊断 |
| `ModelSkin` Aura | 保留目标和表面接口 | 主手／副手表面绑定 Aura overlay；角色身体表面尚未注册 | 主手/副手目标的旧警告被过滤；身体目标保留诊断 |
| AVFX 纹理/模型索引越界 | 解析期校验 | 越界项保留原始引用，绘制回退到安全纹理 | 归入 `notes`（回退采样） |
| `Smpl` Line 注入方向 | `SimpleSlot` 已求值 SIDT 1..5 与 `bBnP` | 使用槽位速度生成线段端点 | 本仓库 vendored 数据修订放开旧的解析门槛 |

## 分组标志

`scene::VfxParticles` 为每个输入 packet 携带 `VfxParticleStyle`。Quad 从定义下标取值；Mesh 通过 `ParticleMaterials` 在私有播放副本的 `DOTy` 槽中携带定义下标，采样后恢复原始 authored 值。`VfxGroupKey` 把雾、环境光、平行光作为独立分组维度，因此相同贴图但不同光照/雾的实例不会被错误合批。

`vfx.wesl` 的组标志位：

- bit 19：`bAFg`/全局雾
- bit 20：`EnvT`/全局环境光
- bit 21：`DirT`/全局平行光（含 `AvfxMain` 选择）

这些标志只影响前向粒子颜色；decal、G-buffer、Aura 和宿主材质保留各自的路径。

## 剩余工作

裁剪 ramp 与 FViewer 参考预览器一致：客户端 `apricot_shape/powder/model/decal` 的像素着色器只带 `g_PS_InstanceExtraParameters`、`g_ToneMapParameter`、`g_PS_DofCocParam` 等文档参数，没有逐粒子近/远裁剪常量，因此这部分按场景/CPU 侧距离淡出处理。点光 effector 复用客户端 `Efct` 的颜色、距离和衰减字段，但预览没有完整世界光场，只作用于模型和 VFX 着色。

当前 2034 个物品、2349 个效果部分的 `diagnostics` 已清零，`notes` 为 217 条（107 个物品）。仍未实现的是更大的引擎能力，而不是这些清单里的条目：角色身体表面 Aura、非点光 effector 的后处理（模糊/色散/相机震动）、`DsSp` 以外需要屏幕拷贝的自定义路径。`notes` 记录预览已明确选择的近似或回退：ICSK、方向曲线、地面继承、Linear binder、越界纹理回退采样。
