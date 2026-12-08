# AVFX 多文档滤镜与武器丝带验证

5 项从部分支持升为完整支持，AVFX 从 22/38（57.9%）升至 **27/38（71.1%）**。以下是基线 `7181c76` 与本分支在同一帧的渲染器读回。两侧使用相同的 Win32 SqPack（`2026.11.03.0000.0000`）、NVIDIA GeForce RTX 4070 Ti SUPER、Vulkan、驱动 620.73.04 和 96×96 sRGB 输出。

| 能力 | 资源索引键 | 帧（30 Hz） | 修改前 | 修改后 | RGB 改变像素 / 9,216 |
| --- | --- | ---: | --- | --- | ---: |
| 径向模糊 | `00a307b32276ec20` | 12 | ![径向旧图](before/radial.png) | ![径向新图](after/radial.png) | 4,157 |
| 高斯模糊 | `062c9dd787a8811f` | 4 | ![高斯旧图](before/gaussian.png) | ![高斯新图](after/gaussian.png) | 6,062 |
| 方向模糊 | `4625e82b214e5d00` | 5 | ![方向旧图](before/directional.png) | ![方向新图](after/directional.png) | 7,015 |
| 色散 | `41184079621bbec2` | 17 | ![色散旧图](before/chromatic.png) | ![色散新图](after/chromatic.png) | 4,546 |
| Polyline | `0c9ae24051c88594` | 7 | ![武器丝带旧图](before/polyline.png) | ![武器丝带新图](after/polyline.png) | 3,247 |

## 屏幕滤镜

原客户端先按距离筛选，再按活动 Document 的索引决定槽位。径向、高斯和方向模糊竞争一个槽，色散独占另一个槽，在模糊之后绘制。`FaBP=1` 通过文档监听器查询施术者原点，包括 C012 的挂点覆盖与命令变换。查询失败时改用相机。此路径可在该版 `ffxiv_dx11.exe` 的 `0x1403ca970` 至 `0x1403caa41` 查到，距离淘汰与索引比较分别在 `0x1403b71db` 与 `0x1403b730c`。

四组图均以相同原包角色作为背景。高优先级文档取自 `ex1/020101.win32.dat0` 偏移 12,983,936，索引键 `5b36166a136b069b`，播放到第 3 帧。其径向模糊使用施术者参考点，距离区间为 20 至 120。受控宿主将 C012 参考点沿 X 移动 200，保留滤镜中心。旧行为读取未变换的物体位置，使超距的径向模糊继续占槽。

前三个低优先级文档依次取自 `ffxiv/080000.win32.dat0` 偏移 346,388,224、3,494,358,016、3,274,499,712。色散文档取自 `ex5/020501.win32.dat0` 偏移 3,876,745,344，通过原档的外部触发号 3 启动。播放器加载完整 AVFX、宿主 ElementId、相机与确定性随机状态，逐帧推进；四组均通过分步播放。截图只提交各自待测的屏幕滤镜，排除旁支几何和其他滤镜的干扰。

修正后，四组超距并发画面均与单独播放低优先级滤镜逐像素相同。把高优先级参考点移回原点后，三个模糊样本均与单独播放高优先级模糊相同，色散样本则同时显示色散与模糊。颠倒批次提交顺序得到相同画面。释放高优先级文档后，已上传的旧批次也失去占槽资格。

## 独立武器丝带

原档 `vfx/monster/d1016/eff/d1016sp_07c0t.avfx` 位于 `ffxiv/080000.win32.dat0` 偏移 95,904,512。受控 C012 将整份 AVFX 及五张原始纹理挂在独立的群星手锯（`w5004b0008.mdl`）上。旧代码只遍历持有者的子实体，独立武器被当作缺少端点。现在直接读取武器本身的主手点，第 7 帧四条丝带的起止顶点逐条匹配当帧 ElementId 3 和 5。确实缺任一端点时，继续沿原版单中心轨迹绘制。

## 三项仍为部分支持

- **PrLk**。原档 `62eed9bca60b3231` 的发射器 7 通过粒子定义 15 链接子发射器 8、9。原档在第 0 帧创建两者；仅将两个条目的 GenD 设为 3 后，两者均在第 3 帧创建。与客户端 helper 的两条工厂调用一致，延迟回调传空链接。结束时，带延迟且数量不超过一的条目跳过参数分配和工厂；即时结束派生与多次延迟结束派生仍有限制。
- **预推进碰撞**。Quad、Windmill 的空更新回调不更新粒子变换，现可跨出生预推进保留首条普通碰撞线段。原档 `43c354566314d82a` 的 Quad 使用 Coll=0；在受控副本上给发射器 2 的第 1 个 ItPr（零基）设置三帧预推进，首次普通更新仍只射出一条线段，命中家具 26 的 PCB，Y 为 −0.02446238。空更新会积分运动的粒子仍需逐步保留命中历史。
- **Point Binder**。固定 ElementId 使用 bFTO 时，属性位置与发射器偏移都随目标旋转。单测覆盖 90° 旋转、bStG、循环边界、重播及缺失目标。原包 `m0539sp03c0w.avfx` 的第 2 个绑定器使用 bFTO、bStG 和 ElementId 17，`m0656sp_10_c0x.avfx` 的 Point 同时使用 bFTO、bATS。两份完整文件均在 C012 回归中分步播放了 90 帧。Character 监听器的 BPID=0 命名骨骼、部分复合绑定和动态弹簧仍需宿主提供数据。

全包 57,743 份 AVFX 按每个 ItPr/ItEm 容器内最后一次字段赋值核查。未检出已启用条目同时设置 PrLk 与结束触发，或同时设置粒子碰撞、正 StFr 和 bStN。以上两项的组合边界使用受控输入验证。

## 复现

设置 `XIV_GAME_DIR` 指向上述版本的 `game` 目录，设置 `XIV_ALLOW_GPU_TESTS=1`。可将 `XIV_SCREEN_SLOT_CAPTURE` 指向已有的空目录保存 PNG。每个特性的修改前截图使用相同夹具在基线编译，保留旧行为的读回值。

```sh
nix develop --command cargo test --locked -p icexiv-avfx
nix develop --command cargo test --locked --lib
nix develop --command cargo test --locked --lib --features gpu-tests
nix develop --command cargo test --locked --lib --features gpu-tests retail_screen_slots_resolve_overlapping_documents -- --ignored --nocapture
nix develop --command cargo test --locked --lib --features gpu-tests retail_static_ribbon_uses_the_standalone_weapon_endpoints -- --ignored --nocapture
nix develop --command cargo test --locked --lib --features gpu-tests browser_device_limits_support_all_vfx_pipelines_and_buffers -- --ignored --nocapture
nix develop --command cargo check --locked --target wasm32-unknown-unknown --lib
```

AVFX 单测通过 1,174 项，默认跳过 67 项。renderer 默认库测试通过 633 项，启用 `gpu-tests` 通过 637 项。上列两个原包渲染测试、WebGPU 设备限制测试及 wasm32 检查均单独通过。能力树构建与一致性检查通过，Python 和 Node 各通过 5 项测试。

额外运行整个 workspace 的 `--features gpu-tests --no-fail-fast` 时，唯一失败的是 `detached_controller_queues_one_trigger_and_outlives_its_command`。基线 `7181c76` 的同一测试也在 `tests/c012_controller.rs:142` 返回 Detached，断言期望 Released。
