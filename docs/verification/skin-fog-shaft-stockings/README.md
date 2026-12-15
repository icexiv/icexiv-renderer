# 国服皮肤、垂直雾、光柱与丝袜材质验证

国服 Win32 SqPack `2026.11.25.0000.0000`，客户端 `ffxiv_dx11.exe` SHA-256 为 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。只读静态反汇编按 PE 映像基址 `0x140000000` 记十六进制 RVA。对照图由 NVIDIA GeForce RTX 4070 Ti SUPER、Vulkan 620.85.02 渲染，验证同机位参数响应。尚无客户端同机位 HDR 真值，四项保留 `partial / visual-verified`。

## 原包索引与指令

从 `050000.win32.index` 按目录哈希枚举 `shader/sm5/shpk` 的 64 个 ShPk，解析资源表、代码区和各阶段偏移，VS 跳过 8 字节前缀后读取 DXBC。查找 `g_SamplerSubsurfaceKernel` 命中 subsurfaceblur 和 directional、point、spot、plane、line 五个 lighting 包，未找到独立 sss 或 deferred 皮肤模糊包。后处理依据读 t4 漫反射与 t5 核的 subsurfaceblur。以下偏移及长度为解包后文件内十进制字节。

| SHPK | DXBC 起点 / 长度 | 数据流 |
|---|---|---|
| skin | PS14 2326768 / 10228 | cb4[0..2] 六次 dp2，t4.rgba 和 t3.ba |
| subsurfaceblur | PS0 2428 / 13452，PS2 16936 / 13424 | t0 视深，t1 步长 128 的参数，t2 类型，t3 散射率，t4 光照，t5 核 |
| verticalfog | PS0 20144 / 6616，PS5 47860 / 7804 | cb3[2..9]，t1 天空，t2 运行时雾权重 |
| lightshaft | VS0 1236 / 3592，VS1 4836 / 4796，PS0 9632 / 964 | cb1[3].x，cb4[7].rgb，双贴图相乘 |
| characterstockings | VS2 176348 / 4848，PS1 480172 / 17520 | v4 TEXCOORD1、v6 TANGENT，PS t1/t2/t3 和 cb6 |

## 皮肤

维斯纳的四张图已按 [皮肤 Alpha 裁剪](../skin-alpha-cutout/README.md) 更新。皱纹计算在 PS44 中保留，PS14 对应关闭裁剪的变体。

- RVA `276759`、`276850–276a7e`、`2f3200` 对应专用骨与变换读取。按 `j_f_wrinkle_a_r`、`j_f_wrinkle_a_l` 顺序取混合后的局部平移 xyz 和缩放 xyz，各减 1。没有对应骨的一侧为零。PS14 用 `saturate((-B.w, B.w))` 选侧，六个乘积取最大后才饱和。单测单侧交错写入到 1.5，同时移动眉骨，验证排序、无提前截断和覆写恢复。
- `c0801f0209_fac` 配 `f0210/angry_wrk.pap` 末帧，两侧均约为 `[1,1,1,0,0.965692,0]`。两侧相同的原包姿态不能单独证明左右顺序。c0101 flash 与 c0201 laugh 使用 f0002，六对均零，固定姿态下开关皱纹逐像素一致。
- RVA `2c3dcf` 绑定核，`2c4d83`、`2d4563` 加载 `common/graphics/texture/-sss_kernel_ssst.tex`。RVA `27c3c5` 附近的参数与 `common/graphics/chara_shader_param.spm` 对应。样本 skin PS14 的 cb0[2].w 为类型 1，SPM 记录 `0x1e0` 的 ProfileID、Width、Power、UseSubSurfaceRate 为 0、0.5、1、0。测试从原包读取 SPM 和 32×64 RGBA16F 的第 0 行第 13 至 21 列，核对 WGSL 全部 36 个值。
- 令 `p = Width × P00`，`r = min(0.01 × p / viewZ, 1/36)`。PS0 横向 UV 步长为 `r × P00 / P11`，PS2 纵向为 r。每个偏移乘 A，取正负两点，中心一次。邻点按 `saturate(30 × p × abs(ΔZ))` 回混中心，类型不符取中心。当前以完全覆盖的皮肤引导近似类型测试，4× 边缘不满覆盖时保留场景。输入是合成 HDR，按整像素取样，未拆出客户端漫反射附件，也未验证其他 profile。

| 列 | 偏移 A | R | G | B |
|---:|---:|---:|---:|---:|
| 13 | -0 | 0.536132812 | 0.624511719 | 0.748535156 |
| 14 | 0.03125 | 0.0324401855 | 0.065612793 | 0.0532531738 |
| 15 | 0.125 | 0.0582275391 | 0.0659790039 | 0.0411071777 |
| 16 | 0.28125 | 0.0570983887 | 0.0287322998 | 0.0172729492 |
| 17 | 0.5 | 0.0347290039 | 0.0151062012 | 0.00871276855 |
| 18 | 0.78125 | 0.0216217041 | 0.00794219971 | 0.0037689209 |
| 19 | 1.125 | 0.0144577026 | 0.00317192078 | 0.00106334686 |
| 20 | 1.53125 | 0.0100326538 | 0.000914573669 | 0.000275611877 |
| 21 | 2 | 0.00317382812 | 0.000134706497 | 3.76701355e-05 |

