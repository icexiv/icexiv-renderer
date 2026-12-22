# 国服 TMB 命令与 CUTB 局部时间线

国服 Win32 `2026.11.25.0000.0000`。静态读取 ffxiv_dx11.exe，SHA-256 为 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。下表是十六进制 RVA，镜像基址 `0x140000000`。沿以零结尾的标签找到描述表内的字符串指针，向前 16 字节为描述项起点，从起点 +40 取工厂，再追构造器的虚表写入和槽 31、32、27、65。共享处理器按内部枚举分派。字段偏移从载荷首字节起算，不计 8 字节 tag/size。

运行 `python3 docs/verification/tmb-cutscene-parity/census.py "$XIV_GAME_DIR/sqpack"` 可重计。59 个主索引、1,803,008 条索引记录，按文件签名命中 24,344 个独立 TMLB、4,013 个 CUTB。统计包括未还原路径的资源。39,928 段 CTTL 以紧凑 TMLB/TMDH 开始，另 6 段非标准前缀跳过。下面统计原始记录数，不保证条件轨可达。独立封套与布局原始证据见[扩展格式](../parity-100pct-and-tmb-ext/README.md)和[低频命令](../anim-tmb-parity/README.md)。

## 客户端处理器

| 命令 | RVA / 消费证据 | 实现与限制 |
|---|---|---|
| C043 | 描述项 28ca140，构造 1926820，进入 1926920 → 1926ae6 → 18fd570，退出 1926bd2 → 18fd5c0。+12 u32 为选择器，+16 u64 仅类型 8 复制至宿主 +f8。每组 9 个槽，+718 计数、+6d0 状态、+760 首次进入值。18fde09 开始遍历，进入 b29920，退出 b29b40。 | 186 条。Script 按演员给出各窗口，可同时保留多条。嵌套状态的宿主引用计数与恢复策略未在场景中自动执行。 |
| C043 1、2 | 110、3 条。b29981、b2998a 分别传 false、true 给 8b12c0。检查模型类别 3 和 `0x326277`（wb2），8b137c 查询 21955b8 的 `atr_arrow`，8b13c6 写入属性位。类型 1 退出 b29bf5 传 true、模式 2。 | WeaponState::Arrow。实测类型 1。属性仅应用到带箭矢的模型，未推定为整把弓或副手显隐。 |
| C043 3、5、8 | 2、13、58 条。3 经 b29a22 检查虚槽 +288 返回记录的 +50，读取 +48 查 8349a0，再以结果 +18 调 8afef0。样本 eat/drink。5 在 b299dc 以 edx=2、r8d=0 调 8af8d0。8 在 b299b1 按组选择 8b05e0 或 8afef0。 | HostItem、SlotTwo、Inline。无法由这些分支单独证明固定的右手、副手或背负挂点，保留宿主选择。 |
| C117 / C177 | 1,178 / 103 条，+12 引用 TMFC。1927a00 钳位后分别经 1927d09 → 8c04e0、1927ff3 → 8c06c0。两者在 8c0576 / 8c070b 调 1807430，+76 非零才写 +60。C117 的另一分支经 180f3f0 核对对象后写 +328。 | ActionPlayer::movement_position 为普通宿主路径提供采样。1806df3 求目标减起点，1806e54 从三维长度扣有效停距，负值归零，乘 +60 后 46d710 缩放方向，1806e81 加回起点 XZ，1806ea1 取当前 Y。速度随曲线变化，固定端点时为有效行程乘进度对秒的导数。没有从 TMB 推定固定米数或速度。特殊分支、碰撞、停距与目标更新依赖宿主。原有无目标预览保留单位步长。 |
| C202 | 1,005 条，1914bf0 / 1914e80。+12 部件号，+16、+17 是进出隐藏位，1914cf2 / 1914dad 查模型属性。 | 沿用已有部件派发，不参与位移。 |
| C021 | 2 条。描述 28c9e70，枚举 13，虚表 22e7700。1921760 只接受 21、58，13 跳到 19217ef 返回。+12 指向 C012 的 19 或 25，+16 为 1。 | 只输出 Linked 引用与参数。无证据判定停止或重启 VFX。 |
| C215 | 2 条。1914470 / 19144a0 设置和清除角色 +1d4 位 2，9066a0 查询时短路返回真，否则检查模型 +1a 位 3。+12、+16 均为零。 | ModelFlagOverride 窗口，最终显示用途未确认。 |
| C056 | 6 条紧凑与 1 条宽。紧凑 192a4d7 → 74ebb0 处理类型 7 布局声音。宽样本 32037725e639161b 的 TMAC 3 → TMTR 5 → 命令 7。+8 ID，+16、+20 f32 为 0、1，+24 标志 64，+28 绑定 faa9，+32、+36 为 0。 | layout_sounds 沿 u32 链派发。没有确认宽格式的独立运行时处理器、参数非零语义或时间单位，不套用紧凑时钟。 |
| C006 / C011 | 3,525 / 17,407 条。共用工厂 18c2d90、虚表 2319b90、1906ae0 → 1906b10。1906c45 取目标，排除 ffff，枚举 3 经 1906c8e 调 b298a0，枚举 8 经 1906c77 调 b294f0。C006 +12 恒 100。C011 只有 12 字节公共头。 | HostCommand::Combat 保留有无尾参数。可确认客户端处理目标事件，未证明服务器伤害计算或 100 的量纲。 |
| C004 / C018 / C048 | C004 工厂 18c2d30、虚表 231a370、190bb50、190c420 → 190c9c0。190cc9d 用常数 232816c 除以镜头参数，调用 1e00edc 后加倍，写 +190。C018 的 +12、+24、+36 是平移、旋转、缩放，布局分支 192a0c9。C048 虚表 231dcc8，191bef9 取 +36 的相对字符串。 | 镜头节点、TRS 与文本触发见下。没有将独立 C006 解释为缩放。 |

