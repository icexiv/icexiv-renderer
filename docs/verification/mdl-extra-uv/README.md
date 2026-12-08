# MDL TEXCOORD2 与 TEXCOORD5

Win32 游戏包 `2026.11.25.0000.0000` 中，#40675 庭院小溪的河面使用 TEXCOORD2.xy 寻址白浪图的蓝通道。地形板块 `bg/ex1/01_roc_r2/fld/r2f1/bgplate/0186.mdl` 的 TEXCOORD5 则在 terrain 顶点程序中控制板块边缘位移。该坐标在像素阶段的纹理采样数为零。

## 原始数据

位置均为解包后的逻辑 MDL 内偏移。#40675 的 MDL 位于 `bgcommon/hou/outdoor/general/0289/bgparts/gar_b0_m0289.mdl`，SHA-256 与数据库 VFS 叶节点一致。0186 对应审计的 `ex1/020101.win32.index:e924b5a1923b1645:dat0@103680`。

| 模型 / 网格 | 声明（stream, offset, type, usage, index） | 顶点实值 |
| --- | --- | --- |
| #40675 LOD0 mesh1，74 顶点 | (1, 40, 13, 4, 2)，步长 44 | 文件偏移 56320 的 `94 38 7e c2` 按小端 half2 解为 (0.572265625, −3.24609375)。共有 65 种值，U 范围 −0.379150390625 至 1.8505859375，V 范围 −4.20703125 至 1.7451171875。 |
| 0186 LOD0 mesh8，602 顶点 | (1, 40, 13, 4, 2) | 河面引用 `r2f1_t1_rivea.mtrl` → `river.shpk`。首顶点为 (1.1103515625, 1.060546875)。 |
| 0186 LOD1 mesh9，96 顶点 | (2, 0, 8, 4, 5)，步长 4 | 第三条流起于 125162。顶点 0 为全零，12 为 `ff 00 00 00`，16 为 `00 00 00 ff`，另有 `00 ff 00 00`。四字节各自除以 255，无符号归一化。 |
| 0186 LOD2 mesh16，83 顶点 | (2, 0, 8, 4, 5) | 与 mesh9 引用同一份 `r2f1_t3_vdun2a.mtrl` → `bg.shpk`，具有相同四种权重。LOD0 的普通地形网格没有该声明。 |

| 逻辑资源 | SHA-256 |
| --- | --- |
| gar_b0_m0289.mdl | `419fe598965c429a67a6d44a04de02fc0e98935166b20b99c2b10bfebbab0ddc` |
| gar_b0_m0289_0d.mtrl | `664937b091006dddfd2b4200258adf659fdec83aa10f9e9be8947c5ff0b219e8` |
| 0289/texture/_n_whitecap_r_000.tex | `0da9961f6e4b02e2786e009d39d718433ede52f0c2175f703724c91acb4c013f` |
| 0186.mdl | `77290a2c93293a320ef07eec9c9e714b43d089561e5d1a08b3b8526f01095af2` |
| r2f1_t3_vdun2a.mtrl | `097b30b39e085a46d4a4bf8d771b3a1770ccbb62d0558ca4b13cb1a9ec367181` |

## 原包 shader 与预览路径

**河流。** 庭院小溪的 0a、0d、0b 材质分别使用 bg、river、water。0d 的唯一材质键覆盖为 `0xe041892a=0x26e40878`。采用默认场景和 SubView 键时，river 节点 4（selector `0x7ea753aa`）的颜色 pass `0x8ef40d56` 配对 VS1/PS6。四个 VS 的 ISGN 都有 TEXCOORD2，VS0/3 读取掩码为零，VS1/2 读取 xy。VS1 将输入 v6.xy 乘以材质 cb0[8].xy，V 分量减去 `fract(cb0[6].w × water_time) × cb0[6].z`，结果写到输出 TEXCOORD2.zw。PS6 对该坐标的两个轴都加上 `0.1 × length(viewNormal.xz)`，采样 t9/s9（`g_SamplerWhitecapMap`）的 B 通道。另两组从输入 TEXCOORD1.xy/zw 生成的坐标分别读取 G/R。PS 以 COLOR0.rgb 加权三次读值并饱和。VS1、PS6 的 DXBC 在完整 river.shpk 的字节偏移分别为 301380、348516，长度 5044、14092。

