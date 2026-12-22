# TMB 低频命令与动画时间线实证

国服 Win32 `2026.11.25.0000.0000`，59 个 SqPack 主索引、1,803,008 条索引记录，共找到 24,344 份以 `TMLB` 开头的独立资源。扫描器按资源签名定位，两种扩展名和未还原路径的资源均计入。24,338 份使用 12 字节封套，另 6 份的首项位于偏移 32；扩展封套中还有一条 40 字节 C056。全库共 70 种标签，含 TMTR 的独立资源为 24,340 份（标准封套 24,334 份、扩展封套 6 份）。下表分别按文件和记录计数，12 种紧凑载荷共 274 条。每类命令的原始十六进制、各四字节字段的全部取值、同文件伴随命令的计数、首个样本所在 index/dat/offset 及 SHA-256 均可复查。[全包清单](census.json) · [扫描器](census.py)

## 12 种命令

表内长度均为载荷长度，不含 8 字节 tag/size。紧凑记录共用小端前缀 `+0 u16 id, +2 i16 start, +4 i32 duration, +8 u32 binding_word`。帧以 30 Hz 计。布局命令的 `binding_word` 随实例变化，不能仅凭这个词定位任意世界对象。位于 `+12` 之后的零字段保留原值，便于区分后续版本。

| 命令 | 文件 / 记录 · 样本索引哈希 | 长度与特有字段 | 客户端证据、作用对象及渲染处理 |
|---|---|---|---|
| C018 | 6 / 16 · `af46bf2312b8da30` | 48 B。+12 平移、+24 欧拉旋转、+36 缩放，各为 3×f32。实样缩放均为 1。 | 布局变换。`14192a0c9` 将 +12 传给 TRS 构造器，随后读宿主原点并写回实例变换。向布局宿主派发三个向量，保留原始坐标。 |
| C021 | 2 / 2 · `6a7c86aa4b398d81` | 20 B。+12 u32 引用为 19 或 25，+16 u32 均为 1。 | 法系极限技 2251、2252 分别在第 90、143 帧引用同时间线 C012。所查激活槽 `141921760` 对 C021 的枚举值 0x13 直接返回。解析引用和参数；未证实它会启动或终止关联特效。 |
| C056 | 6 / 6 紧凑，1 / 1 扩展 · `e5ec11dc2951c619` | 16 B。+12 f32 均为 0。扩展样本 `32037725e639161b` 有 40 B。 | 开启布局声音。`14192a4d7` 检查实例类型 7，将浮点转为整数后送入 `14074ebb0`，设置活动位并装载/替换 SoundData。紧凑格式结构化；扩展格式保留在清单中，执行依赖音频宿主。 |
| C057 | 4 / 7 · `e5ec11dc2951c619` | 16 B。+12 f32 为 1000 或 1200。 | 关闭布局声音，`14192a4aa → 14074eb60` 清活动位并释放声音。时间参数的物理单位未标定。 |
| C058 | 6 / 6 · `e5ec11dce562d26c` | 20 B。+12 f32 时间参数、+16 u8 模式、+17..19 尾字节，实样均为零。 | 启动布局 VFX。`14192a504 → 140741d60` 针对类型 4 实例启动效果并处理起始时间。宿主收到 effectStart。 |
| C059 | 5 / 7 · `e5ec11dc2951c619` | 16 B。+12 i32 trigger，均为 1。 | 触发布局 VFX。`14192a61b → 140741e60` 记录触发值并送给实例。宿主收到 effectTrigger。 |
| C083 | 4 / 4 · `af46bf23910ec78d` | 16 B。+12 u8 选择器均为 13，剩余三字节为零。 | 查询共享组时间线播放状态，结果进入控制标志。`14192a671 → 1406f90f0 → 140705f30`。播放器向宿主派发等待请求；尚无通用共享组调度器。 |
| C084 | 4 / 4 · `af46bf23910ec78d` | 16 B。+12 u8 选择器均为 13，剩余三字节为零。 | 停止选中的共享组时间线。`14192a76e → 140705e70`。宿主收到停止请求。 |
| C104 | 4 / 10 · `e5ec11dce562d26c` | 16 B。+12..15 四个字节，实包分别为 0/1、0、0、0，时长均为 30 帧。 | 布局实例权重和激活状态。`141912dc0 / 141912c20 / 141912fa0` 处理权重、互补值、实例激活及部分子组。宿主收到原标志和窗口；尚未复现所有实例类型的递归更新。 |
| C178 | 208 / 208 · `63bc19e3e63393e9` | 28 B。+12 u32 本时间线 TMFC id 为 9–35 中的 24 种取值，+16/+20/+24 u32 均为零。时长 1–150。 | 演员朝向运动的归一化进度。原包曲线、宿主角差和多帧 GPU 对照见下节。 |
| C194 | 2 / 2 · `25e776402d6f404c` | 20 B。+12/+16 两个 u32 均为零，两份均在第 550 帧执行一次。 | QTE 界面事件。`141925a30 → 1418d5870` 取 Framework +0x2b68 的 UIModule，调用槽 213。`14078bb40` 取 AgentModule 的 0x105 号 QTE agent，将两个零参数传给 `140c6c250`。解析为 QuickTimeEvent，由游戏 UI 处理。 |
| C215 | 2 / 2 · `8c3dec90db53ba59` | 20 B。+12/+16 两个 u32 均为零。窗口为 [0,635) 或 [360,461)。 | 临时覆盖角色模型查询。`141914470 / 1419144a0` 设置/清除 CharacterData.Flags 位 2（角色 +0x1d4）。Character 虚槽 44 的 `1409066a0` 在该位设置时直接返回真，否则查询模型数据 +0x1a 位 3。解析为 ModelFlagOverride；具体哪一项显示或游戏逻辑使用该查询仍待确认。 |

