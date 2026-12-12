# 相交透明、BG 噪声表与垂直雾

国服 Win32 2026.11.25.0000.0000，RTX 4070 Ti SUPER，Vulkan。所有 PNG 均为渲染器回读。这里验证算法和原包输入，未做游戏进程同机位比色。[蒙皮排序基线](../world-env-and-skinned-sort/) · [BG 分支与雾附加层](../bg-noise-env-shaders/) · [雾深度双遍](../model-vertical-fog/)

## 相交透明

`ModelRenderOptions::weighted_oit` 默认关闭。需要处理相交面的调用方开启后，只有最终视图中可见 LOD 的普通透明绘制才触发管线和视口纹理创建。这里由调用方判断需求，没有自动求交。仅不透明的场景和未开启的透明场景均验证无 OIT 资源。创建过的资源按上下文复用，尺寸变化重建附件并保留管线。未单独计时 #30690。

继续按蒙皮、世界矩阵和视深生成全局队列。连续普通透明绘制使用 McGuire 与 Bavoil 的加权混合方法。令 a 为饱和后的透明度，d 为眼距，w 为 (a+0.01)³ / (0.01+(d/4)⁴)，限制在 0.001 到 32。深度附件只读，比较 LessEqual。两个 RGBA16Float 目标从零加法累积 (rgb,1)aw 和辉光差值，R8Unorm 从 1 以 Zero / OneMinusSrc 累乘 (1−a)。全屏三角形逐样本读取三个附件，分别用 Σaw 归一化颜色和辉光，以 1−透射率混回场景，再解析 MSAA。每样本 17 字节，4× 每像素 68 字节。

折射继续抓取不透明、裁剪和垂直雾之后的背景。玻璃、水、乘法遮挡和使用抖动深度的绘制先结束前一个累积段，按原管线绘制后再开新段。加法和 AVFX 顺序不变。混合测试在两层普通透明之间分别插入 characterocclusion、characterglass 和 water，检查提交入口及抓帧次数。

|通道|采样纹理|采样器|存储纹理|绑定组|跨阶段位置|
|---|---:|---:|---:|---:|---:|
|模型累积，沿用模型布局上限|16|16|1|4|14|
|逐样本全屏合成|3|0|0|1|0|
|垂直雾颜色，按布局计|16|15|1|4|4|

垂直雾组 3 使用一张深度图与 1 KiB uniform。天空取场景 SH，LUT 在 uniform 内线性插值。BG 表复用相机 uniform。模型折射另外使用两张只读存储纹理。编译模块中其他入口的资源不参与这些管线。

### 逐帧对照

`gpu_weighted_oit_crossing_gauze_and_lazy_allocation` 用 192×192、yaw 0 和 π、zoom 2.8。双层平面 z=±0.7(x−0.35)，三层另加 z=0，透明度 0.5。反序仅翻转排序中心的 z，几何和机位完全相同。原包 e6242 上身使用 race 101、变体 1、槽位类别 4，含 charactertransparency.shpk。

表中差异为至少一个 RGB 字节不同的像素数。“反序”两列分列各自与反序控制的差异。双层 WBOIT 反序逐字节一致，三层最大 RGBA 差 1/255。有限精度加法仍有舍入差。此验证覆盖顺序反转引起的颜色跳变，未测连续移动时的全部轮廓锯齿。加权颜色不能精确重建逐像素有序透射，特殊表面两侧仍分段排序，故保留 partial / visual-verified。

|样本|传统排序|WBOIT|两者差异|排序反序|WBOIT 反序|
|---|---|---|---:|---:|---:|
|双层 1× 正|![排序](pair-1x-front-sorted.png)|![加权](pair-1x-front-oit.png)|5265|[4067](pair-1x-front-control.png)|[0](pair-1x-front-reverse.png)|
|双层 1× 背|![排序](pair-1x-back-sorted.png)|![加权](pair-1x-back-oit.png)|4386|[4153](pair-1x-back-control.png)|[0](pair-1x-back-reverse.png)|
|双层 4× 正|![排序](pair-4x-front-sorted.png)|![加权](pair-4x-front-oit.png)|5394|[4187](pair-4x-front-control.png)|[0](pair-4x-front-reverse.png)|
|双层 4× 背|![排序](pair-4x-back-sorted.png)|![加权](pair-4x-back-oit.png)|4401|[4187](pair-4x-back-control.png)|[0](pair-4x-back-reverse.png)|
|三层 1× 正|![排序](cross-1x-front-sorted.png)|![加权](cross-1x-front-oit.png)|5524|[4753](cross-1x-front-control.png)|[382](cross-1x-front-reverse.png)|
|三层 1× 背|![排序](cross-1x-back-sorted.png)|![加权](cross-1x-back-oit.png)|5026|[4851](cross-1x-back-control.png)|[443](cross-1x-back-reverse.png)|
|三层 4× 正|![排序](cross-4x-front-sorted.png)|![加权](cross-4x-front-oit.png)|5725|[5047](cross-4x-front-control.png)|[378](cross-4x-front-reverse.png)|
|三层 4× 背|![排序](cross-4x-back-sorted.png)|![加权](cross-4x-back-oit.png)|5223|[5047](cross-4x-back-control.png)|[427](cross-4x-back-reverse.png)|
|e6242 1× 正|![排序](retail-1x-front-sorted.png)|![加权](retail-1x-front-oit.png)|1516|—|—|
|e6242 1× 背|![排序](retail-1x-back-sorted.png)|![加权](retail-1x-back-oit.png)|1871|—|—|
|e6242 4× 正|![排序](retail-4x-front-sorted.png)|![加权](retail-4x-front-oit.png)|1631|—|—|
|e6242 4× 背|![排序](retail-4x-back-sorted.png)|![加权](retail-4x-back-oit.png)|1995|—|—|