## 播放器和样本

另取两段过场核对跨类型分布，以下为原始命令起点，尚未加轨道偏移。副本 bosrav00020（8fdd272e47eb0042）第 2 号 CTTL 有 6 条 C004、4 条 C018、25 条 C010，C048 在 172 帧引用 TEXT_VOICEMAN_03003_820010_RAVANA。剧情 kingml10420（e221710ee2d1379a）第 2 号 CTTL 有 11 条 C004、9 条 C018、10 条 C010、7 条 C048，前两条文本引用在 190、324 帧。这两段仅作结构对照。

[CutscenePlayer](../../../src/scene/cutscene/player.rs) 由宿主选择一段 CTTL 和条件轨，按局部帧推进。TMDH +4 的低 16 位在两份样本分别为 310 和 225 帧，实际播放速率由宿主决定。按 TMAL → TMAC → TMTR 引用定位命令，以演员、轨道、命令的有符号起始帧之和为时间。advance 补发越过的事件，seek 只重建状态。active 返回事件和局部帧，含 C010 的片段名及源帧范围、C002 子时间线名、C049 特效名。C018 的最后一次写入按 CTAL 键保持。没有在两次突变之间添加虚构的行走插值。绑定 PAP、采样根运动、切换剧情分支和解析本地化文本由宿主负责。

C004 载荷 96 / 136 字节各 51,108 / 108,997 条。+12 的 TMFC 引用、+16 的镜头名指针、+20 / +24 的裁剪参数可复查。160,105 条镜头引用中 160,090 条包含下列七个通道，另 15 条不输出完整根姿态。逐引用统计，模式 0 有 9,912,656 个键，模式 1 有 543,721 个键。按通道独立采样线性或 Hermite 键。输出根节点 ff010840–45 的位置与角度、ffff0974 镜头参数和所有原始通道，视角按 `2 atan(7.001510 / lens)` 计算。重叠窗口按开始时间及引用顺序取最后一项。未合成完整父子节点、目标骨骼或景深。C018 188,331 条，C010 165,129 条，C002 3,030 条，C049 36,866 条，C048 50,918 条，其中 50,743 条引用 TEXT_ 前缀且只持续一帧。C048 事件给出文本 ID 和命令起止帧，例如 `TEXT_CLSARM600_02042_BLANSTYR_000_159` 在 [158,159) 触发。这个窗口不能用作字幕阅读时长。

[GPU 回归](../../../src/scene/cutscene/gpu.rs) 使用 RTX 4070 Ti SUPER、Vulkan、256 × 256 RGBA。设置 TMB_CAPTURE_DIR 为已有目录可复验。相邻读回任意分量不同计一个像素。角色使用 c0101 代演。切镜图把根节点角度和视角映射到预览轨道相机；走位图固定相机参数，用一个静止参照角色，另一个取 0xff000008 的相对位移与 Y 轴角，位移按最大一单位归一化。渲染器按双角色包围球自动取景。回退到起点逐字节复现。这些图检验通道变化，无法证明零售版最终构图或 NPC 演技。

| 原包及 CTTL 序号（从 0 起） | 切镜前后 | 走位前后 |
|---|---|---|
| cut/ex1/clsarm/clsarm60010/clsarm60010.cutb，6cd0bfd03b9427e7，8 | 119 → 120，6,464 像素 | 129 → 130，5,439 像素 |
| cut/ex1/clsgld/clsgld60010/clsgld60010.cutb，b217b7fa0515f85d，6 | 99 → 100，5,254 像素 | 144 → 145，6,457 像素 |

