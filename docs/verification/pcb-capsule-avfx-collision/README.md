# 动态胶囊体、PCB 碰撞与 EID 挂点

国服 Win32 `2026.11.25.0000.0000`，NVIDIA GeForce RTX 4070 Ti SUPER，驱动 620.85.02，Vulkan，256×256 RGBA8 sRGB。对照来自渲染器回读。每组重置场景时钟和随机流，保持机位、角色、时间步与特效一致。表中统计至少一个 RGB 通道变化的像素数，差分图为各通道绝对差乘 8 后饱和。

**原包边界**　本次逐个读取 59 份 SqPack 主索引，解压 AVFX 条目并检查 Coll 低四位，88 份有碰撞定义，60 个销毁、53 个吸附、0 个反弹。与[原有扫描](../avfx-bindings-collision/README.md)一致。原档可验证碰撞销毁，反弹用原包粒子单字段控制组验证。没有原生反弹样本或游戏客户端逐像素对照。默认 VFS 仍有 998 件家具缺独立 PCB、780 件角色类物品缺独有 EID 端点。三项均保留 partial。

## 同一帧的表面查询

- `src/scene/runtime/actor.rs` 让 `Scene::actor_capsules` 与碰撞刷新读取同一份 PHYB 世界空间求解结果。每个场景步在动作更新前，用既有可见实体遍历和同一把锁更新家具放置与胶囊体快照。禁用物理后清除旧形状。空列表不分配胶囊体缓冲，未使用碰撞或 FitGround 的动作不创建查询对象。没有新增 GPU 管线、绑定或着色器。
- `src/scene/runtime/capsule.rs` 对有限线段做包围盒排除，求圆柱侧面和两端半球的入射根，按轴向范围裁剪。零长度轴按球处理。球扫掠按半径和求交并回推接触点。AVFX 沿用原有点粒子线段，粒子从体内离开时不反弹。每步使用当时的角色形状，未对两次求解之间的骨骼运动做连续插值。
- `src/scene/timeline/ground.rs` 比较家具 PCB 正面、地形、角色胶囊体与动作三角形的命中比例，选最近者。动作查询跳过 owner 的胶囊体，保留其 PCB。公开的 `Scene::ground_hit` 查询全部可见表面。FitGround 从对象 Y+1 向 Y−10 查询，未命中保留原矩阵。使用 owner 排除是预览策略，原客户端的角色过滤掩码仍待确认。
- AVFX 继续按原有 Coll 分支销毁、反射或吸附。反射对当前注入速度作 0.9 衰减，沿命中单位法线反射，保留已累计位移。确定性测试 `moving_capsule_reflects_particle_before_pcb_and_filters_owner` 把胶囊体移入粒子和墙面之间，粒子 Z 依次为 0.075、0.0125、−0.1，自身排除时命中 Z=0.1 的墙。`fit_ground_uses_foreign_capsule_and_skips_own` 经 Point Binder 实测自身 Y=0、其他角色 Y=0.5。`capsule_sweep_handles_caps_sphere_and_exits` 覆盖端部、退化球和出射。

## GPU 对照

两份 AVFX 均来自 `ffxiv/080000.win32.dat0`，用受控动作宿主加载原始纹理和模型。帧从 0 计，先推进再采样。碰撞测试为 `gpu_cn_pcb_and_moving_capsule_particle_contacts`。

**原档销毁**　偏移 862965376，散列 `43c354566314d82a`，Quad 1 的 Coll=0 保持原样。每帧 1/60 秒。B 组将室内家具 26 的原包 PCB 旋转 π 绕 X 轴作为上方碰撞面，A 组移除碰撞网格。第 5 帧两图完全相同，第 6、7 帧 A 组粒子 Y 为 1.5455132、1.9540386，B 组粒子已销毁。

**受控反弹**　偏移 76016512，散列 `d56bd9d7ac1b2a9b`，SphereModel 发射器 3、Quad 5。A 组保持 Coll=−1，B 组只将该粒子 Coll 改为 1。每帧 1/30 秒。两组第 17 帧逐字节相同。用 A 组第 17 至 18 帧的运动段在第 18 帧快照上独立查询接触点，与后续 GPU 采样区分开。第 19、20 帧 A 组 Z 为 0.24329951、0.25172007。