## cNoiseTables0 的来源

本机 ffxiv_dx11.exe 的 SHA-256 为 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。从字符串到常量缓冲的交叉引用如下，可用 objdump 的 Intel 语法复核。

1. `0x140341c90` 取 `0x142152c70` 的 cNoiseTables0，注册所得索引存入对象 +8。随后依次注册 Tables1 和 Tables2。
2. `0x1403420f0` 以 +8 为索引，将 +0x28 的缓冲绑定到目标表 +0x940。后两张表分别用 +0x30 和 +0x38。
3. `0x140343307` 分配 4096 字节，`0x140343315` 存到 +0x28。`0x140343360..0x14034338e` 循环 256 次，目标步长 16。X 来自 RVA 0x21520f0，Y 读取时源偏移已经加 4，实际基址为 0x21524ec + 4。ZW 来自 0x1428a7560，本分支不读取这两个分量。
4. .rdata 的 RVA 0x210a000 对应文件偏移 0x2108e00。以下代码复核两个连续数组。X 为 0 到 255 的完整排列，Y 有 255 个不同值，范围 0.02569660 到 0.99667352。保留 float 原始位，每个相机 uniform 向量打包两行 XY。单测 `client_noise_table_matches_upload` 检查域、排列和交错字节的 FNV-1a 64 位值 `94534b0f0b779ead`。

```python
import hashlib, os, pathlib, struct
data = (pathlib.Path(os.environ["XIV_GAME_DIR"]) / "ffxiv_dx11.exe").read_bytes()
x, y = data[0x2150ef0:0x21512f0], data[0x21512f0:0x21516f0]
assert hashlib.sha256(x).hexdigest() == "ff60e0f94c4ddf118c6cd01e303be075a122eefb5e7cbb3f055789487b3bf5d6"
assert hashlib.sha256(y).hexdigest() == "d14afee7ca1064fc93682a2107a9539605581bce08b10977faa08f4b56e44083"
assert sorted(struct.unpack("<256I", x)) == list(range(256))
for i, value in enumerate(struct.unpack("<256I", y)):
    print(struct.unpack_from("<I", x, i * 4)[0], hex(value))
```

`gpu_client_noise_table_changes_retail_bg` 仅用 setter 替换旧表作为控制。机位 yaw 0.4、pitch 0.65、zoom 12，192×192。另有 `retail_bg_noise_layers_and_ranges` 验证禁用选层和替换渐变区间。

|原包模型|旧表|客户端表|RGB 差异像素|
|---|---|---|---:|
|bg/ex1/03_abr_a2/fld/a2f1/bgparts/a2f1_t2_iwa04.mdl|![旧](rock-preview.png)|![新](rock-client.png)|464|
|bg/ffxiv/cos_c1/hou/c1w3/bgparts/c1w3_t0_lnd01.mdl|![旧](land-preview.png)|![新](land-client.png)|415|
|bg/ffxiv/fst_f1/fld/f1f1/bgparts/f1f1_b2_tree1.mdl|![旧](tree-preview.png)|![新](tree-client.png)|440|

## 垂直雾的天空混色

重新从 050000.win32 读取 shader/sm5/shpk/verticalfog.shpk，SHA-256 为 `5e506155d8888fd7cc2ba57e497ee371721ba1e0c774f1634648145e8d716b8b`。PS0 和 PS5 的 DXBC 分别位于 20144（6616 字节）、47860（7804 字节）。用 `vkd3d-compiler -x dxbc-tpf -b d3d-asm` 反汇编。

