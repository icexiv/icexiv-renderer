#import "../_components/audit/lib.not" as audit;

# Step 0 · GPU ColorTable 与共享采样器

一件装备换色时，改变的是几十行材质参数。旧版把这个变化放大成数百万个纹素的重建。本次将查表放回片元着色器。测量基线为 `36d369f5`（v0.2.4），代码行号未另注时均指该版本。

#audit.kpi_row(r#"""
[
 ["4 KiB", "每份 GPU 行表的固定大小"],
 ["68 → 8 MiB", "#30690 单件缓存纹理"],
 ["34 → 23", "材质绑定数量"],
 ["16 → 6", "主片元入口采样器"]
]
"""#)

## 一、ColorTable 是什么

想象一件上衣的金属扣、布料和皮革。把每个区域的粗糙度、反射颜色和织物光泽分别画成大图，会在同一块布上重复存储相同的参数。FFXIV 用一张索引图标出区域，一行参数就能描述一种表面。

- `index_texture` 的 R 指向一对相邻行，G 决定过渡。G 为 1 时完全取 A，G 为 0 时取 B。金属扣边缘可以平滑过渡到布料。
- Legacy 有 16 行，每行 4 个半精度四元组，共 512 B。Dawntrail 有 32 行，每行 8 个四元组，共 2,048 B。MTRL 还可以附带 128 B 的染色信息。行数和所用 shader 包需要分别检查。
- STM 模板按染色通道、模板和染剂选择允许覆盖的字段。保留未染原行后，重选染剂或清除染色都能从同一份数据开始。索引图、法线图和 UV 不随染剂改变。

## 二、我们原先是怎么实现的

#audit.pipeline_compare(r#"""
{"title":"一次换染经过哪些资源","subtitle":"以 1024 × 1024 索引图为例","rows":[
 {"name":"36d369f5","tone":"warn","badge":"按像素展开","steps":[
 ["real","MTRL 与 STM","解析行表，按染剂替换字段"],
 ["hack","CPU 遍历 104 万像素","查 R，分别写出 A 和 B"],
 ["hack","上传 7–8 张 2048 × 1024 图","额外存储矩阵、乘色与纹章"],
 ["approx","片元重复定位","逐属性读取相邻纹素再混合"]]},
 {"name":"Step 0","tone":"info","badge":"按行上传","steps":[
 ["real","MTRL 与 STM","保留原表和本次染色结果"],
 ["good","CPU 打包最多 32 行","同一材质的批次共享缓冲"],
 ["good","上传 4096 B uniform","沿用纹理缓存，纹章单独绑定"],
 ["good","片元采一次索引","按行号复用 A、B 和视角权重"]]}
]}
"""#)

`src/assets/loaders/material.rs:799–839` 在加载时调用 `bake_weapon_color_table_textures`。它在 1144–1170 行解码索引图，把宽度翻倍，再调用 `src/assets/model.rs:4157–4253` 的 `bake_color_table_ab_maps`。后者为 diffuse、specular、表面参数、tile、sheen、sphere 和矩阵准备字节及浮点输出，另有可选自发光。第 4179–4202 行可见 tile 只写字节，固定 13 份缓冲，自发光启用时再分配字节和浮点两份。每个源像素对应相邻的两个输出纹素。

`shaders/bindings.wesl:152–265` 合并所有材质族的需求。第 1 组有 34 个绑定，含 15 张采样纹理、15 个采样器。矩阵走只读 storage texture。`src/render/model/material/bind_groups.rs:283–307` 把部分乘色数据写入 `colorset_diffuse_words`，再把纹章接在尾部。`shaders/color_table.wesl:5–73` 对每个字段重新计算双宽坐标，使用 `textureLoad` 或解包半精度字。换色又要从头展开。

## 三、旧实现的问题在哪里

单张 2048 × 1024 RGBA16F 图就是 16 MiB。兼容路径还需要保留作者绘制的全分辨率 diffuse。实际上传量取决于被用到的字段、纹理缓存与借槽关系，不能用图的数量直接乘 16。

#audit.score_bars(r#"""
{"title":"释放的缓存纹理占比","subtitle":"同一模型新建独立上下文，按字节计算并取整","rows":[
 ["#30690 单件",88,"green","下降"],
 ["敖龙男穿搭",71,"green","下降"],
 ["e6220 上衣",77,"blue","下降"],
 ["w5004 武器",77,"blue","下降"],
 ["#45068 乘色",80,"green","下降"]
]}
"""#)

更紧缺的是绑定。表面解码用去约半套纹理预算，叠加 overlay 后已达 16。原先 `visibility_words` 混装阴影和可见性输入，`sphere_pixels` 需要手工过滤，tile/detail 拼成二维图，BG 双层和面妆复用其他材质的槽位。这些折衷也受单一布局影响。删掉大图能降低驻留量，不能消除所有材质族对真实输入的需求。

## 四、FFXIV 原包本身是怎么实现的

使用 `vkd3d-compiler` 2.2 对国服 `sqpack/ffxiv/050000` 的 DX11 SHPK 逐个反汇编。下表按零起始 PS 编号统计纹理声明，排除结构化缓冲。`character` 的 t0 是 `g_ShaderTypeParameter`。

| 包与入口 | g_SamplerIndex | g_SamplerTable | 采样纹理 / 采样器 |
| --- | --- | --- | --- |
| character PS 1 | t3 | t4 | 6 / 4 |
| character PS 8，带 diffuse | t4 | t5 | 7 / 4 |
| characterlegacy PS 1 | t2 | t3 | 6 / 4 |
| characterlegacy PS 8 | t2 | t3 | 6 / 4 |

两个包各有 1,038 和 1,740 个 PS。遍历所有变体时两包各自的纹理、采样器峰值均为 20、13，不能把单个材质入口的数量当作整包上界。资源表给 Index 和 Table 分配 s1、s2。具体指令中表也会用 s1 读取离散项。

`character-1.asm` 第 32–46、91、145–154 行依次出现 `sample_l`（LOD 0）、`mad`、`ftoi`、`ishl`，再用 `dp3`、`log`、`exp` 和 `movc` 塑形。等价计算如下。

```text
A = 2 * floor((255 * R + 8) / 17)
B = A + 1
y = (A + 0.5, B + 0.5) / 32
w = 1 - G
if anisotropy > 0:
    w *= 1 - pow(1 - abs(dot(N, V)), 1 / anisotropy)
value = mix(table[A], table[B], w)
```

`characterlegacy-1.asm` 第 31–47 行同样按 32 格归一化，连续属性用 `(A + w + 0.5) / 32`，保留离散坐标，没有上述视角幂。磁盘上的 16 行表和这里的采样坐标属于不同层次。`character-8.asm` 第 198–199、230–234 行对 t1 偏置采样并平方 RGB，后续与表色合成。换染时只需改小表即可表达新颜色。DXBC 能证明索引和表分离，无法据此确定客户端 CPU 使用哪种更新 API。

## 五、新设计与改造前后实测对比

### 表、混合与染色

Step 0 的 `shaders/bindings.wesl:153–186` 把表放在第 1 组 binding 17。每行 8 个 `vec4<f32>`，行步长 128 B。32 行正好 4 KiB，16 行只用前半，其余补零。换成 8 × 32 RGBA16F 纹理能再省 2 KiB，但会多占纹理槽并降低矩阵精度。uniform 允许动态索引，也不增加 storage buffer 压力。

| 列 | 行内内容 | 使用方式 |
| --- | --- | --- |
| 0–2 | diffuse、specular 与 anisotropy、emissive 与 scalar3 | 颜色沿用半精度传输舍入，视角塑形读 A 行 |
| 3 | metalness、roughness、gloss strength、specular strength | 按最终权重混合 |
| 4 | tile index / 64、tile alpha | 沿用 UNORM8 量化，分别采两层再混合 |
| 5 | sheen rate、tint、aperture | 连续混合 |
| 6 | sphere index / 255、mask、scroll slot | 保留两端层号，离散选择和连续权重分开 |
| 7 | tile matrix | 完整 f32，两套 UV 独立变换 |

`shaders/color_table.wesl:9–42` 以 nearest repeat 采 LOD 0，32 行使用原包公式。旧 16 行素材沿用基线 `src/assets/model.rs:4035–4041` 的 `round(R × 7)` 选对。`shaders/surface.wesl:51–76` 只为支持塑形的现代包修正权重。Compatibility 保留原分辨率有偏置的 diffuse 采样，RGB 乘表色，alpha 原样通过。无索引图时直接走普通贴图。作者提供的镜面和自发光贴图优先。

`src/assets/model.rs:2429` 的 `ColorTableCoverage` 在首次加载时扫描 R/G，每对记录最小、最大 G，总计 32 B。线性混合对每个通道的最大值必在端点。这样既能排除 d1015 中从未被采到的发光行，又能在 STM 修改行值后直接检查新端点。缺少这一步时 d1015 原色 1× 的最大通道差曾达 55。

`apply_weapon_model_stains` 和 `apply_dressed_piece_stains` 复用 `src/assets/loaders/staining.rs:291` 的行更新。`update_materials` 重建材质绑定，同一材质的批次共享新表，原纹理继续命中缓存。这里仍有模型克隆、绑定重建和缓存查找成本，4 KiB 指每材质表大小，不代表整次调用只写一个缓冲。装备纹章独占 binding 16 的 `crest_words`，面妆使用 binding 9。皮肤、头发、虹膜、BG、水、水晶、光柱和垂直雾无需生成行图。

### 国服采样器普查

扫描所有扩展包的 index2，识别 **111,954** 份 MTRL 和 **407,968** 个采样器记录。数据区大小为 0、512、2048、2176 B 的材质分别有 72,083、322、26,396、13,153 份。按 `Penumbra.GameData/Files/Materials/SamplerFlags.cs` 的位定义解读，低两位为 U，接着两位为 V，10–19 位按有符号整数除 64 得 bias，20–23 位为最小 LOD。本批 U/V 全相同，最小 LOD 均为 0。

| U / V | 数量 | flags 与出现次数（十六进制 flags） |
| --- | --- | --- |
| Wrap | 344,164 | `f8340` 253281、`340` 45892、`f8000` 43778、`0` 1213 |
| Mirror | 53,707 | `f8355` 29767、`f8015` 23501、`f0355` 414、`f8095` 21、`f8255` 4 |
| Clamp | 10,097 | `f836a` 8975、`f802a` 1122 |
| Border | 0 | 未出现 |

11 种原始组合的 bias 涵盖 0、−0.5、−1。4–9 位保留原值，现有证据不能把它们直接对应到客户端 min、mag、mip 过滤器。渲染器的有效过滤策略可从 `src/assets/model.rs` 的 `prepared_texture_sampling_for_kind` 和 `src/render/model/material/bind_groups.rs:1261` 的 `sampler_descriptor_for_sampling` 核实。

- binding 18–20 每个模型共享 linear repeat、linear clamp 和 nearest repeat，min、mag、mip 三者同档。索引图显式锁定第 0 层。overlay 复用 clamp 对象。
- binding 21 给 Dissolve 独立过滤，22 给基础色选择 repeat 或脸部 clamp。原有镜像寻址逻辑和已验证的着色器 mip bias 保持原样。
- 基线按采样角色选状态。实验中把原始 MTRL 地址位一律强制套给各槽，#30690 的 1× / 4× 最大通道差变为 8 / 10，Clamp 样本 e6220 变为 13 / 27。因此本步保持基线的有效边界策略。上述普查不代表客户端全部 Mirror 和 Clamp 标志已经由渲染器逐项模拟。

### WebGPU 与缓存纹理

下表按 Naga 入口可达性统计。片元峰值包含第 0、1、3 组及第 2 组实际使用的资源。每列独立取峰值。标准布局共核查 13 个模块的 110 个入口，跨模块峰值为 15 张采样纹理、10 个采样器（VFX）、2 张存储纹理、4 个存储缓冲、4 个绑定组、14 个插值位置。Dawn/Tint 另编译原生硬件 Dissolve 变体，共 14 个模块。

| 阶段 | 采样纹理 | 采样器 | 存储纹理 | 存储缓冲（新） | 插值位置 |
| --- | --- | --- | --- | --- | --- |
| model 顶点 | 0 → 0 | 0 → 0 | 0 → 0 | 2 | 14 → 14 |
| fs_main | 16 → 15 | 16 → 6 | 1 → 0 | 4 | 14 → 14 |
| fs_refract | 16 → 15 | 16 → 6 | 3 → 2 | 4 | 14 → 14 |

第 1 组留下 14 张采样纹理和 5 个采样器。原先借槽的三张 BG 次层图和面妆显式占位，overlay 另加一对，所以实际只释放 **1 个采样纹理槽、10 个采样器槽**。原生硬件 Dissolve 的可选布局另需两张纹理和一个采样器，启用门槛由 18 / 17 降至 17 / 7，WebGPU 使用标准布局。

| 实物与探针名 | 纹理张数 | MiB 前 → 后 | 降幅 |
| --- | --- | --- | --- |
| #30690 单件 top | 16 → 13 | 68.000 → 8.000 | 88.24% |
| 敖龙男穿 #30690 dressed | 49 → 29 | 152.500 → 44.500 | 70.82% |
| #10074 阿尔菲诺 m8100 legacy | 16 → 13 | 10.417 → 3.917 | 62.40% |
| d1015 上衣变体 2 legacy16 | 26 → 17 | 176.667 → 20.667 | 88.30% |
| e6220 上衣 modern | 16 → 13 | 78.000 → 18.000 | 76.92% |
| w5004 weapon | 16 → 13 | 44.333 → 10.333 | 76.69% |
| #45068 compat | 16 → 13 | 64.667 → 12.667 | 80.41% |
| #30690 附纹章 crest | 16 → 13 | 68.000 → 8.000 | 88.24% |
| 庭具 0289 water | 23 → 19 | 31.333 → 31.333 | <0.01% |
| 庭具 0117 bg | 15 → 12 | 1.667 → 1.667 | <0.01% |

每组独立创建设备上下文，第 1 帧后 `uploaded_texture_bytes` 和 `live_texture_bytes` 相等。含共享中性纹理，排除缓冲、帧目标及驱动开销。#30690 为 71,303,044 → 8,388,500 B，穿搭为 159,907,768 → 46,661,532 B。水与 BG 只减少了小型占位资源。纹章单独占用缓冲。

### CPU 与逐像素回归

下表为 debug 构建的单次墙钟读数，单位 ms。加载包括读包、解码及旧烘焙，没有单独隔离烘焙。STM 预加载，换染用 `[1, 2]` 并计入模型克隆。更新为 1× 的 CPU 提交耗时，不等 GPU 完帧。倍率用未舍入数据计算。文件缓存与并发负载会影响时间。

| 样本 | 加载前 → 后 | 加载倍率 | CPU 换染前 → 后 | 换染倍率 | 更新前 → 后 |
| --- | --- | --- | --- | --- | --- |
| top | 588.12 → 445.56 | 1.32× | 131.51 → 3.61 | 36.4× | 693.19 → 5.57 |
| dressed | 3196.29 → 2759.19 | 1.16× | 320.53 → 7.91 | 40.5× | 1111.37 → 17.10 |
| legacy | 404.04 → 389.15 | 1.04× | 10.51 → 0.26 | 40.5× | 20.66 → 3.02 |
| legacy16 | 865.08 → 545.90 | 1.58× | 349.80 → 1.05 | 334.7× | 417.47 → 11.68 |
| modern | 469.48 → 363.56 | 1.29× | 106.43 → 6.89 | 15.5× | 868.51 → 6.33 |
| weapon | 365.66 → 310.23 | 1.18× | 72.38 → 2.25 | 32.1× | 447.90 → 5.01 |
| compat | 409.90 → 325.74 | 1.26× | 80.75 → 1.26 | 64.0× | 485.47 → 5.61 |
| crest | 518.81 → 457.40 | 1.13× | 82.64 → 3.02 | 27.4× | 686.01 → 6.77 |

RTX 4070 Ti SUPER，Vulkan，驱动 620.85.02。固定 384 × 384 RGBA8，每帧 589,824 个通道，记录绝对字节差的最大值 / 均值。#30690 和 #10074 实际均为 characterlegacy 包的 **32 行** 素材。另选 character 包 e6220 和真正的 16 行 d1015。穿搭包含皮肤和头发。

| 样本 | 原色 1× 与 4× | 换染 1× | 换染 4× |
| --- | --- | --- | --- |
| top、modern、weapon、crest、water、bg | 0 / 0 | 0 / 0 | 0 / 0 |
| dressed | 0 / 0 | 38 / 0.008199 | 35 / 0.007792 |
| legacy | 0 / 0 | 37 / 0.885981 | 37 / 0.888674 |
| legacy16 | 0 / 0 | 62 / 0.703261 | 62 / 0.701857 |
| compat | 0 / 0 | 165 / 14.098355 | 148 / 14.103424 |

**20 张原色帧全部逐字节一致。** 换染的四组例外包含 Compatibility 乘色。基线 `src/assets/loaders/staining.rs:352` 重建时清空 `colorset_diffuse_texture`，导致换染后丢失乘色。新路径保留原 diffuse 和表，20 张动态更新帧均与使用相同染后数据新建的实例逐字节一致，新增纹理上传均为 0 B。该对比验证内部一致性，未与客户端截图配准。

### 复测与边界

在开发环境中设置 `XIV_GAME_DIR`，将 `vkd3d-compiler` 2.2 加入 PATH。使用两个独立的外部目录存储采样结果。参考帧应来自相同驱动和镜头。基线采集使用移植到 `36d369f5` 的同一测试场景和抓帧逻辑，去掉新版行表、预算和一致性断言。

```sh
python3 tools/audit_color_table.py "$XIV_GAME_DIR" --output "$TMPDIR/dxbc"
cargo test --locked --lib all_compiled_wgsl_parse -- --nocapture
node scripts/check-webgpu-wgsl.mjs --deny-warnings
mkdir -p "$TMPDIR/frames"
XIV_ALLOW_GPU_TESTS=1 XIV_TABLE_CAPTURE="$TMPDIR/frames" \
  cargo test --locked --features gpu-tests --lib \
    retail_color_table_regression -- --nocapture
```

`src/render/model/material_optics_tests.rs:1022` 定义全部样本。设置 `XIV_TABLE_REFERENCE` 指向基线目录可逐字节断言原色帧，文件名为 `探针名-采样数-base.rgba`，换染将 base 换为 dye。每对文件可用 `abs(a-b)` 求最大值及算术平均值。对外 API 清单和 Web 场景协议未增加烘焙资源。内部模型序列化改存行与索引覆盖范围。

本步保持按需创建管线。`visibility_words`、`sphere_pixels`、tile/detail 拼图和原生 Dissolve 的额外布局仍在使用。后续按[重构路线](README.md)处理上下文生命周期、五族布局和通道编排。
