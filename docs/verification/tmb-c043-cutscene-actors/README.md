# 国服 C043、CUTB 真实演员与 C063 音视验证

国服 Win32，客户端 SHA-256 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。只读分析，未启动或修改进程。所有地址为十六进制 RVA，基址 0x140000000。REA 校验了 PE 身份，指令提供器不可用，以下反汇编来自 GNU objdump。可用 `objdump -Mintel -d --start-address=0x140b29920 --stop-address=0x140b29c14 "$XIV_GAME_DIR/ffxiv_dx11.exe"` 复查。独立与嵌入时间线的计数方法见[前次扫描](../tmb-cutscene-parity/README.md)。

[回归代码](../../../src/scene/cutscene/gpu.rs)使用 RTX 4070 Ti SUPER、Vulkan、256 × 256 RGBA8 sRGB 读回。逐像素比较，任一分量不同计一次。图为渲染器实拍，未采集零售客户端帧。标为键的 16 位十六进制数由主索引目录和文件名的两个 32 位哈希拼接。测试直接查索引定位 DAT，不依赖机器上的固定文件偏移。

## C043

[武器采样与装配](../../../src/scene/timeline/weapon.rs)以独立脚本起点为基线。调用方选择宿主装备和挂点，按时间取 weapon_frame，分别对弓或预装的槽模型调用 apply_arrow、apply_slot。切换时校验父骨架。下列为同一真实 c0501 角色上的对照，除类型 1 单独展示弓。脚本均来自 ffxiv/040000。类型 2、3、5 各重采样前一帧并断言逐字节相同。

| 类型 | 来源和起止 | 对照帧 | 不同像素 |
|---|---|---|---:|
| 1 | rol_common/rol023，29dbe76f8dfdf510，隐藏 w0601 的 atr_arrow | 12 → 13 → 18 | 3344 / 3344 |
| 2 | 3ac5fe9f86307d30，演员 2 轨 8 命令 17，初始箭矢隐藏 | 0 → 1，第 2 帧保持 | 11495 |
| 3 | d1aedb6d1f40f278，演员 2 条件轨 7 命令 14，宿主给出 Item 4697 胡桃面包 | 14 → 15，第 60 帧恢复 | 38 |
| 5 | d1aedb6dd812edf8，演员 2 轨 3 命令 6，清空预装的 w0101 b0007 | 90 → 91，第 92 帧保持 | 671 |
| 8 | rol_common/rol025，启用 C043 所属轨，右手 w0694 | 0 → 1，第 86 帧恢复 | 11755 |

![1 显示](arrow-0.png) ![1 隐藏](arrow-1.png) ![1 恢复](arrow-2.png)

![2 前](c043-2-0.png) ![2 后](c043-2-1.png)

![3 前](c043-3-0.png) ![3 后](c043-3-1.png)

![5 前](c043-5-0.png) ![5 后](c043-5-1.png)

![8 前](c043-8-0.png) ![8 后](c043-8-1.png)

箭矢按名称加入或移出隐藏网格集合，未改变几何。轨道相机会按可见网格自动重新取景，因此差值包含构图变化，不能当作箭矢面积。此前测试用索引退化固定取景，数值不可直接比较。

### 挂点和客户端边界