## 垂直雾

| RVA | 复核内容 |
|---|---|
| 082228–082249，068720，0715bd–071649 | ENVB 轨 13 的 +8、+12、+16 进入起点、千分斜率、第二段起点。首段上限为颜色 alpha / 255 |
| 076fb2–077018，360643–360680 | 环境状态经 +450c、+4508 搬入 +d8、+e0，分别为首段起点和已缩放斜率 |
| 077032–0770ba，2790f7–279184 | 两层密度分别乘 0.01，衰减乘 0.05 |
| 278455，27a9a7，3696d0–3698d5 | 高度雾路径动态写 RG16F，R 为 max(0,min(cap,(viewZ−start)×slope))，G 为 0 |
| 369615–369660，278d34，279209–27921b | cb3[9] 默认上界 0.2、下界 −1、强度 0.5，上传区间倒数 |

PS0/5 将环境色乘 `1 − 0.5 × saturate((0.2 − ray.y) / 1.2)`，再按高度权重 H 混入散射，最终用 max(H,R) 合成。直接计算首段，删除旧估算表及其缓冲。没有模拟半精度表格的采样量化、远端截断、独立最小透射率或动态抑制参数。另一路 `368600`、`3687b0–36886a` 写入非零 G，需要第二段和逐帧天空缓冲，尚未接入。

样本 `bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl` 使用 e1h1 天气 4 的 61200 秒与天气 1 的 0 秒。原始距离三元组分别为 (20,3,600)、(100,0.5,700)。对照关闭/开启 vertical_fog_sky，实例强度 (0.35,0.8)，俯视、平视、仰视 pitch 分别为 0.65、0、−0.1，仰视额外上移 0.4 半径保证雾面在画面内。夜间原参数下单独移除 R 未产生像素差。day-ramp 保留日间距离参数，将两层高度密度置零，比较 cap 为零与原值。

## 光柱

`278d80–278e83` 的历史值为上帧 × 0.9 加输入 × 0.1，开启时倍率为 `clamp(0.7 × sqrt(history), 0.1, 2)`。上传 `2799f5–279a26` 仅分支值 0x1e 读取 +8dd8，其他写 1。宿主可提供已适应亮度，默认关闭。实例更新 `2ae268–2ae326`、`2ae4b7` 按低位红、绿、蓝除 255，乘强度与 `1 − saturate(distance / far)^8`，far 是平方上限的平方根。使用 JointStorageHeader 原有三个填充字。Type1 另按 `2aea40–2aeaef` 对 Y 非负的方向取反，并乘天气日照色。历史、远距和实例色尚需宿主同步。

Type0 用 s1d4_u2_shaf1，Type1 用 com_lightshaft_00。固定黑底、白色主光、方向 −Z。common 比较倍率 1 和 0.35，rgb 比较白色和 (255,64,32)，fade 比较无界与 far=0.01。仅改变预览主光强度时两类均逐像素一致。

## 丝袜与 WebGPU 预算

完整敖龙女 c1401，部族 11，装备 model_main 65706、槽 7，复用 `c0201e0170_dwn` 与同一角色 `mt_c1401b0001_a` 的身体三图。VS2 将 TEXCOORD1.xy 送入 o3.w/o4.w，第二切线基取 TANGENT0。PS1 底色为原始漫反射和身体色系数分别平方，乘顶点绿平方，按法线 B 混入肤色。RG 重建法线，遮罩 R 乘顶点蓝平方，G 用作粗糙度。按 `blend × cloth + (1−blend)² × skin` 合成。未覆盖额外身体 TileOrb、贴花和多身体选择。缺图或槽冲突保留肤色回退。全身图仅取消身体作为供图者的资格。近景仅将丝袜 UV2 固定为零。能测得纹理响应，未据此认定每一片鳞纹都与客户端相同。

| 组 | 采样纹理 binding 与用途 |
|---|---|
| 1 材质 | 1 底色、2 法线、3 遮罩、4 自发光、5 高光、6 次层底色 |
| 1 材质 | 7 次层法线（身体法线）、8 次层高光（身体漫反射）、9 面妆、10 Multi（身体遮罩）、11 Tile 数组、12 Detail 数组、13 索引、14 Cube |
| 3 叠加 | 1 overlay 数组 |

