# Crystal 材质的模型环境立方图

五件家具的原生默认装配均选中了实际 MTRL 的 `g_SamplerEnvMap`。五件在两个机位都测到了环境采样导致的像素变化。环境图只在绑定有效 Cube 的 crystal 材质上参与预览。

## 逐件结果

原始画面为 512×512。A、B 两列统计同一机位下任一 RGB8 分量改变的像素数。最右列固定 B 机位、模型、光照和材质，只将 Cube 查找使用的观察点锁到 A，再与正常 B 比较。

| 物品 | 选中 MTRL | 选中 TEX | 编码、mip 数 | 混合值 | 审计余项 | A | B | B 锁定观察点 |
|---|---|---|---|---:|---|---:|---:|---:|
| #6600 | gar_b0_m0022_0a | 0022/texture/_n_envmap_000 | BC1 · 8 | 0.40 | 无 | 10,903 | 7,612 | 7,582 |
| #8785 | fun_b0_m0302_0a | 0302/texture/_n_envmap_000 | BC1 · 8 | 0.40 | 缺 fun_b0_m0302.pcb | 6,431 | 6,310 | 6,266 |
| #46134 | gar_b0_m0346_0b / 0c | 0346/texture/gar_b0_m0346_1b_d | BC7 · 7 | 0.60 / 0.55 | 缺 gar_b0_m0346.pcb | 9,977 | 10,284 | 10,283 |
| #48143 | fun_b0_m1503_0b | nature/envmap/texture/_n_envmap_000 | BC1 · 8 | 0.70 | 缺 fun_b0_m1503.pcb | 27,678 | 25,990 | 25,972 |
| #50422 | gar_b0_m0356_0a | nature/envmap/texture/_n_envmap_007 | BC1 · 8 | 0.50 | 缺 gar_b0_m0356.pcb | 13,459 | 14,557 | 13,815 |

所有 TEX 的 mip 0 均为 128×128×6，解码后每面 65,536 字节。文件用 mip 表定位每一级，每级内六面连续，上传时每个数组层对应一面。BC1 的 2×2、1×1 面各自占用完整压缩块。#46134 的源文件止于 2×2。完整逻辑路径、MTRL 与 TEX 哈希、原始 mip 偏移、各级解码字节数、每件六个 mip 0 面的独立 SHA-256、像素差包围盒及强度见测量附件。原生审计保留了每件的候选选择记录和 PCB 消息。[测量数据](measurements.json) · [五件审计原文](native-audit.jsonl)

## GPU 对照

两张拼图左列将实际 MTRL 的环境混合常量置零，中列用原值，右列将同机位通道绝对差放大八倍。两侧都使用同一晶体发光公式和同一批资源。拼图为阅读而裁切缩放，数值取自未裁切的原帧。A 的 yaw/pitch 为 0.65/0.35，B 为 −0.9/0.12，zoom 均为 3.2。两次加载使用相同静态时刻及生产 `Renderer::step_and_render`。硬件为 RTX 4070 Ti SUPER，Vulkan，输出 Rgba8UnormSrgb。[机位 A](camera-a.png) · [机位 B](camera-b.png)

仅改变投影也会改变轮廓。为测出观察方向对反射的贡献，另用隔离验证构建把机位 A 的世界空间观察点传给 `crystal_base_color`，正常 B 的光照、视投影与几何全部保留。表末列给出结果。A 和锁定到 A 的 A 完全一致；环境权重为零时，两个机位各自的正常与锁定帧也全部逐像素一致。

## 游戏输入与实现边界