- 国服 c0101 SKLB 的手部实际为 n_buki_r / n_buki_l。背部为 j_buki_sebo_r / j_buki_sebo_l，腰部为 j_buki_kosi_r / j_buki_kosi_l。c0501 实测同名六骨。依次把同一面盾移到左手、左背、右背、左腰、右腰、右手，相邻差 1081、502、978、1097、875。
- b29981、b2998a → b29a78、b29a6c → 8b12c0。8b133c 查类别 3，8b134c 比较 326277，8b137c 查 21955b8 的 atr_arrow。b29b5f–b29b73 退出只分派 1、3、8。1 经 b29bf5–b29c04 恢复箭矢，2 和 5 没有相应退出写入。
- 3 在 b29a22 取虚槽 +288，b29a2d 核对 +50，b29a35 取 +48。8349a4–8349ca 依次处理 1000000 和 500000 的物品编号偏移，8349ce 要求行号小于 ce41，8349de–8349ea 查表 0a。b29a49 读记录 +18 的 64 位模型。原包 Item 第 47 列确在 +18，4697 和 1004697 均查得 0x1000126ad，即 w9901 b0001 v1。b29a54 以模式 1 进入，b29bd5–b29bf0 以模式 3 退出。需要宿主提供匹配动作的物品号。
- 3 与普通组 8 走 8afef0。8affd3 查 +f0，8afffa–8b0007 传索引 2。5 在 b299f9 清 r8d，b29a06–b29a0a 传索引 2、模型 0。8af92a 限制索引小于 3，8af93b–8af947 以步长 70 访问 +10，故索引 2 对应 +f0。b299b1–b299ca 的另一组走 8b05e0，8b05e6 取 +160，8b0621–8b062b 以索引 0 调 8b0230。宿主组、重叠窗口引用计数及最终挂点路由尚未完整还原。
- 同一类型 5 命令另验证宿主显式选择左手 → 左背。右手固定 w0201 b0001，左手分别持盾和另一把 w0201，差 1081、587 像素。原包死亡动作只证明清槽，单凭选择器无法推断清槽后必定背负，或是哪种装备。保留 partial。

![左手](anchors-0.png) ![左背](anchors-1.png) ![右背](anchors-2.png)

![左腰](anchors-3.png) ![右腰](anchors-4.png) ![右手](anchors-5.png)

![剑盾前](shield-back-0.png) ![剑盾后](shield-back-1.png)

![双持前](dual-back-0.png) ![双持后](dual-back-1.png)

## CUTB 真实演员

[演员装配和 PAP 采样](../../../src/scene/cutscene/binding.rs)从 CTAL 的 kind 4 和 base_id 查 ENpcBase、ModelChara。两份 NPC 的 NpcEquip 均为零，取 ENpcBase 列 36–61 的 26 字节外观、列 71/76/79/82/85 的头身手腿脚及双染色。脸号按装配 API 转为零基，c0901 第 104 号脸对应 f0104，f0105 在原包不存在。支持另查非零 NpcEquip 的同类字段，本组图片未覆盖该分支。宿主选单条身体 TMTR 并提供 PAP，按 C010 记录名匹配，重叠身体片段拒绝绑定。尚未处理表情层、剧情分支选择和全部镜头父子节点。

| CUTB、CTTL 序号从零起 | CTAL ff000008 | 身体动作与来源 |
|---|---|---|
| cut/ex1/clsarm/clsarm60010/clsarm60010.cutb，6cd0bfd03b9427e7，8 | 1012525，c0501 | 轨 13 命令 43，cbfm_move_run，ffxiv/040000 键 18abb7a643a8e3fe，源 0–150 |
| cut/ex1/clsgld/clsgld60010/clsgld60010.cutb，b217b7fa0515f85d，6 | 1013879，c0901 | 轨 20 命令 50，b_clsgld60010_04a，ex1/030100 键 fb997c635c193537，源 10–70 |

按 C010 源帧范围和 30 Hz 采样。第一段跑步 n_root 平移为零，n_throw 的 Z 在第 2、9 帧为 0.332101、1.495629，n_hara 为 0.255933、1.443418。提取 n_throw 相对位移并从根局部姿势扣除共同位移，避免重复平移。累计整周期及片段位移，遇 C018 重置基准。世界 X 从 24.24857 到 25.41209，129 → 130 帧从 45.41132 重置到 40.89771。第二段 X 从 20.4 到 20.19710，动作期间未测到额外根平移。此策略验证了所选片段，不保证其他骨架和混合轨道均以 n_throw 表示移动。

镜头采用 C004 根节点的角度、视角映射到预览相机。动作图固定相机，走位图为抵消自动居中，将相对 X 钳到 ±1 后乘 −0.35 作为水平平移。每组倒拖复现首帧，切镜图同时包含身体姿势变化。C048 的一个触发帧与阅读时长分开。单字幕预览估计显示至下一条对白或 CTTL 结束，首条分别为 [158,270)、[30,65)。未推断玩家推进、语音或客户端 UI 的真实停留时长。