组 0 是相机，组 2 是关节与实例。[Step 0](../../refactoring/00-gpu-color-table.md) 将组 1 的 15、16、17 分配给 Sphere 缓冲、纹章缓冲和行表。主片元入口共 15 张采样纹理，组 1 的 18–22 和组 3 的 2 共 6 个采样器。主通道使用 0 个存储纹理、4 组、14 个跨阶段位置。独立 SSS 每遍 2 个采样纹理、0 采样器、0 存储纹理、1 组。无新增布局或管线，单件 #30690 1×/4× 冷启动断言检查扩散、镜像、折射、OIT 与环境资源。

## RTX 对照

图中从左至右依次为控制、实验、绝对差放大 8 倍。每幅 384×384，按放大前 sRGB8 最大通道差计数，忽略 alpha。未标采样数时为 1×。同一行仅比较渲染器中的单项变化。设置 `XIV_OPTICS_IMAGES` 为已有目录，运行 `cargo test --locked --features gpu-tests --lib material_optics_tests -- --nocapture` 可导出。

| 对照图 | 变化像素 | 差 ≥ 8 | 峰值 |
|---|---:|---:|---:|
| [c0101-flash-sss-1x](c0101-flash-sss-1x.png) | 60322 | 1952 | 40 |
| [hairline-1x](hairline-1x.png) | 26205 | 1223 | 33 |
| [c0101-flash-sss-4x](c0101-flash-sss-4x.png) | 59920 | 1761 | 40 |
| [hairline-4x](hairline-4x.png) | 26006 | 1123 | 33 |
| [c0201-laugh-sss-1x](c0201-laugh-sss-1x.png) | 48961 | 2454 | 53 |
| [c0201-laugh-sss-4x](c0201-laugh-sss-4x.png) | 48604 | 2343 | 52 |
| [c0801-angry_wrk-wrinkles-1x](c0801-angry_wrk-wrinkles-1x.png) | 25775 | 899 | 37 |
| [c0801-angry_wrk-sss-1x](c0801-angry_wrk-sss-1x.png) | 52359 | 2754 | 42 |
| [c0801-angry_wrk-wrinkles-4x](c0801-angry_wrk-wrinkles-4x.png) | 25911 | 872 | 37 |
| [c0801-angry_wrk-sss-4x](c0801-angry_wrk-sss-4x.png) | 51806 | 2562 | 41 |
| [fog-day-down](fog-day-down.png) | 22886 | 4279 | 11 |
| [fog-day-ramp](fog-day-ramp.png) | 22886 | 22886 | 107 |
| [fog-day-level](fog-day-level.png) | 1751 | 1743 | 11 |
| [fog-day-up](fog-day-up.png) | 3608 | 3171 | 14 |
| [fog-night-down](fog-night-down.png) | 22886 | 22048 | 14 |
| [fog-night-level](fog-night-level.png) | 1751 | 1698 | 14 |
| [fog-night-up](fog-night-up.png) | 3608 | 3431 | 16 |
| [shaft-type0-common](shaft-type0-common.png) | 23586 | 9217 | 66 |
| [shaft-type0-rgb](shaft-type0-rgb.png) | 26123 | 11937 | 113 |
| [shaft-type0-fade](shaft-type0-fade.png) | 25509 | 10131 | 127 |
| [shaft-type1-common](shaft-type1-common.png) | 19570 | 9299 | 45 |
| [shaft-type1-rgb](shaft-type1-rgb.png) | 23515 | 11614 | 66 |
| [shaft-type1-fade](shaft-type1-fade.png) | 23420 | 10893 | 79 |
| [c1401-e0170-1x](c1401-e0170-1x.png) | 3595 | 2391 | 24 |
| [c1401-uv2-1x](c1401-uv2-1x.png) | 28714 | 104 | 18 |
| [c1401-e0170-4x](c1401-e0170-4x.png) | 3666 | 2375 | 24 |
| [c1401-uv2-4x](c1401-uv2-4x.png) | 28741 | 104 | 18 |

## 验收记录

- `cargo check --locked --workspace --all-targets` 和 `cargo check --locked --target wasm32-unknown-unknown --lib` 通过。Rust 命令均使用 nix develop 和外置目标目录。
- `cargo test --locked --workspace` 合计 1909 通过、0 失败、147 忽略。`XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests` 合计 790 通过、0 失败、123 忽略，包括 `retail_30690_standalone_skips_diffusion_and_planar_passes` 与 `hidden_optical_batches_allocate_nothing_1x_4x`。
- 新增 `retail_skin_kernel_matches_profile_zero`、`retail_stockings_body_maps_uv2`、`retail_lightshaft_common_and_instance`、`retail_vertical_fog_view_angles`。另更新 `retail_expression_diffusion_and_wrinkles_1x_4x` 和 `wrinkle_pairs_follow_face_locals_and_resume_after_override`。复跑逐文件比对全部 27 张 PNG 及统计值一致。
- Chromium 无头 SwiftShader 的 Dawn/Tint 使用 `node scripts/check-webgpu-wgsl.mjs --deny-warnings` 校验 14 个模块，0 错误、0 警告。能力目录 `build.py --check` 通过，Python 9 项、Node 7 项均通过。