**河面材质实值。** 0d 的三个白浪缩放分别为双轴 0.25、0.1、0.5，V 滚动速度为 3、2、1，时间因子为 0.033。渲染器从 MTRL 覆盖和 SHPK 默认常量组合这些参数，按上述寻址、分量与权重采实际 TEX。此次验证的 river 材质有闲置的线性 mask 绑定供白浪使用。若其他材质显式占用该绑定，渲染器保留其原有 mask。预览以当前法线与预览时钟产生扰动和滚动，再用白浪权重混合河色与材质白浪色。客户端最终反射、折射、场景深度衰减、精确双波法线和水体时钟仍在此复验边界之外。

**地形。** `bg.shpk` 的 56 个 VS 全部没有 TEXCOORD5。扫描基础 shader 包 `ffxiv/050000.win32.index` 中 64 份 SHPK 的 1,670 个 VS，读到 TEXCOORD5 的是 `terrain.shpk` 的 VS11–19、22–23、27–28、31–32。四个分量均被读取。VS11 的 DXBC 位于 19316328，长度 2968。它对权重 w 分别与 `g_PlateEadg[0/1]` 作 dot，得到 x、z。输出模型位置为 `p + (x,0,z) − n × bias`，仅在 `x² + z² > 0.1` 时取 `g_EadgBias.x`，否则偏移中的 bias 为零。VS14 的表面 pass 同样先修正位置，再传递独立的普通 UV。原包提供了声明、材质名和可读取该声明的 VS 程序；此次未捕获客户端对 0186 的运行时选程。

**宿主入口。** 解码器将两个声明分别写入 `ModelVertex.texcoord2` 和 `texcoord5`。GPU 将普通 UV0/1、UV2/3 分别合并到一个 float4 属性，为两条额外声明留出位置，单顶点共 16 个属性。河流沿正常材质绘制入口工作。地形的 `TerrainPlateEdges { x: [f32;4], z: [f32;4], normal_bias: f32 }` 按实例上传，原生宿主可通过 `scene.entity_mut(id).unwrap().terrain_plate_edges` 更新，底层入口是 `ModelInstance::set_terrain_plate_edges`。新实例边缘参数全零。网页宿主可按实体名调用 `viewport.setTerrainPlateEdges`。这两条入口均由宿主给定板块行向量；客户端自动决定板块邻接和每帧系数的调度器在本次实现范围之外。

LOD 由 `4db78e2` 的统一装配与选择逻辑提供。一次模型上传包含全部可用档位，`ModelMesh.lod.level: u8` 表示实际档位，`ModelRenderOptions.lod_override: Option<u8>` 默认 None 自动选择，Some(0..=2) 强制。Rust `Renderer::set_setting` 与网页 viewport 的 `setRenderSetting` 共用 `modelLod` 设置，取值为字符串 `"auto"` 或整数 0、1、2。

在已加载 0186 的 viewport 中，以实体 ID `plate` 为例，以下调用修改同一实例。GPU 表中的六组合通过对应的 Rust 场景与 Renderer 入口实测。

```js
await viewport.setRenderSetting("modelLod", 1);
await viewport.setTerrainPlateEdges("plate", { x: [8, -8, 0, 0], z: [0, 0, 8, -8], normalBias: 0.5 });
await viewport.setTerrainPlateEdges("plate", { x: [0, 0, 0, 0], z: [0, 0, 0, 0], normalBias: 0 });
await viewport.setRenderSetting("modelLod", "auto");
```

## GPU 对照