- 数据库来自 `/tmp/db-preview-64b506/db`，游戏版本 `2026.11.25.0000.0000`，VFS 根 `a762d151…460c6`。使用同版本本机 Win32 SqPack 的完整 `shader/sm5/shpk/crystal.shpk` 核对着色器。原包 SHA-256 为 `4ae055715e8826802136d6bc0e95085823ae8ac7a840ba8b16aeda78c6ad975b`。VFS 的精简 SHPK 提供材质参数与资源元数据。本机为审计可执行文件选择系统 glibc 解释器并直接运行，已核对审计头的 nativeSha256 等于该文件哈希。
- 原包有 211 个 PS，其中 64 个使用 Cube，均对该图显式采样 LOD 0。六个 MTRL 均未覆盖材质键。与 SHPK 默认材质键匹配的 41 个节点中，32 个含采样 Cube 的 pass。举例：节点 4 的 VS5/PS3 使用 `g_SamplerEnvMap.T` 的 t3；同节点还含不采样 Cube 的 pass。可在 SHPK 偏移 364652 处，以 DXBC 头 +24 的长度截取 PS3，用 `vkd3d-compiler -x dxbc-tpf -b d3d-asm` 复核。
- VS5 将带符号的 MDL 副切线与法线传给 PS。PS3 重建法线 Z，按材质法线强度缩放 XY，并用副切线、其符号和几何法线转回世界空间。Cube 查找使用观察光线的反射方向，经相机缓冲的第 55–57 行变换归一化，再采 mip 0。预览取世界对齐的单位环境旋转。RGB 平方后与底图按材质常量 `0xEEF5665F`（cb0[22].y，字节 356）混合，所得值进入漫反射，也进入按平方底色、发光色及镜面图 alpha 调制的发光项。
- #6600 的 MTRL 发光 RGB 均为 2.89。调查中曾观察到通用预览把该常量直接叠加，晶体大面积亮白，遮盖采样差异。最终对照两侧都按上述发光运算处理，使用单位实例发光权重。预览沿用现有灯光、后处理和实例默认输入；缺少客户端逐帧实例参数、完整延迟合成和同机位客户端截图，尚不能量化游戏内颜色及亮度误差。
- 方向回归将非对称的 2×2×6 BGRA TEX 经生产解码与上传，在 GPU 对同一 Y 向法线测试 24 个观察向量。每面的四个象限，以及六面各自的 1×1 authored mip，读回均符合预期；可辨别交换面、水平或垂直翻转、错误 mip 及观察向量反号。面序为 +X、−X、+Y、−Y、+Z、−Z。[WebGPU Cube 视图约定](https://www.w3.org/TR/webgpu/#dom-gputextureviewdimension-cube)

## 入口与回归

- 原生 release 构建覆盖库、item-audit、inspector 与验证示例；wasm32-unknown-unknown release 构建及 wasm-bindgen 产物均已验证。浏览器用本次 WASM、viewport 组件、effect-worker 和本地 CAS，实际按顺序加载五件，默认设备和限制为 16 张 sampled texture / 16 个 sampler 的设备各跑一遍。全部 loaded，worker 正常，无 GPU 未捕获错误、panic 或 device loss。原生逐像素对照见上表，浏览器记录装配和运行状态。[浏览器记录](webgpu.json)
- [Step 0](../../refactoring/00-gpu-color-table.md) 将 tile matrix 移入行表。模型 Cube 使用组 1 的 binding 14，主片元入口使用 15 张采样纹理。AVFX 独立的 Cube 解码、上传和采样逻辑保持原路径。
- 库测试启用 `assembly-audit gpu-tests`，622 项通过；专门启用的 GPU 六面回归另行通过。同版原包的 C012 材质效果回归也通过，18 个匹配的效果中 16 个产生像素变化。#6479 普通家具和 #21990 带常驻 AVFX 的武器，用既有 256×256 探针重跑 tick 48，与修复前同版 VFS 的对应 PNG 完全相同。#21990 在本次运行打开/关闭常驻效果仍差 13,956 个 RGB 像素。

复跑使用当前分支根目录及同版资产清单。第二条命令的输入格式是 `standalone` 规格及 `files` 逻辑路径到 CAS SHA-256 的映射。探针为每件生成两机位共四张原帧，并输出逐材质、面哈希和实际关联网格。

```sh
cargo run --release --features assembly-audit --bin icexiv-item-audit -- \
  --db /tmp/db-preview-64b506/db --items 6600,8785,46134,48143,50422 --jobs 1 --out /tmp/crystal-audit.jsonl
cargo run --release --example model_cube_probe -- \
  /tmp/renderer-hints-0sRA8G/item-6600.json /tmp/renderer-hints-0sRA8G/cas /tmp/crystal-6600
XIV_ALLOW_GPU_TESTS=1 cargo test --release --features gpu-tests --lib \
  crystal_cube_tex_faces_mips_and_reflected_views -- --ignored
```