![甲胄匠切镜前](clsarm60010-0.png) ![甲胄匠切镜后](clsarm60010-1.png)

![甲胄匠走位前](clsarm60010-move-0.png) ![甲胄匠走位后](clsarm60010-move-1.png)

![雕金匠切镜前](clsgld60010-0.png) ![雕金匠切镜后](clsgld60010-1.png)

![雕金匠走位前](clsgld60010-move-0.png) ![雕金匠走位后](clsgld60010-move-1.png)

国服 `chara/action/rol_common/rol023.tmb`，29dbe76f8dfdf510。演员 2，C043 命令 21，类型 1，窗口 [13,18)。以 w0601 b0001 为宿主，测试端只让 atr_arrow 子网格的索引退化，保留包围盒。第 12、13、18 帧各相邻差 266 像素，首尾相同。常规渲染批次的动态属性切换仍由宿主负责。

![箭矢显示](arrow-0.png) ![箭矢隐藏](arrow-1.png) ![箭矢复位](arrow-2.png)

## 验证记录

- `cargo check --locked --workspace --all-targets` 与 `cargo check --locked --target wasm32-unknown-unknown --lib` 通过。
- `cargo test --locked --workspace` 通过 1,891 项，忽略 144 项。设置 XIV_ALLOW_GPU_TESTS=1 后 `cargo test --locked --features gpu-tests` 通过 764 项，忽略 120 项。以上按各测试二进制输出累加，不将忽略项计为通过。针对新播放器另行运行 `cargo test --locked --features gpu-tests --lib scene::cutscene -- --nocapture`，两项通过，既有 C049 扫描测试标记忽略。
- `node scripts/check-webgpu-wgsl.mjs --deny-warnings` 检查 14 个模块，错误和警告均为零。首次从普通终端启动此脚本时，其内部 cargo check 生成了本地缓存。已移至外置目录，并在指定 Nix 环境重跑通过。
- `python3 tools/capabilities/build.py --check` 通过，Python 9 项、Node 7 项全部通过。五项建议在内存中按 ID 合并并调用 validate_item 校验通过。

## 整合建议

仅修改 data.tmb，维持 partial / assembly-verified。以下 JSON 以 ID 为键，按字段覆盖 04-animation-timeline.json 的对应条目，未列字段保留，数组整体替换。五项均保持 partial。另附[机器可读建议](04-suggestions.json)。新增测试名收录于 tests 字段。

