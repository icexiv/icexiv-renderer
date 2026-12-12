# PHYB 披风、尾巴与动态碰撞验证

## 原包字段

国服 `2026.11.25.0000.0000`，沿用[角色类别签名扫描](../cloth-physics/README.md)。10,138 条匹配记录全部通过解析。共 176 个法向平面、170 个椭球、2,907 个胶囊、1,528 个球、0 个三点平面，另有 522 条弹簧。计数覆盖解析器识别的记录，不表示每个碰撞体都被当前角色引用。

- `c0201/hair/h0182` 的 `backhair_nplane` 绑定 `j_sebo_c`。92 字节记录的 +64 是局部点 (0, −0.07, 0)，+76 是法向量 (0.01, −0.1, 0)，+88 为 0。模拟器同名过滤项在第 0 位，side=1。按骨骼逆转置变换法线并归一化，沿外侧法线推离节点。末字段按平面偏距处理，非零值的客户端语义未证实。176 项中有 1 项 cloak_nplane 的局部点、法线及末字段全零，求解器禁用退化平面。
- `c0201/top/t8101` 的 `cloak_ellipsoid` 绑定 `j_sebo_c`。116 字节记录的 +64、+76、+88 是轴向量，+100 才是中心 (−0.04, 0.01, 0)，+112 为 0.11。按轴长乘半径解释，局部半轴为 0.143、0.0913、0.165。11 条链节点掩码均为 3，胶囊占位 0，椭球占位 1，均为外侧。将节点逆变换到单位球后，在径向交点的世界切平面上留出节点半径，属于保守投影。
- 模拟器 +6 为弹簧数，+64 指向相对首模拟器的表。16 字节一项，依次为两个链号、两个节点号（均 u16）及拉伸、压缩两个 f32。522 项均连接不同链，端点均在本模拟器范围内，其中 20 项含根节点。`c0201/top/t0100` 有三链四弹簧，首项连接链 0 和 1 的节点 1，两系数为 0.2 和 0.05。缺失骨骼导致跳链时保留源索引映射。

## 求解与查询

默认关闭。启用 `Scene::set_actor_cloth` 后每个 60 Hz tick 积分两次，所有链同步执行 Verlet，再交替投影六轮。弹簧目标距离来自当前动画姿态，动态端点等权分摊误差，固定根不动，系数限制在 [0, 1]。原包有大于 1 的值，此映射仍是近似。瞬移或不连续时间清除历史。碰撞要求模拟器开启碰撞、名称匹配且节点位掩码命中，跳过 side=2。

胶囊和球的前后端点按子步线性插值。在节点相对坐标中，用两端最大相对速度与半径变化上界保守推进，接触后保留切向滑动。连续掩码命中或相对位移达到合并半径时执行，最多推进 32 次。高速节点和横穿静止节点的移动胶囊均有确定性测试。大角度旋转的真实弧线、擦边未收敛及已重叠的初始状态仍可能漏检。

- `Scene::actor_capsules()` 按角色返回最近求解后经蒙皮修正的世界端点与半径。`scene::runtime::ActorCapsule::clearance` 返回点到表面的有符号距离。球不计入胶囊，关闭或重置后查询为空。
- `Entity::cloth_nodes()` 和 Web `await viewport.actorClothState("actor")` 按需读取骨名、世界位置、局部半径与修正角（弧度），不含无骨名的末端粒子。Web 同时返回胶囊和接触投影次数。
- 这里验证的是骨骼链。未复现 Havok 顶点布料、网格自碰撞、内侧约束、三点平面和全部扩展。间隙仅针对采样节点，不保证三角形无穿透。未与游戏客户端逐帧比对。

## 四帧实测

原生 NVIDIA GeForce RTX 4070 Ti SUPER，Vulkan 620.85.02。Web 使用 Chromium 159.0.8154.58、WASM SDK 和 BrowserWebGpu。测试通过本地 HTTP 读取原生测试从 SqPack 导出的同一批资源，调用 `loadScene`、`setActorCloth`、`setAttachment`、`stepScene` 和 `captureScreenshot`。两组共 16 张浏览器 PNG，SDK 诊断无 WebGPU 未捕获错误、设备丢失或 panic，页面错误为零。

沿用 c0201 resident/idle.pap 的 `cbnm_id0`，静风，绕 Y 轴转动 `0.85 sin(6t)` 弧度。相机 yaw 2.8、pitch 0、距离 3.2。每格 512 × 512，上排关闭，下排开启。像素差指同平台同列全画面任一 RGB 通道变化的像素数，包含其他链和阴影。摆角只取指定骨组的最大修正角。原生按 tick 手动采样 PAP，浏览器通过场景时钟推进，摆角最大差 0.030° 以内。间隙单位为世界单位，角色缩放为 1。