分辨率为 256×256，输出为 RGBA8 sRGB。差异量为至少一个通道改变的像素数。两组 Vulkan 后端分别为 RTX 4070 Ti SUPER（620.73.04）和 llvmpipe（Mesa 26.3.1 / LLVM 21.1.8）。

| 固定模型、材质与机位，改变单一输入 | RTX | llvmpipe |
| --- | ---: | ---: |
| #40675 河面原坐标 / TEXCOORD2 清零，真实白浪图 | 9,782 | 9,819 |
| 同一对照，保持原图 R/G，将整个 B 固定为 96 | 0 | 0 |
| 同一对照，解除 whitecap 绑定 | 0 | 0 |
| #40675 同包岸边普通 bg 材质注入额外坐标 / 原样，edge 全零 | 0 | 0 |
| 同一普通 bg 的 UV0 清零 / 原样 | 13,990 | 13,988 |
| 0186 单实例强制 LOD0，边缘全零 / 非零 | 0 | 0 |
| 同实例强制 LOD1，边缘全零 / 非零 | 3,451 | 3,451 |
| 同实例强制 LOD2，边缘全零 / 非零 | 3,678 | 3,681 |
| 隔离 LOD1 mesh9，边缘全零 / 非零 | 3,067 | 3,064 |
| mesh9 GPU 位移 / CPU 独立求值并固定原机位 | 0 | 0 |

地形非零对照固定 X 行 (8,−8,0,0)、Z 行 (0,0,8,−8)、法线偏移 0.5。数值是用于暴露位移的实验输入。六次完整板块绘制共一次 GPU 资产缓存未命中，实际提交的档位依次只有 0、1、2，每档各两次，批次数分别为 37、33、33。地形画面用 UV0 显示位移对表面栅格化的影响。另对 UV0–UV3 逐一与同一对坐标经主 UV 插值的参考帧比较，两个设备的四项差异均为零。

图片依次为原始、改变单项输入、八倍绝对 RGB 差。河面图采用最终着色，地形图采用同一次资产上传中的 LOD1。[河面](river.png) · [地形板块](plate-lod1.png)

## 复验

原生库回归通过 623 项，另有 71 项标为忽略。下列原包 GPU 用例单独在两个驱动上执行。全部原生测试目标编译通过，`wasm32-unknown-unknown` 库通过 `cargo check`。网页命令通过模块语法检查；逐像素数据来自表中两个 Vulkan 后端。

从本分支根目录运行。可设置 `XIV_VERTEX_EVIDENCE_DIR` 输出所有四幅三联图，包括 LOD0、LOD2 对照。测试从 Win32 SqPack 直接读取 MDL、MTRL、SHPK 和 TEX，无需启动 Web 服务或导入数据库。

```sh
XIV_GAME_DIR=/path/to/game XIV_ALLOW_GPU_TESTS=1 \
  CARGO_TARGET_DIR=/tmp/mdl-vertex-validation \
  cargo test --locked --features gpu-tests --lib retail_river_and_terrain_vertex_inputs -- --ignored --nocapture
```

静态复核使用完整游戏 SHPK。在锁定依赖 `icexiv-data@eab4984` 的源码目录，创建私有输出目录并提取三份原包。随后从本分支运行检查脚本。脚本核对完整文件哈希、DXBC 的 ISGN 分量掩码、每程序绑定及节点的 pass 配对。`--compiler` 输出原始 VS1/PS6 与 terrain VS11 汇编。

```sh
mkdir -p /tmp/mdl-input-shaders
for shader in river bg terrain; do
  CARGO_TARGET_DIR=/tmp/mdl-input-extractor cargo run --locked --features local --example local_sqpack -- \
    --max-bytes 134217728 /path/to/game/sqpack shader/sm5/shpk/$shader.shpk /tmp/mdl-input-shaders/$shader.shpk
done
```

```sh
python docs/verification/mdl-extra-uv/inspect_shaders.py /tmp/mdl-input-shaders --compiler vkd3d-compiler
```