```json
{
  "anim.cutscene_c049": {
    "doc": "../verification/tmb-cutscene-parity/",
    "tests": [
      "retail_camera_cuts_and_dialogue_seek",
      "retail_cutscene_shots_placements_and_arrow"
    ],
    "code": [
      "src/scene/cutscene.rs",
      "src/scene/cutscene/player.rs",
      "src/scene/cutscene/gpu.rs"
    ],
    "parity": "visual-verified",
    "verification": [
      "源码核对",
      "单元测试",
      "CPU 装配",
      "GPU 渲染"
    ],
    "summary": "按所选 CTTL 采样 C004 镜头曲线、C018 多演员站位、C010/C002 动作和 C048 文本触发，保留 C049 与 NPC 解析。",
    "details": "按本地帧推进、跨帧补发和倒拖。RTX 对照使用 c0101 与预览相机。",
    "coverage": "扫描 4,013 个 CUTB。clsarm60010 与 clsgld60010 两条 CTTL 实测切镜、走位与对白。",
    "gap": "分支选择、完整镜头节点合成、NPC 根运动与 PAP 绑定、字幕停留时间由宿主处理。"
  },
  "anim.tmb_prop_weapon": {
    "doc": "../verification/tmb-cutscene-parity/",
    "tests": [
      "retail_prop_windows_hide_and_restore_meshes",
      "c043_type8_payload_decodes_loop_prop_window",
      "host_commands_rebuild_windows_and_preserve_combat_markers",
      "retail_cutscene_shots_placements_and_arrow"
    ],
    "code": [
      "src/scene/timeline.rs",
      "src/scene/prop.rs",
      "tools/action/import_action.rs",
      "src/assets/formats/tmb.rs",
      "tests/anim_tmb_parity.rs",
      "docs/verification/anim-tmb-parity/README.md",
      "src/scene/timeline/script.rs",
      "src/scene/cutscene/gpu.rs"
    ],
    "summary": "支持 C198 和 C043 类型 8 挂件窗口，按轨道输出五种 C043 状态，实测类型 1 隐藏箭矢。",
    "details": "在同一 c0101 右手挂点比较 decifer_start 的 w1916 [10,34) 与 rol025 的 w0694 [1,86)。每个窗口两端分别比对可见性及完整 RGBA。 rol023 第 13 至 18 帧前隐藏 w0601 的 atr_arrow，首尾复位。",
    "gap": "类型 2、3、5 缺少 GPU 对照，副手及背负挂点尚未映射。",
    "contracts": [
      {
        "name": "C198、C043 类型 8 的开闭边界与道具像素",
        "status": "pass",
        "test": "retail_prop_windows_hide_and_restore_meshes"
      },
      {
        "name": "类型 8 布局与长度检查",
        "status": "pass",
        "test": "c043_type8_payload_decodes_loop_prop_window"
      },
      {
        "name": "类型 1 箭矢显隐与复位",
        "status": "pass",
        "test": "retail_cutscene_shots_placements_and_arrow"
      },
      {
        "name": "类型 2、3、5 缺少 GPU 对照，副手及背负挂点尚未映射。",
        "status": "gap"
      }
    ],
    "knownIssues": [
      {
        "id": "c043-other-types",
        "summary": "类型 2、3、5 缺少 GPU 对照，副手及背负挂点尚未映射。",
        "status": "open"
      }
    ]
  },
  "anim.tmb_move_weapon_parts": {
    "doc": "../verification/tmb-cutscene-parity/",
    "tests": [
      "retail_c117_clamps_progress_before_applying_host_travel",
      "movement_parts_and_host_animation_are_absolute",
      "c031_replacement_resolves_each_host_attachment_independently",
      "target_progress_preserves_host_ground_and_standoff"
    ],
    "code": [
      "tools/action/visual_commands.rs",
      "src/scene/timeline/visual.rs",
      "src/scene/runtime/action.rs",
      "docs/verification/tmb-visual-commands/README.md",
      "src/scene/runtime.rs",
      "src/render/model/context.rs",
      "tests/timeline.rs",
      "docs/verification/anim-tmb-parity/README.md"
    ],
    "details": "C177 单通道 TMFC 送入宿主平面位移控制器；两者均在客户端将 TMFC 采样钳入 [0,1]，含原值达 20 的 C117。C202 的开始和结束隐藏位独立。C031 可区分主武器或宠物、副手及两个召唤槽，同目标新动画接管，倒拖恢复前一条。 movement_position 使用宿主目标、停距和当前地面高度采样 C117/C177 通用路径。",
    "gap": "宿主需给出路径端点、停距及地面高度。特殊移动分支、碰撞和 C031 的宿主 PAP 仍待补齐。"
  },
  "anim.tmb_unknown_cmds": {
    "doc": "../verification/tmb-cutscene-parity/",
    "tests": [
      "retail_rare_payloads_decode_typed_fields_and_reject_truncation",
      "retail_layout_cues_follow_actor_time_and_rewind",
      "retail_facing_curve_interpolates_host_heading_and_rewinds",
      "retail_facing_progress_turns_host_actor",
      "retail_tmlb_census_and_six_extended_layouts",
      "host_commands_rebuild_windows_and_preserve_combat_markers",
      "wide_sound_follows_actor_track_links"
    ],
    "code": [
      "src/scene/timeline.rs",
      "src/assets/formats/tmb.rs",
      "tools/action/visual_commands.rs",
      "src/scene/timeline/visual.rs",
      "tests/tmb_command_layouts.rs",
      "docs/verification/anim-tmb-parity/README.md",
      "src/scene/timeline/script.rs"
    ],
    "summary": "C021 派发关联编号，C215 输出模型查询覆盖窗口，宽 C056 按演员、轨道和命令链接输出声音事件。保留 C178 转向与布局派发。"
  },
  "anim.tmb_audio_combat": {
    "doc": "../verification/tmb-cutscene-parity/",
    "tests": [
      "c063_reads_linked_delay_route_and_binding",
      "c063_dispatch_crosses_frames_once_and_resets",
      "retail_c063_to_wave_and_actor_parameters",
      "director_samples_material_camera_scale_and_rewind",
      "host_commands_rebuild_windows_and_preserve_combat_markers",
      "retail_camera_cuts_and_dialogue_seek"
    ],
    "code": [
      "src/assets/formats/tmb.rs",
      "src/scene/timeline.rs",
      "src/scene/timeline/script.rs",
      "src/scene/timeline/visual.rs",
      "src/audio/mod.rs",
      "src/scene/cutscene/player.rs"
    ],
    "summary": "C063 定位声音，C006 与 C011 派发战斗事件。CUTB 采样 C004 镜头及 C018 缩放。",
    "gap": "未实现战斗结算、空间混音或完整镜头节点合成。C006 尾字段 100 的用途仍未核实。"
  }
}
```
