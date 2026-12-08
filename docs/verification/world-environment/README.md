# 原包天气下的晶体家具

同一件 #48143 家具、同一相机和材质，在利姆萨 10:00 的碧空下出现蓝色环境反光，乌尔达哈 22:00 的「红月下」将晶体和底座染成紫色，白银乡 17:00 的薄雾天气则呈灰蓝色。下图每格是 512 × 512 的原生 GPU 输出，使用 RTX 4070 Ti SUPER、Vulkan、sRGB 目标和默认后处理。

![默认、利姆萨碧空、乌尔达哈红月下、白银乡薄雾四组渲染](weather.png)

| 原包 LVB 路径（均在 bg/ffxiv/ 下） | ENVB 文件 | 天气 owner ID | 天空 AMB 组 | 游戏时间 |
|---|---|---:|---:|---:|
| sea_s1/twn/s1t1/level/s1t1.lvb | genv_s1t1.envb | 1 碧空 | 273 | 10:00 |
| wil_w1/twn/w1t1/level/w1t1.lvb | genv_w1t1.envb | 101 红月下 | 112 | 22:00 |
| est_e1/hou/e1h1/level/e1h1.lvb | genv_e1h1.envb | 4 薄雾 | 56 | 17:00 |

数据来自 Win32 SqPack `2026.11.25.0000.0000`。三次均从 LVB 引用索引 0 读取 ENVB 环境 0，再以选中区段的 footer 参数查 `bgcommon/nature/sky/ambient/skylight.amb`。名称来自本机 Weather 表。探针显式指定天气和时间。

## 单项对照

![天空反射、远景高度雾和日光方向对照](controls.png)

- 上排固定晴天气象、晶体自带 Cube 和材质，只在隔离验证构建中把公共着色器的 `reflected = weather_sky(...)` 替换为零。恢复天空镜面项后，56,519 个像素变化。另在晴天保持天空镜面项，将原 MTRL 的 Cube 混合权重从 0 调回 0.7，27,679 个像素变化。
- 中排使用白银乡的同一条主层雾记录（起雾距离 20，密度 0.5），把家具和自动取景距离同比放大 30 倍，使视线穿过雾层。开启高度雾后，56,544 个像素变化，背景维持原来的天空。近景图使用正常模型尺寸。
- 下排固定利姆萨天气和机位，分别在 10:00 和 14:00 采样。两个 ENVB 主光关键帧的颜色和强度相同，预览轨道上主光的世界 X 分量从 +0.5 变为 −0.5，底座两侧明暗随之改变。AMB 同步采样各时刻。
- 默认预览另与基线 `c8e9413` 独立编译的探针对照。两个机位、每机位两种晶体 Cube 权重，四张图的 RGB 像素差均为零。

## 场景接入

`WorldEnvironment` 在加载时解码指定天气的 ENVB 关键帧与 AMB 相位。宿主可按游戏时间反复采样并更新场景，切换时间无需重读资源或重建材质。异步资源可用 `from_lvb_async`，已有二进制数据可用 `parse`。

```rust
use icexiv_renderer::scene::world_environment::WorldEnvironment;

let sky = WorldEnvironment::from_lvb(
    &mut source, "bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb", 0, 0, 1,
)?;
scene.set_weather(Some(sky.sample(36_000.)?));
```

ENVB 轨 0 提供日光和月光的颜色、强度及附加环境光。方向采用固定纬度 30° 的世界空间昼夜轨道近似。AMB 的九项实球谐驱动天空背景、漫反射环境光和按粗糙度平滑的低频反射。晶体保留材质 Cube。自定义纯色和透明背景仍可覆盖天空。调用 `scene.set_weather(None)` 恢复预览灯光。

轨 13 的 007V 主层控制颜色、起始距离、密度、高度、衰减与启用状态。雾按视线有效段的中点估计指数衰减，应用于公共模型着色和打开全局雾标记的 AVFX 粒子及投影贴花。局部 VerticalFog 网格沿用深度双遍通道。

当前入口由 Rust 宿主驱动。自动选取活动环境区、跨天气混合、实时天体方位、动态云星、天空体纹理的高频预滤波、第二层雾和定向散射仍待接入。环境光饱和度与衰减轨字段也未映射。颜色与雾密度使用预览映射，尚无同机位客户端对照。

## 复跑

在仓库根目录将 `manifest` 指向 #48143 的 standalone 清单、`cas` 指向对应资源目录，`game` 指向含 sqpack 的目录。省略游戏目录及后续参数可得到默认预览。

```sh
nix develop --command cargo run --locked --example model_cube_probe -- \
  "$manifest" "$cas" /tmp/limsa "$game" bg/ffxiv/sea_s1/twn/s1t1/level/s1t1.lvb 1 36000
nix develop --command cargo run --locked --example model_cube_probe -- \
  "$manifest" "$cas" /tmp/shirogane "$game" bg/ffxiv/est_e1/hou/e1h1/level/e1h1.lvb 4 61200 30
```

第二条命令最后追加 `--no-fog` 可得到同机位无雾对照。示例输出两个机位的 Cube 关闭／开启原帧，图版使用 `0-on.png`。

## 回归结果

本分支和基线分别运行完整 workspace 测试。两者唯一失败均为 C012 控制器集成测试 `detached_controller_queues_one_trigger_and_outlives_its_command`，同一断言期望 Released，实际为 Detached。本分支默认库测试通过 1,792 项；启用 assembly-audit、gpu-tests 的库测试通过 1,796 项，另行执行的晶体 Cube 六面／mip GPU 测试通过。wasm32 编译检查和能力树四项检查通过。