| 过场 | 动作 | 切镜 | 走位 |
|---|---|---|---|
| clsarm60010 | 2 → 9，9986 | 119 → 120，8493 | 129 → 130，14930 |
| clsgld60010 | 151 → 177，12225 | 144 → 145，11183 | 144 → 145，14217 |

![跑步前](clsarm60010-action-0.png) ![跑步后](clsarm60010-action-1.png)

![切镜前](clsarm60010-cut-0.png) ![切镜后](clsarm60010-cut-1.png)

![走位前](clsarm60010-move-0.png) ![走位后](clsarm60010-move-1.png)

![动作前](clsgld60010-action-0.png) ![动作后](clsgld60010-action-1.png)

![切镜前](clsgld60010-cut-0.png) ![切镜后](clsgld60010-cut-1.png)

![走位前](clsgld60010-move-0.png) ![走位后](clsgld60010-move-1.png)

## C063 与演员、镜头

同一条原包 TMB 内各有声音和演员参数。set_actor_script 选择对应演员，Scene 将脚本 RGBA 乘入本体和挂件各自的外观。seek_action 按 30 Hz 推进，visit_sounds 只交付一次，SoundEvent::mix 按记录路径和声音号调用已有的 [Mix](../../../src/audio/mix.rs)。三组均用上述 c0501 角色，移至原点并清除动作覆盖，声音源取原点，监听者取 clsarm60010 第 119 帧镜头位置和偏航。固定混音种子 1，触发序号 0，声像 0.039546。每条断言 48 kHz、48000 帧、96000 个有限 f32，双声道峰值非零且不同。未接扬声器或录制客户端音频。

镜头来自另选的 CUTB，宿主显式对齐。为隔离演员变化，0 帧到参数对照帧都用同一镜头，下一帧切换到 120 帧镜头。最后一列含参数继续变化。C094 第 10 帧额外断言全图为背景色。未还原所有音源绑定模式或游戏混响。

| 命令和 ffxiv/040000 键 | TMAC / 触发帧 / SCD | 左右峰值 | 演员像素差 | 切镜像素差 |
|---|---|---|---|---|
| C068，16771230e63393e9 | 3 / 21 / sound/vfx/monster/se_vfx_monster_wolf_hpkamituki.scd | 0.023749 / 0.024708 | 0 → 30，5158 | 7398 |
| C093，d6226f99b7539106 | 2 / 1 / sound/vfx/ability/se_vfx_abi_shippu_c.scd | 0.017518 / 0.018225 | 0 → 50，5361 | 7602 |
| C094，171788b69cf3c089 | 2 / 2 / sound/vfx/monster10/se_vfx_monster_m0237_show_sp01.scd | 0.022702 / 0.023618 | 0 → 10，5158 | 隐身时不计 |

![C068 前](c068-0.png) ![C068 后](c068-1.png) ![C068 切镜](c068-cut-1.png)

![C093 前](c093-0.png) ![C093 后](c093-1.png) ![C093 切镜](c093-cut-1.png)

![C094 前](c094-0.png) ![C094 后](c094-1.png)

## 定点复核

