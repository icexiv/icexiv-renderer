# 卡通光照、描边与部队纹章

使用 Win32 SqPack `2026.11.25.0000.0000`，在 NVIDIA GeForce RTX 4070 Ti SUPER 上通过 Vulkan 渲染，驱动版本为 620.73.04。每组三帧均使用同一模型、材质变体、相机、光照和时钟，原始帧为 512 × 512。对照帧均来自本渲染器。

## 卡通光照与轮廓

![武器和上衣在三种光照设置下的对照](toon.png)

- **武器 w1939b0001** 使用 `characterinc.shpk`。左列临时解除色阶图作为 PBR 对照，中列使用原包漫反射第 0 行和高光第 3 行，右列把原材质的零线宽调到 0.006。武器的明暗分区随色阶改变，描边沿武器头部和爪尖闭合。
- **上衣 e6115** 使用普通 `character.shpk`。中列由宿主指定三档漫反射，肩袖上可见连续明暗变为阶梯。右列在同一光照下增加深色衣领、肩部和袖口轮廓。上衣与方枫木盾在默认配置下的整幅输出与独立编译的 `7181c76` 基线逐字节一致。
- **原包依据** 在 BG、BGCommon 和 Chara 的 37 份索引中核查 111,954 份不超过 16 KiB 的 MTRL，13 份含 `g_OutlineWidth` 常量。武器材质 `mt_w1939b0001_a.mtrl` 的光照倍率为 1、高光光圈为 50。其像素着色器 PS3 对 `g_SamplerCharaToon` 在 LOD 0 采样两次，漫反射横轴是映射到 0–1 的法线与光方向点积，高光横轴是半程向量点积的幂。两次分别取 `chara/common/texture/-toon.tex`（256 × 4 BGRA8）的各自行中心。本实现使用预览场景光向，可随宿主调光。
- **宿主控制** `ModelMaterial::toon_bands` 默认 0，普通材质可指定 2–8 档，着色器同时处理高光和边缘光过渡。`characterinc.shpk` 自动加载原包色阶。通过 `outline_width`（世界单位，最大 0.1）和 `outline_color`（线性 RGB）调节描边。轮廓通道共享表面蒙皮和风动顶点计算，剔除正面，沿变形后的法线外扩，再由不透明或裁切表面覆盖。混合透明表面和调试模式跳过外壳。

## 部队纹章

![招牌、方枫木盾和上衣纹章的三态对照](crest.png)

- **房屋招牌 opt_sg_m0009** 的 `opt_sg_m0009_3a.mtrl` 使用 `bgcrestchange.shpk`。原包带底色、`crest_dummy_d.tex`、法线与镜面贴图，声明 `map1` 和 `map2`。左图沿用未配置 CrestChange 网格的透明回退，仅显示独立材质的流苏。配置纹章后显示旗面，切换 A、B 只改变旗面中央的纹章。实查上述 37 份原包索引中的 39 份 CrestChange 材质，涵盖招牌、房屋陈设、飞空艇和战场物件。
- **Square Maple Shield w0101b0007** 使用 `characterlegacy.shpk` 第 2 变体，Item 标记为 `IsCrestWorthy`。装备材质沿网格的第二套 UV 定位纹章，未使用区域可见停放坐标 (−1, 2)。盾上的盾形、图案和配色均能独立替换。底行显示普通 `character.shpk` 上衣 e6115 的胸口细节，取相同裁切区放大 4 倍。
- **合成与配置** `CompanyCrest::compose` 从 `ui/crest/crestbase.tex`（512 × 512，8 × 8 个底纹）及 `ui/icon/NNN000/NNNNNN.tex` 加载资源。盾形图标提供内区、边线与透明轮廓，图案图标提供有色前景和覆盖率。`CompanyCrest::tinctures` 读取 `ui/crest/crestpalette.tex` 的 16 种色样。A 的盾形、图案、底纹为 90433、92037、9，底色、底纹色、边色的色号为 13、12、4。B 分别为 90401、93554、21 和 1、9、3。
- **实时应用** 把合成纹理传给 `Scene::set_company_crest(&mut assets, entity, Some(texture), &equipment_slots)`，下一帧更新该实体。传 `None` 撤下纹章；也可在加载时调用 `ModelAsset::set_company_crest`。招牌自动识别着色器包，装备由宿主指定材质槽。招牌复用第二底色槽，装备纹章的多级纹理追加到颜色表存储缓冲，给 Aura 保留独立采样槽。

## 复现

将 `GAME` 设为含有 `sqpack/` 的本地游戏目录。以下命令分别重现盾牌配置 A 和上衣描边帧。

```sh
nix develop --command cargo run --locked --example material_probe -- "$GAME" shield-a.png chara/weapon/w0101/obj/body/b0007/model/w0101b0007.mdl 2 crest-a 0.55
nix develop --command cargo run --locked --example material_probe -- "$GAME" coat-outline.png chara/equipment/e6115/model/c0101e6115_top.mdl 1 toon-outline
```

招牌使用 `bgcommon/hou/dyna/opt/sg/0009/bgparts/opt_sg_m0009.mdl` 第 1 变体、相机偏航 1.60。三列纹章控制依次为空字符串、`crest-a`、`crest-b`。武器使用 `chara/weapon/w1939/obj/body/b0001/model/w1939b0001.mdl` 第 1 变体，三列控制为 `pbr`、空字符串、`retail-outline`。上衣三列使用空字符串、`toon`、`toon-outline`。

## 回归结果

按任一 RGB 通道变化至少 1 级统计。纹章 A→B 在招牌上改变 1,954 个像素，盾上改变 9,029 个，上衣胸口改变 516 个。启用描边在武器和上衣上分别改变 3,108 和 3,896 个像素。

- 色阶平台、描边开关、合成图层、装备纹章多级纹理和替换/撤下测试通过。RTX 上显式运行三档亮度 GPU 检查与 WebGPU 16 纹理槽回归均通过。`wasm32-unknown-unknown --lib` 构建检查通过。
- 工作区默认测试 1,820 项通过、1 项失败、126 项忽略。启用 `gpu-tests` 后 1,824 项通过、1 项失败、161 项忽略。唯一失败为 `c012_controller::detached_controller_queues_one_trigger_and_outlives_its_command`，实际状态为 `Detached`，断言要求 `Released`。独立检出 `7181c76` 可复现同一断言。
- 能力树生成与一致性检查、5 个 Python 测试、5 个 Node 测试全部通过。原校验要求至少有 6 条红项，此次材质两项转绿后全树剩 4 条；测试现逐项复核实际红项数。