原生依据为本地 `ffxiv_dx11.exe`，SHA-256 `15a24e8e26491b0cd0cb210897b8cc3540b786cf9d982e4102f6681fefdb3fb4`。上表地址是该 PE 的静态 VA，以十六进制表示。按 tag 的终止零字符串查描述表指针项，该项前 16 字节为内部枚举，后 24 字节是工厂地址；从工厂写入的虚表追到实际分支。布局类型、共享组方法和 UI agent 枚举用公开结构交叉核对，国服 VA 独立从上述 PE 取得。[布局类型](https://github.com/aers/FFXIVClientStructs/blob/47f28fcb932d909dea87a03537b1c892081b3d7e/FFXIVClientStructs/FFXIV/Client/LayoutEngine/ILayoutInstance.cs) · [共享组](https://github.com/aers/FFXIVClientStructs/blob/47f28fcb932d909dea87a03537b1c892081b3d7e/FFXIVClientStructs/FFXIV/Client/LayoutEngine/Group/SharedGroupLayoutInstance.cs) · [AgentId](https://github.com/aers/FFXIVClientStructs/blob/47f28fcb932d909dea87a03537b1c892081b3d7e/FFXIVClientStructs/FFXIV/Client/UI/Agent/AgentModule.cs) · [CharacterData](https://github.com/aers/FFXIVClientStructs/blob/47f28fcb932d909dea87a03537b1c892081b3d7e/FFXIVClientStructs/FFXIV/Client/Game/Character/CharacterData.cs)

布局事件的 Rust 入口为 `ActionPlayer::visit_layout_cues`，Web 入口为 `entityState(entity).layoutCommands`。宿主按 occurrence、绑定词和起止时间处理，倒拖时由当前父调用内的事件历史重建。实包 `af46bf2312b8da30` 在 actor 帧 100 顺序派发 C084、C083、C018，101–103 帧再各发一条 C018。测试在 99、100、102、103、100 帧检查 0、3、5、6、3 条，停止后清空。世界布局资产和共享组的运行状态仍由宿主提供。[时间线回归](../../../tests/timeline.rs) · [12 种原包载荷回归](../../../tests/tmb_command_layouts.rs)

## C178 转向、C117/C177 位移与 C031/C202 挂件

208 份 C178 均伴随 C011，207 份含 C010，183 份含 C012，117 份含 C117，7 份含 C177，4 份含 C198，均未伴随 C002 或 C043。208 个曲线引用都解析为单通道 TMFC，首末值均为 0 和 1，共 604 个 Hermite 键、99 个线性键。公开 C178 结构也标出时长与曲线号，目标与量纲可从国服消费端独立确认。[C178 结构](https://github.com/0ceal0t/Dalamud-VFXEditor/blob/49012104303caae373ac4b37b385a3affedca472/VFXEditor/Formats/TmbFormat/Entries/C178.cs)

C178 描述项位于 `1428cb800`，工厂 `1419283f0` 写入虚表 `142323068`。C117、C177、C178 共用槽 27 的 `141927a00`，将 TMFC 进度钳至 [0,1] 后派发各自槽 65。C178 经 `1419282f0 → 1408c0840 → 1418074e0` 更新宿主进度。最终 `141806eb0` 求 `起始角(+0x64) + 有符号角差(+0x6c) × 进度(+0x68)`，由 `140853270` 按 π 与 2π 归一化。宿主提供两角，TMB 仅有无量纲的进度。C178 未附带实际目标方位。

ActionTimeline 10887 的 `mon_sp/m0403/mon_sp048.tmb` 含命令 22（时长 15，曲线 25）。下图用 c0101 作为可辨认朝向的宿主，起始角 0、角差 1.5 rad，第 5、9、13 帧进度依次为 0、0.509736、1。相邻图片分别有 9,934、8,528 个像素变化，倒拖第 9 帧逐像素一致。另有跨 π 的角度断言。[时间线输入](../../../tests/fixtures/tmb/facing.json) · [GPU 回归](../../../tests/anim_tmb_parity.rs)

![C178 第 5、9、13 帧](facing.png)

C117 共 1,177 份、1,178 条记录；C177 共 103 份、103 条。每一条都能找到单通道 TMFC。C117 有两条曲线从 0 到 20，例如 `27221cf19f4f9c5c` 的命令 15，起始 10、时长 10、曲线 17。该曲线在局部第 10 帧达到 20。C177 的 100 条曲线从 0 到 1，两条止于 1.00279，一条归零。本次修复了预览将越界原值直接用作位移的问题。C177 的分支将钳位值写至宿主 +0x60，`141806e65` 用它缩放平面行程；起止坐标、距离、碰撞仍需宿主，预览按一个模型单位行程展示。

| 命令与实样 | 验证窗口与处理 | 画面 |
|---|---|---|
| C117 · m0049 | 曲线 10，第 2、12、22 帧前进。越界样本在第 10、10.25、11、20、10 帧验证钳位与倒拖。 | [C117](../tmb-visual-commands/C117.png) |
| C177 · 后跳 | 曲线 25，第 0、11、21 帧后退。 | [C177](../tmb-visual-commands/C177.png) |
| C202 · m0899 | 第 24、25、52 帧，用起止隐藏位分别切换 C/D 部件。 | [C202](../tmb-visual-commands/C202.png) |
| C031 · KillShot | 第 1 帧目标 0、动画 17，第 16 帧本地时间 0.5 秒。新增 Rust 宿主接口区分主武器或宠物、副手、两个召唤槽；同目标替换、并行目标与倒拖均确定性复原。挂件和 PAP 由宿主选择。 | [挂件接口与样本来源](../tmb-visual-commands/README.md) |

本次重新从原包提取并运行三组 384 × 384 RTX 图，三行依次为 C117、C177、C202，列顺序为上表所列时刻。相邻帧的像素变化数为 21,360 / 21,611、16,397 / 16,439、17,757 / 301。每组倒拖到首帧均逐字节复现。KillShot 另外通过四个宿主事件断言。[C031 目标枚举](https://github.com/0ceal0t/Dalamud-VFXEditor/blob/49012104303caae373ac4b37b385a3affedca472/VFXEditor/Formats/TmbFormat/Base/Enums.cs)

![C117、C177 与 C202 本次复验](movement.png)

## 三份原包 GPU 对照与多轨表情

NVIDIA GeForce RTX 4070 Ti SUPER，Vulkan，256 × 256 RGBA。以下均为本次渲染器实际读回。差异数按同帧两张原始 RGBA 中至少一个分量不同的像素计。测试绑定同一相机并分别比较窗口前、窗口中与退出后的状态。

**骨骼混合。** c0101 的基础 SKLB 和 `bt_common/resident/idle.pap` 包含 `cbnm_id0` 及增量受击动作 `cbna_add_dmg_f`。三行分别为第 2、5、8 帧，每行从左到右是基础、完整增量、两者的 50% 局部姿势混合。基础与完整增量各相差 9,685、9,725、9,693 个像素。九个状态均有固定右手握点世界矩阵平移参考值，逐分量容差 0.0001；每帧三种矩阵与画面均两两有差异。例如第 5 帧右手 Z 为 0.023842、0.093991、0.050966。[多帧数值断言](../../../tests/anim_tmb_parity.rs)

![三帧基础、加法与混合姿势](pose.png)

**子时间线。** Stone 父 C002 命令 11 展开 `battle/magic_cnj_end.tmb`，子 C012 按轨道 3、4 和命令 5、6 顺序激活，绝对帧窗 [2,32)。父 C010 命令 12 的身体片段 `cbbm_mgc_cnj_3b` 在 [1,46)。独立原包 `human_sp/c1801/human_sp001.tmb` 的 C009 命令 12 解析为 `cbbm_sp01`、60 帧。下图是第 1 帧、12 帧仅身体、12 帧身体与两个子特效、32 帧。两张第 12 帧有 63,610 个不同像素，两个窗口外的画面与各自仅身体控制逐字节相同。重播固定整个场景的共享粒子 RNG 后验证同帧一致。[导入输入](../../../tests/fixtures/tmb/stone.json)

![Stone 第一帧、十二帧身体、十二帧身体加双手特效、三十二帧](stone.png)

**武器与情感道具。** 上排为 `normal/decifer_start.tmb` 的 C198 和 w1916，第 9、10、34 帧。下排为 `rol_common/rol025.tmb` 的 C043 类型 8 和 w0694，第 0、1、86 帧。对照的打开/关闭状态分别差 420、11,091 个像素。两例在结束前一帧仍可见，关闭后逐像素恢复，倒拖到打开帧亦完全一致。本次固定右手骨并显式启用原包条件轨，验证的是道具窗口；其他 C043 类型及原生挂点选择仍需核对。

![C198 与 C043 的窗口前、首帧和退出帧](props.png)

**表情与口型。** 5748 `event/event_bt_lipstick_ryne` 的 c0101/f0002 有 smile [0,160)、blush [140,550)、短口型 [151,161)。表情线号 17、口型线号 19，原包导入的常规中性过渡帧数分别为 5 和 3。图按第 151、152、155、158、160、161 帧排列，三行依次为仅两条表情、三轨合成和 RGB 绝对差放大八倍。对应差异为 0、393、692、701、394、0 个像素。交换输入数组次序后六帧完全相同，倒拖第 152 帧亦相同。特殊组的控制器优先级与退出曲线仍欠客户端逐帧参照。[三轨清单](../../../tests/fixtures/face/lipstick.json) · [其他三种原包表情的骨矩阵对照](../facial-overlap/README.md)

![5748 表情、表情加口型以及差分](facial.png)

## 能力树与集成说明

| 条目 | 本次状态与实证 |
|---|---|
| anim.pose_blend | supported / visual-verified。九组蒙皮与世界握点对照。 |
| anim.tmb_anim_sub | supported / visual-verified。Stone 原包递归导入顺序、窗口、身体与子特效对照。 |
| anim.tmb_prop_weapon | partial / visual-verified。原包实证覆盖 C198 与 C043 类型 8，将其余武器状态列为缺口。 |
| anim.tmb_move_weapon_parts | partial / visual-verified。修正曲线钳位，明确 C031 宿主目标；实际位移距离仍需标定。 |
| anim.facial_overlap | partial / visual-verified。新增三轨交接、退出期和倒拖对照。 |
| anim.tmb_unknown_cmds | partial / assembly-verified。12 种紧凑记录可结构化解析，C178 另有 GPU 实证；布局世界、扩展 C056、C021 和 C215 的剩余边界见上表。 |

建议集成时更新 `data.tmb` 的统计口径，分别说明独立 TMLB 总数、含 TMTR 的资源数、渲染器的 12 种紧凑命令解码及扩展封套。建议 `assembly.props` 将已验证的 C043 类型 8 / C198 窗口与其他武器状态和挂点选择分开列出。

## 新增回归与门禁结果

联合回归 `named_character_point_reads_the_posed_bone_without_its_element_offset` 将原包 C178 曲线的朝向作为宿主世界变换，驱动控制骨架上 BPID=0 的命名 Point。依次采样第 5、9、13、9 帧，绘制用 Quad 的中心与变换后的骨骼挂点逐帧相符，位置误差小于 0.0001 个模型单位。

| 测试入口 | 新增测试函数 |
|---|---|
| 原包字段 | `retail_rare_payloads_decode_typed_fields_and_reject_truncation` |
| 时间线与动作导入 | `retail_layout_cues_follow_actor_time_and_rewind`、`retail_facing_curve_interpolates_host_heading_and_rewinds`、`retail_c117_clamps_progress_before_applying_host_travel`、`c031_replacement_resolves_each_host_attachment_independently`、`retail_import_matches_timeline_frame_fixtures` |
| RTX / Vulkan | `retail_idle_additive_and_body_blend_frames`、`retail_stone_child_commands_and_clip_clock`、`retail_prop_windows_hide_and_restore_meshes`、`retail_lipstick_line_priority_and_release_frames`、`retail_facing_progress_turns_host_actor` |

原生 workspace/all-targets 与 wasm32/lib 的锁定依赖检查通过。workspace 测试 1,856 通过、131 项按项目配置忽略；GPU feature 测试 697 通过、111 项按配置忽略，其中本轨五个 GPU 测试均执行。独立动作导入工具 3 项通过。WGSL 12 个模块，0 错误、0 警告。能力树重建一致性检查通过，Python 9 项、Node 7 项通过。动画目录共 14 项，7 个绿色条目中 6 项有视觉实证、1 项有装配实证；灰项和仅运行时绿色项均为 0。

## 复验

```bash
python3 docs/verification/anim-tmb-parity/census.py /home/azurice/LinuxGames/ffxiv/game/sqpack > /tmp/tmb-census.json
cmp /tmp/tmb-census.json docs/verification/anim-tmb-parity/census.json
nix develop --command bash -lc '
  set -euo pipefail
  unset NIX_LDFLAGS NIX_CFLAGS_LINK NIX_CFLAGS_COMPILE
  export CARGO_TARGET_DIR=/home/azurice/Files/orca/cargo-targets/wave5-anim-tmb-parity
  export TMPDIR=/home/azurice/Files/orca/tmp CARGO_PROFILE_DEV_DEBUG=0
  export XIV_ALLOW_GPU_TESTS=1 XIV_GAME_DIR=/home/azurice/LinuxGames/ffxiv/game
  export TMB_CAPTURE_DIR=$(mktemp -d)
  cargo check --locked --workspace --all-targets
  cargo check --locked --target wasm32-unknown-unknown --lib
  cargo test --locked --workspace
  cargo test --locked --features gpu-tests
  cargo test --locked --manifest-path tools/action/Cargo.toml
  node scripts/check-webgpu-wgsl.mjs --deny-warnings
  echo "RTX readbacks in $TMB_CAPTURE_DIR"
'
python3 tools/capabilities/build.py --check
python3 -m unittest discover -s tools/capabilities -p 'test_*.py'
node --test tools/capabilities/test_tree.mjs
```