| 表面 | 接触点 XYZ | 法线 XYZ | B 组第 19、20 帧 Z |
|---|---|---|---|
| 家具 26 PCB 绕 X 轴 −π/2 | 0, 0.12612928, 0.21846238 | −0.010091, 0, −0.999949 | 0.19933894 → 0.19176200 |
| c0101 动态胶囊体 | 0, 0.12456728, 0.21575690 | −0.000001, 0.112919, −0.993604 | 0.20256380 → 0.19616039 |

胶囊体组两次都启用 PHYB，角色每帧沿 X 移动 0.001，第 18 帧检测腿部胶囊体移动 0.018，并断言接触点到胶囊体表面的距离小于 1e−5。只切换粒子响应，排除布料形变干扰。两个表面的反射轨迹均由 Z 递增变为递减。

**EID**　`gpu_cn_eid_hand_binders_follow_affine_bones` 使用 `chara/human/c0101/skeleton/base/b0001/eid_c0101b0001.eid` 的 32、33 号手部端点。受控动作将偏移 862965376 的原包 Point 特效分别绑定到两端，每帧 1/60 秒。该对照核验角色 EID 路径，未改动武器或原有 TMB。角色绕 Y 旋转 0.2 弧度，缩放为 (1.1, 0.9, 1)。独立重算世界矩阵 × 父骨矩阵 × 平移 × Rz × Ry × Rx，核对位置、三轴与首帧粒子中心，误差均小于 1e−5。两端世界坐标分别为 (−0.632148, 0.908154, 0.105727) 和 (0.623419, 0.908154, −0.148789)。本样本未发现变换错误。

| 测试与帧 | A | B | 差分 | RGB 变化像素 |
|---|---|---|---|---:|
| 原档销毁 6 | ![原档销毁 6 a](retire-6-a.png) | ![原档销毁 6 b](retire-6-b.png) | ![原档销毁 6 diff](retire-6-diff.png) | 14,513 |
| 原档销毁 7 | ![原档销毁 7 a](retire-7-a.png) | ![原档销毁 7 b](retire-7-b.png) | ![原档销毁 7 diff](retire-7-diff.png) | 11,525 |
| PCB 反弹 19 | ![PCB 反弹 19 a](pcb-19-a.png) | ![PCB 反弹 19 b](pcb-19-b.png) | ![PCB 反弹 19 diff](pcb-19-diff.png) | 178 |
| PCB 反弹 20 | ![PCB 反弹 20 a](pcb-20-a.png) | ![PCB 反弹 20 b](pcb-20-b.png) | ![PCB 反弹 20 diff](pcb-20-diff.png) | 61 |
| 胶囊体反弹 19 | ![胶囊体反弹 19 a](capsule-19-a.png) | ![胶囊体反弹 19 b](capsule-19-b.png) | ![胶囊体反弹 19 diff](capsule-19-diff.png) | 189 |
| 胶囊体反弹 20 | ![胶囊体反弹 20 a](capsule-20-a.png) | ![胶囊体反弹 20 b](capsule-20-b.png) | ![胶囊体反弹 20 diff](capsule-20-diff.png) | 65 |
| EID 32 / 33 0 | ![EID 32 / 33 0 a](eid-0-a.png) | ![EID 32 / 33 0 b](eid-0-b.png) | ![EID 32 / 33 0 diff](eid-0-diff.png) | 29,600 |
| EID 32 / 33 1 | ![EID 32 / 33 1 a](eid-1-a.png) | ![EID 32 / 33 1 b](eid-1-b.png) | ![EID 32 / 33 1 diff](eid-1-diff.png) | 58,512 |

## 复现

在配置好外置 CARGO_TARGET_DIR、TMPDIR、XIV_GAME_DIR 及 CARGO_PROFILE_DEV_DEBUG=0 的 Nix 开发环境中运行。原档偏移与上述国服版本绑定。

```sh
export XIV_ALLOW_GPU_TESTS=1
export XIV_AVFX_CAPTURE="$(mktemp -d)"
cargo test --locked --lib actor::capsule
cargo test --locked --features gpu-tests --lib bindings_collision::contact -- --nocapture
```
