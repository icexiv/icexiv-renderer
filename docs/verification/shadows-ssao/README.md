# 主方向光阴影与接触遮蔽

RTX 4070 Ti SUPER，Vulkan，NVIDIA 620.73.04。每组三幅原帧均为 768 × 768、1× MSAA、sRGB 输出，使用同一机位、姿态与后处理。由左到右依次为默认预览、开启方向阴影、再开启 SSAO。浅色平板是探针添加的漫反射接收面。

## 装备角色

原包 c0101 角色穿戴装备 #7540，在 bt_common/resident/idle.pap 的第 2 个已解码动画采样 750 ms。蒙皮后的下颌在颈部留影，袖口和裙摆产生自阴影，脚边可见落在地面的裙摆轮廓。SSAO 进一步压低领缘、衣褶和鞋边的环境光。

![装备角色的三种预览](actor-studio.png)

## 利姆萨碧空下的晶体家具

室内家具 #48143（模型 1503）和相机固定，使用 s1t1.lvb 的第 0 个 ENVB 环境、天气 owner 1 与对应 AMB。10:00 的地面阴影位于基座左侧，14:00 移至右侧。小悬浮晶块也产生独立投影。

![同一家具在 10 点的三种预览](furniture-morning.png)
![同一家具在 14 点的三种预览](furniture-afternoon.png)

下图放大角色领口和家具底座。前两列保留原图亮度，最右列是放大 8 倍的 RGB 绝对差，标出 SSAO 的作用范围。

![衣领和家具底座的遮蔽特写](contacts.png)

| 场景 | 开启方向阴影的变化像素 | 在方向阴影上叠加 SSAO 的变化像素 |
|---|---:|---:|
| 装备角色，预览主光 | 19,344 | 13,757 |
| 晶体家具，10:00 | 25,006 | 15,743 |
| 晶体家具，14:00 | 32,975 | 16,782 |

计数阈值为任意一个 8 位 RGB 通道的绝对差大于 2。三个关闭效果的 PNG 分别与同机独立构建的 48539c5 基线逐字节相同。

## 管线与开关

Rust 单帧可设 `ModelRenderOptions::{shadows_enabled, ssao_enabled}`，持久设置使用 `Renderer::set_setting`。Web 示例 scene-v2 的两个复选框调用相同设置。两个效果均默认关闭，可单独启用。

```js
await viewport.setRenderSetting("shadowsEnabled", true);
await viewport.setRenderSetting("ssaoEnabled", true);
```

- 方向阴影按相机深度分成两段，以场景边界约束光空间投影，每级 1024²。两级在交界区混合。投射通道复用主模型顶点入口与关节调色板、当前 LOD、材质 Alpha 来源和毛发抖动阈值。接收端使用 3×3 PCF、世界空间法线偏移与逐采样点的接收平面深度修正，衰减主光漫反射和高光。光向来自主相机 uniform，随预览主光或 ENVB 昼夜轨道更新。
- SSAO 单独绘制不透明与裁剪表面深度，从邻近深度重建法线，沿八个方向采样，每方向三个距离。5×5 深度双边滤波抑制噪点。可见度与材质 SSAO 权重、宿主环境可见度一起作用于环境漫反射和 IBL。分辨率随视口调整，最长边上限为 1536 像素。屏幕外几何和真半透明层不提供 SSAO 深度。
- 两个结果与 AVFX 点光源深度共用一个只读存储缓冲绑定。专用深度通道均为单采样，可与 1× 或 4× 主场景搭配。浏览器目标已编译；16 个采样纹理与 16 个采样器的回退预算已在原生 GPU 上实测。

## 复跑与回归

```sh
nix develop --command cargo run --locked --example shadows_ssao -- "$XIV_GAME_DIR" /tmp/shadows-ssao
nix develop --command env XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests --lib resize_visibility_targets_at_webgpu_binding_limits -- --ignored
```

探针输出九张无标题原帧。GPU 测试切换四组视口和开关，再直接读取级联图和 SSAO 源深度，检查毛发法线纹理的 Alpha=0 和 Alpha=255 分别产生空覆盖和实覆盖。另行复跑 AVFX 点光源阴影的原包 GPU 回归也通过。

默认 workspace 库测试通过 1,796 项，开启 gpu-tests 后通过 1,800 项。两种完整 workspace 测试均只有 C012 集成测试 `detached_controller_queues_one_trigger_and_outlives_its_command` 失败，断言期望 Released，实际为 Detached。相同用例在独立提取的 48539c5 上复现。wasm32-unknown-unknown 的 check 与 build 均通过，能力树的生成、一致性检查、Python 与 Node 测试均通过。