PS5 的 t0 是深度，t1 是 g_SkySampler，t2 是 g_FogWeightLutSampler，t3 是附加层噪声。PS0 同样采 t1、t2。t2 的 LOD 0 坐标为 (cb3[2].z − cb3[2].w × dot(cb2[2], world4), 0.5)，目标 xw 配合源 xzwy 得到 RG。t1 用经 cb1[0] 变换的屏幕坐标读取。令 H 为双指数高度雾权重，K 为客户端的视线高度抑制量，A 为含球形大气路径和主光方向散射的颜色，则原包末段为

```text
sky = max(0, mix(fogColor, t1.rgb, t2.g)) * (1 - K)
out = mix(layer, mix(sky, max(0, A), H), max(H, t2.r))
```

本实现用 ENVB 的 SH 天空和主光重建视线颜色。用现有双层高度参数、主光方向色、指数和起始距离估算 H 和 A，保留原包的球形路径常数。缺少客户端运行时 cb3 标定和天空抓帧，K 取零。用视深减起始距离乘 ENVB 密度的 1% 作为光学深度 τ，64 项 RG 曲线在 [0,8] 上分别取 1−exp(−τ) 和 1−exp(−2τ)。这是重建的权重曲线。雾 pass 首次创建时生成，未改变深度、附加层和 alpha。关闭 `vertical_fog_sky` 可复现原场景雾控制。

`retail_vertical_fog_sky_lut_day_and_night` 使用 bg/ex1/01_roc_r2/dun/r2d1/bgplate/0098.mdl 和白银乡 bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb 的天气 4（17 时）与天气 1（零时）。跨场景组合用于固定几何。384×384，双层强度 0.35 和 0.8。

|天气|旧场景雾|天空与 LUT|变化像素|最大通道差|平均绝对 RGBA 差|
|---|---|---|---:|---:|---:|
|17 时 1×|![旧](fog-day-1x-before.png)|![新](fog-day-1x-sky.png)|21091|8|0.207638|
|17 时 4×|![旧](fog-day-4x-before.png)|![新](fog-day-4x-sky.png)|21383|8|0.207937|
|零时 1×|![旧](fog-night-1x-before.png)|![新](fog-night-1x-sky.png)|22886|5|0.331433|
|零时 4×|![旧](fog-night-4x-before.png)|![新](fog-night-4x-sky.png)|23257|5|0.334017|

## 整合建议

仅在整合阶段更新 03-materials-shaders.json。两项的 doc 可指向本页，保留既有通过的合同。

- `material.feat.unknown_shpk_keys` 建议 supported / visual-verified。删除原 gap 和对应 gap 合同，将 bg-noise-table 标记 fixed。details 追加“国服 2026.11.25 客户端上传的 cNoiseTables0.xy 已按原始位打包，覆盖 256 对排列索引和浮点噪声值，岩石、地形与树木均通过原包 GPU 对照。”新增通过合同“静态表排列、值域及上传字节指纹”对应 `client_noise_table_matches_upload`，“三种原包远景输入与旧预览表对照”对应 `gpu_client_noise_table_changes_retail_bg`。
- `material.shpk.verticalfog` 保留 partial / visual-verified。details 追加“PS0 和 PS5 按 RG 权重混合 ENVB 天空、双层高度雾和主光散射，支持 1× 与 4× MSAA。”gap、gap 合同与 verticalfog-sky-lut 开放问题统一改为“天空由场景 SH 重建，雾权重使用估算曲线，客户端逐帧天空缓冲、LUT 标定和视线高度抑制仍未复现。”新增通过合同“原包 0098 雾面昼夜两种天气与双采样配置”对应 `retail_vertical_fog_sky_lut_day_and_night`。

## 复验

在 nix develop 中使用外置 CARGO_TARGET_DIR 和 TMPDIR，关闭 dev debug info，设置 XIV_ALLOW_GPU_TESTS=1 和 XIV_GAME_DIR。NVIDIA 内核为 620.73.04，测试进程的 VK_DRIVER_FILES 和 LD_LIBRARY_PATH 指向匹配的 Nix 驱动。以已有空目录分别设置 XIV_PIPELINE_IMAGES 和 XIV_BG_OUTPUT 可输出透明、噪声和雾对照。

|检查|结果|
|---|---|
|cargo check --locked --workspace --all-targets|通过|
|cargo check --locked --target wasm32-unknown-unknown --lib|通过|
|cargo test --locked --workspace|1875 通过，142 忽略|
|cargo test --locked --features gpu-tests|741 通过，118 忽略，RUST_TEST_THREADS=4|
|另行运行默认忽略的 screen_refraction_ 与 gpu_30690_standalone_and_dressed_preserves_waist_and_hides_variant_a|3 项折射与 1 项装备回归均通过|
|node scripts/check-webgpu-wgsl.mjs --deny-warnings|Chromium 无头 Dawn/Tint，SwiftShader，13 模块零错误零警告|
|能力树 build.py --check、Python unittest、Node test_tree.mjs|数据一致，9 项和 7 项通过|