| 命令 | 客户端证据和实现边界 |
|---|---|
| C006 | 1906996 存载荷指针于 +48，1906aef 调 1906b10。1906c45 / 1906c51 经 1c03b30 / 1c03be0 取目标和附加值，1906c56 排除 ffff。枚举 3 在 1906c83–1906c8e 传入 r12d、ebp、r15d、eax。b298c6 查对象，b298d5、b298e5 查虚槽 +1f0、+290，b29904 调 8ffbe0。此路径未发现把载荷 +0c 的 100 直接作为伤害传入。保留 3525 条一致的原值，不推定单位或服务器结算。 |
| C021 | 22e7700 虚表 +b8 为 1921800，直接 ret。+f8 为 1921760，192176f–1921777 仅处理十六进制 21、58，C021 枚举 13 跳到 19217ef。19217ae 取 +0c 的分支属于 58。两条原包链接指向 C012 的 19、25，参数 1，仍未证明最终消费或停止 VFX。 |
| C215 | 1914483 设置角色 +1d4 的 04，19144b3 清除。9066a4 先查该位，否则 9066b4–9066bb 取记录，835bee 指定表 26，9066c5 测 +1a 的 08，缺记录返回假。只读扫描 .text 未见直接 E8 调 9066a0，.rdata 在 2195d00、2195fd8、21962c0、21a3778、2412e10、2413280、246aee8 引用该查询。Script::model_query 支持覆盖和原模型位回退，最终显示消费仍未确定。 |
| C056 | 192a4e7 核对实例类型 7，192a4f1 将紧凑 +0c 的 f32 以 cvttss2si 转为有符号 64 位，192a4fa 调 74ebb0。74ebbd 取 edx，74ebbf 置 +a8 的 08，74ec13–74ec22 把低 32 位传给声音虚槽 +b8。相邻停止分支 192a4c4 → 74eb60，74eb66 清 08，74eb7c 调虚槽 +120。Operation::layout_sound_argument 只实现紧凑格式转换。宽样本 32037725e639161b 的 40 字节载荷 +18 标志 40，+1c 绑定 faa9，+20、+24 都是 0（偏移及数值均为十六进制）。缺少非零样本和独立处理器证据，不能外推单位、标志或混音。 |

## 复验

按任务规定的 Nix 开发环境与外置缓存运行。以下只写入外置目录和指定截图目录。

```sh
nix develop --command bash -lc '
set -euo pipefail
unset NIX_LDFLAGS NIX_CFLAGS_LINK NIX_CFLAGS_COMPILE
export CARGO_TARGET_DIR=/home/azurice/Files/orca/cargo-targets/wave9-tmb-c043-cutscene-actors
export TMPDIR=/home/azurice/Files/orca/tmp CARGO_PROFILE_DEV_DEBUG=0 XIV_ALLOW_GPU_TESTS=1
export XIV_GAME_DIR=/home/azurice/LinuxGames/ffxiv/game
export TMB_CAPTURE_DIR=$PWD/docs/verification/tmb-c043-cutscene-actors
cargo test --locked --features gpu-tests --lib scene::cutscene -- --nocapture
'
```

新增测试为 retail_npc_pap_weapons_and_spatial_audio、c043_latched_selectors_and_host_windows_seek、model_query_override_preserves_model_bit_on_exit、compact_layout_sound_truncates_before_dispatch。另扩展 retail_camera_cuts_and_dialogue_seek 和 retail_cutscene_shots_placements_and_arrow。

## 整合建议

仅建议对 data.tmb 保持 partial / assembly-verified，保留既有统计。未修改 01-data-formats.json。

- summary 建议写为「紧凑和扩展 TMLB 按演员及轨道派发命令。C043 常规组五类状态、C063 空间混音和演员参数已用国服原包验证。」
- details 建议写为「C043 类型 1/2 控制箭矢，3 读取 Item.ModelMain，5 清空槽 2，8 使用内嵌模型。C215 查询按覆盖位和模型位求值。紧凑 C056/057 截断参数，宽 C056 保留原始参数及浮点时间。」
- gap 建议写为「C006 的 100、C021 下游、C215 显示用途、宽 C056 非零参数与实际播放仍待核对。C043 的分组和重叠恢复仍依赖宿主。」

## 门禁记录

- `cargo check --locked --workspace --all-targets` 与 `cargo check --locked --target wasm32-unknown-unknown --lib` 均通过。
- `cargo test --locked --workspace` 累计 1912 通过，147 忽略，0 失败。
- 首轮 GPU 全量运行收到 SIGTERM。以 `RUST_TEST_THREADS=3 XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests` 完整重跑，790 通过，123 忽略，0 失败。两项 CUTB GPU 回归均实际执行。
- `node scripts/check-webgpu-wgsl.mjs --deny-warnings` 检查 14 个模块，0 错误、0 警告。
- 能力树重建与 `python3 tools/capabilities/build.py --check` 通过，Python 9 项、Node 7 项通过。源目录和生成树均仅四项发生变化。anim.tmb_audio_combat 由 runtime-only 升至 visual-verified，其余三项保持原等级，四项状态均为 partial。