### c0201 e0622 红色短披风

槽 4，modelMain 66158，EST 指向 top/t0622。两条链均引用从 `j_sebo_a` 到 `j_sebo_b` 的 `cloak_capsule`，半径 0.115。原生独立从 PAP 和附加绑定姿态重建两侧 `j_ex_top_b_*`，核对导出的胶囊端点及节点表面间隙。Web 直接读取求解节点。摆角取上装骨架。

|秒|原生像素|Web 像素|原生角度|Web 角度|原生最小间隙|Web 最小间隙|
|---:|---:|---:|---:|---:|---:|---:|
|0.2|28512|28781|16.293°|16.322°|0.019058|0.019037|
|0.4|29052|29401|21.056°|21.059°|0.008656|0.008702|
|0.6|30239|30479|11.826°|11.831°|0.036131|0.036171|
|0.8|29155|29460|21.463°|21.457°|0.016228|0.016310|

![RTX 披风](cape.png)
![Chromium 披风](cape-web.png)

### 猫魅族 c0801 t0001 尾巴

模型 `obj/tail/t0001/model/c0801t0001_til.mdl`，链来自 `skeleton/base/b0001/phy_c0801b0001.phyb`。本次扫描未找到单独的 tail PHYB。摆角取 `n_sippo_b..e`。尾链没有过滤项，节点掩码与半径均为零。下表间隙是 c、d、e 三个骨点到角色全部导出胶囊的最小距离，仅作外部查询验证，不能据此声称尾巴发生碰撞。

|秒|原生像素|Web 像素|原生角度|Web 角度|原生最小间隙|Web 最小间隙|
|---:|---:|---:|---:|---:|---:|---:|
|0.2|2264|2296|30.750°|30.755°|0.339934|0.339963|
|0.4|2504|2529|35.191°|35.183°|0.331853|0.331901|
|0.6|2544|2634|25.833°|25.831°|0.341500|0.341527|
|0.8|2455|2497|8.350°|8.352°|0.339914|0.340009|

![RTX 尾巴](tail.png)
![Chromium 尾巴](tail-web.png)

## 复验

在 Nix 开发环境内设置外置 CARGO_TARGET_DIR、TMPDIR、CARGO_PROFILE_DEV_DEBUG=0、XIV_ALLOW_GPU_TESTS=1、XIV_GAME_DIR，并清除 NIX_LDFLAGS、NIX_CFLAGS_LINK、NIX_CFLAGS_COMPILE。Playwright 由 NODE_PATH 提供。只在临时目录保存游戏资源。

```sh
export CLOTH_WEB_INPUT=$(mktemp -d) CLOTH_DIR=docs/verification/cloth-physics-complete
pkg=$(mktemp -d)
cargo test --locked --test phyb -- --nocapture
cargo test --locked --features gpu-tests --test cloth -- --nocapture
cargo build --locked --target wasm32-unknown-unknown --lib
wasm-bindgen --target web --out-dir "$pkg" "$CARGO_TARGET_DIR/wasm32-unknown-unknown/debug/icexiv_renderer.wasm"
cp web/*.js "$pkg/"
CHROMIUM=$(command -v chromium) node tools/check-cloth.cjs "$pkg" "$CLOTH_WEB_INPUT" "$CLOTH_DIR"
```

## 整合时建议同步 assembly.pcb_collision

建议 gap 改为「默认 VFS 缺失 998 件家具的独立 PCB 文件，角色动态胶囊体尚未接入 AVFX 粒子与 FitGround 查询。」

建议 details 追加「启用角色 PHYB 后，Scene::actor_capsules 按角色导出求解后的世界空间胶囊体，ActorCapsule::clearance 支持点到表面的有符号距离查询，Web 可通过 actorClothState 读取。」

对应测试为 `gpu_cn_cape_tail_and_dynamic_capsules` 和 `swept_capsule_blocks_node_and_moving_arm`。

## 门禁结果

原生 workspace/all-targets 与 wasm32-unknown-unknown 库检查通过。工作区测试通过 1,892 项、忽略 144 项，gpu-tests 通过 765 项、忽略 120 项，两组均无失败。Chromium WGSL 校验覆盖 14 个模块，0 错误、0 警告。能力目录 build.py --check、Python 9 项与 Node 7 项测试均通过。另从四张 PNG 重新读取上下两排 RGB，16 个像素差计数与日志一致。
