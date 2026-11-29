# IceXIV 预览：挂载证据矩阵

- **原始数据**：C198 记录给出时间、模型及两个选择字节，不含骨名。`chara/xls/weapontype/attach.wtd` 能把模型号联系到三字符键，`chara/xls/attachoffset/c0101.atch` 按键和状态给出骨、缩放、平移和旋转。`/navigate` 的地图、罗盘是反对“槽等于手”的一对直接数据对照。MDL 权重、MDL ElementId、EID、坐骑骨架和家具实例各有独立的引用字段。
- **选骨证据**：`slot == 1 ? n_buki_l : n_buki_r` 被原始数据反驳。**35 条 slot 0 中，仅 21 条的 c0101 状态 0 行写右手。** DB 按 WTD 类型、实际角色 ATCH 和状态导出骨及完整矩阵。显式状态来自命令；`Default` 采用预览的出鞘状态，标为 `previewDrawn`。
- **实物对照与推测**：已有角色导出中弓和箭袋的父骨、缩放和平移与 c0801 ATCH 记录吻合。并无相同性质的抱书、罗盘或四人车乘客帧；默认状态选择、乘客座次及双角色动作同步策略不能提升为客户端实测。

## 证据口径

`原` = 直接读取本机 Win32 SqPack（`ffxivgame.ver = 2026.11.03.0000.0000`）或校验 SHA-256 的原始资源对象；`表` = 表行，列名借助 [xivapi/ffxiv-datamining](https://github.com/xivapi/ffxiv-datamining/tree/a9f3a282a0e6070fdc0469b6d4e3e7ea17e16edf/csv/en) 的同名 CSV；`样` = 本地已有第三方工具导出的快照，非本次采帧；`实现` = 源码可验证的行为；`推` = 跨资源解释。高/中分别表示有直接可复核记录/解释有交叉支持但仍需补证。除特别注明，不声称观察过客户端运行。源码路径相对 renderer 工作树（基线 `9c68dbc`）；`DB` 为 `../icexiv-db`（`6bc4cf6`），`Data` 为 `../icexiv-data`（`2cfeebe`）。工作树的预览代码可能与提交快照不同。

## 武器、穿戴与局部骨架

| 关系 | 可复核的输入、结果 | 可下的结论与边界 |
|---|---|---|
| 武器选型 → 角色骨 | `attach.wtd` 头 `<HH> = (1,295)`，接 295 条按首字段递增的 `<I4s>`；例如 `101:dls\0` → `sld`，`201:dws\0` → `swd`。c0101 ATCH 有 143 键 × 6 状态。`swd[0]` → `n_buki_r`，`swd[1]` → `j_buki_kosi_l`，scale .9，T=(-.16,0,.012)；`sld[0]` → `n_buki_tate_l`，`sld[1]` → `j_buki_sebo_l`，scale .9，T=(.2,0,.01)。`2bk[0]` 即便在 `n_buki_r` 仍有 Z=.003。 | 原/高。三字符资源键与骨名不同。状态 0/1 解释为出鞘/收起有独立源码和弓样本支持（中）；不同宿主、状态不能共用一个握持矩阵。 |
| 主手、盾、副装备、ModelSub | `Item.csv`：1602 剑 `(ModelMain=4295426249, ModelSub=0, EquipSlotCategory=1)`；2226 盾 `(4295491685,0,2)`；1684 拳套 `(4295164205,4295164255,13)`；7952 双刀 `(30066935561,30066935561,13)`。打包武器的低三段 u16 是模型、body、variant。 | 表/高；盾本身可用该物品的 **Main** 表示，Sub 可等于 Main；资源 ID 不等于场景实例 ID，更不等于左手。`DB/scripts/pipeline/model_library.py::try_on` 用 `100 <= w < 200` 选盾骨；`effects/src/offhand.rs` 的独立副手固定 `n_buki_l`。实现/高，两者不是同一个规则。 |
| 已有背负弓、箭袋 | `../model/Character-阿芙尔-2026-11-13-19-55-46/*_blob.json`：两项 `Attaches[].Attach` 都是 `ExecuteType=4, AttachmentCount=1, PartialSkeletonIdx=0, BoneIdx=32`；查父 `Skeleton.PartialSkeletons[0].HkSkeleton.BoneNames[32]` 得 `j_buki_sebo_r`。w0635/b0001 的 T=(.165,.1,.065), S=.75；w0698/b0130 的 T=(0,0,.005), S=.85。`c0801.atch` 的 `2bw[1]`、`qvr[0/1]` 分别写同骨同 T/S。`2bw[0]` 写 **左手**，scale .85。 | 样+原/高：同一人物的两个非单位偏移，与“一主一副各一只手”不同。w0635 在 WTD 键 601 起的区间；698 是精确键。样本支持区间取键，不足以证明所有间隙或所有状态机。快照存四元数，ATCH 存三角度，不作逐位旋转相等断言。 |
| 模型到角色的刚性跟随 | `effects/src/pose.rs::gripped_locals` 在武器各根的局部 TRS 前左乘 `hand_world × grip`，不是给每个武器骨单独叠一次；`effects/src/prop.rs` 用该姿态更新调色板和常驻点。 | 实现/高。武器自身可以有骨架。单位 grip 是输入缺省，不是资源验证；无骨架/无调色板的 prop 路径会提前返回。 |
| 装备蒙皮 | `effects/src/actor.rs::bind_partial_rigs` 通过 MDL 各 mesh 的 blend indices → 该 mesh 的 bone table，按非零权重选关节。`actor/partial.rs` 用当前姿态与逆绑定矩阵求差量。 | 实现/高。装备槽选资源，顶点可受多骨影响；不能给整件上衣指定一根“胸部挂点”。骨名出现在调色板甚至不保证有非零权重。 |
| 头身装备、头发、脸的局部骨架 | `chara/xls/charadb/{extra_met,extra_top,hairSkeletonTemplate,faceSkeletonTemplate}.est` 分别 7171、590、2286、391 项；u32 数量，随后 `(race<<16)\|set` 键数组、u16 模板号数组。c0101 发型 1→模板 3，脸 3→模板 8。上述 c0801 快照列出 base/b0001、face/f0002、hair/h0104、met/m6034、top/t6238 五套 `HandlePath`。 | 原+样/高。`effects/src/actor/{est,partial}.rs` 按部件取模板，以 SKLB 路径和关节下标隔离同名骨；向基骨架找同名同分支祖先，或验证连接索引和 bind 姿态；缺 EST 时的路径推断只是实现。局部 PAP 的关节绑定与手持物的刚性握持是两种关系。 |

## 动作道具：C198 究竟记录什么

**覆盖（原+清单/高）**：`DB/sources/action-library.json.items` 的 159 项与 `game-assets/models/actions/*.json` 的 159 份对应。127 份零道具、24 份一条、8 份两条，共 32 份、40 次。按 `(逻辑路径, SHA-256)` 去重的全部 174 个 PAP 中有 35 个含 C198，共 40 条；按 `entry`、`phases[].key`、各 clips/effects/props/sounds 的 chain 可见路径去重，从安装包逐个读到 226 个独立 TMB，均无 C198。不能只扫 `.tmb` 文件后缀。分母是这些清单的资源，不是所有 Emote、职业动作、种族变体或未纳入清单的阶段。

C198 的 8 字节标签/长度头后有 32 字节小端 payload：`+0 u16 command, +2 i16 start, +4 i32 duration`；`+8,+12,+16` 三个 i32；`+20,+21` 各一字节；`+22` 两字节；`+24,+26` 分别是 model/body，`+28` 四字节 variant。在这 40 条里 `+8..19` 与 `+22..23` 均为零。`effects/tools/import_action.rs::walk_timeline` 仅读 `+20`，variant 仅取低 16 位。[VFXEditor `4901210`](https://github.com/0ceal0t/Dalamud-VFXEditor/tree/49012104303caae373ac4b37b385a3affedca472/VFXEditor/Formats) 的 `TmbFormat/Entries/C198.cs` 命名为 **SummonId / ATCH State**；`TmbFormat/Base/Enums.cs` 命名 `0=Default, 1=Drawn_State0, …, 4=SwitchHand_State3`。字节布局为原/高；枚举名为社区解释/中，不是游戏运行日志。

| 原始 (+20,+21) | 条数 | 对应 c0101 ATCH 骨的分布（条件投影） |
|---|---:|---|
| (0,0) | 35 | 对照状态 0：`n_buki_r` 21、`n_buki_l` 6、`j_sebo_a` 6、`j_sebo_c` 1、`n_throw` 1。 |
| (1,0) | 2 | 对照状态 0：`n_buki_l` 1、`n_buki_r` 1。 |
| (1,4) | 3 | 对照状态 3：同一键 `nmf` 的 `n_buki_l` 3 次。没有 `(2,…)` 或更高 SummonId 的样本。 |

这次投影中 39 次模型号精确命中 WTD，只有 41464 的 w1927 用相邻下界 1926 (`fcb`) 推断；去掉它，仍有 13 个 slot 0 的精确键在状态 0 给出非右手骨。**不能把 Default 和强制状态 0 画等号**：这里是可复算的表行比较，不是对 40 帧实机选骨的统计。即使把具体动作默认状态留作未知，两个字节作为单一左右手枚举的解释也没有数据依据。

| 物品 / 动作 | PAP 内证据（时间均为原始单位，区间写为起点+时长） | 解释与限制 |
|---|---|---|
| 50328 `/carrybook` 抱书 | 本机 `Emote[317]` 前两个 ActionTimeline 为 8148、8147，对应 `emote_sp/sp67_loop`、`sp67_start`。loop 的 track 5、command 9：`0+270, (0,0), w9032/b0033/v1`；同包有 `cbem_sp67_2lp` 和书 MDL。WTD 精确键 `9032:gdh`；c0101 `gdh[0]` 右手，单位变换。 | 原/高；该行支持右手候选。抱在胸前的视觉姿势不证明书挂在胸骨或左手；实际要与手臂 PAP、模型原点和同帧角色快照对齐。勿与 40363 `/reference` 混淆：`sp26` 的 w1923 是 `syl[0]` **左手**，也是 `(0,0)`。 |
| 52290 `/navigate` | `sp75.pap`：track 10/cmd 24 地图 `0+443, (0,0), w1969/b1/v1`；track 9/cmd 23 罗盘 `173+220, (1,0), w1970/b1/v1`。WTD 精确键 `map`、`cmp`；状态 0 给出 **左、右**。 | 原+实现/高。WebGPU 在第 6 秒同时检查两个实例的骨及偏移。没有同帧快照可断言客户端此时必用状态 0。 |
| 31398 `/wasshoi`；50330–50332 三色应援 | `sp24_loop` 两条均 `0+85`：w1975 `(1,0):nf2[0]` 左，w1972 `(0,0):nmf[0]` 右。`sp78/79/80_loop` 各 `0+120`：同一 w1980/b1，依次 v1/2/3；每色各 `(0,0)` 和 `(1,4)`。 | 原/高。后者是**同 MDL 两个实例、不同状态字节**。按路径去重会丢一只；只按 slot 算左右可能碰巧同表行但丢失原因。 |
| 23363；39496；36921 | `sp13` 的 w1965 `(0,0),20+310` → `ulw[0]` 为 `j_sebo_c`，scale 1.1，T=(.05,-.21,0)，R≈(-1.885,-1.571,0)；`sp43` w1920 → `atr[0]` 为 `n_throw`；`sp39` w9088 → `tcs[0]` 为 `j_sebo_a`。 | 原/高。非手骨、非单位偏移都有具体数据来源；这些不是遍历骨名得到的候选。 |

**时序边界（实现/高）**：`chain` 保留 actor/track 的开始、父命令、子命令、conditions、ability delay。`web/icexiv-viewport.js` 的道具路径累加 actor/track/command 起点，用最后一个非零 duration，按 `preview.units_per_second`（这些样本通常 30）投影可见性，传单位 grip；`effects/src/timeline.rs` 的动作窗口另有父窗口裁剪与 ability delay 限制。循环阶段重入、条件、暂停和出生/销毁不是由 C198 单条 start 决定。41459 的同模型在 start、loop 各有一次，不能合并成连续 1 条。C198 不给手指 IK、双手约束或书相对身体的世界坐标。

## 骑手、鸟甲及非人形

**座位解算**：座号的空间证据在宿主 `skeleton/base/b0001/eid_*.eid`，不是骨名列表。四座 m0457 的 79/89/90/91 均以 `n_mount` 为父，局部平移依次为 `(0,0,0)`、`(-.9,0,0)`、`(0,0,-1.1)`、`(-.9,0,-1.1)`；双人陆行鸟的 89 指向 `n_mount_second`。八座 m0685 另取 99–102。其待机 `n_mount` 动画基轴长度约 `.01`；座位使用方向与平移，保留坐骑整体尺度而不继承该局部缩放。四人与八人同屏 WebGPU 均可复验。角色姿势、座位表与玩家客户端同帧采集仍是不同证据。

**动作资源路由**：PLT 头 `<4H2I>` 给出路径数、族组数、重定向块数、版本及两张字符串表的偏移。每个族组有 40 个 u32 掩码，每位覆盖连续四个包；按位计数定位 32 B 块，再按包序取 `<4H>`：源模型、类型、动画目录号、样式字符串偏移。c0301 的雷迦利亚驾驶包来自 c0301，第二座来自 c0101，不能逐种族统一替换路径。DB 对 356 种坐骑 × 已声明座 × 18 种体型逐项读取源 PAP 并验证记录。

本机 EXD 对照：Mount 行固定区 `+28 ModelChara, +74 MountCustomize, +81 ExtraSeats`；ModelChara `+12 Model, +16 Type, +17 Base, +18 Variant`（十进制偏移，EXD 多字节整数大端）。下表骨名从 `Data/examples/validate_skeleton.rs` **解码 SKLB 的 hkaSkeleton**，T 是局部参考姿态前三个 float，不是座位的世界位置。

| Mount 行 | ModelChara → 宿主；额外座位 / Customize | 可复核骑手候选及结论 |
|---|---|---|
| 1 军用陆行鸟；34 双人陆行鸟 | 都为 1 → Type 2,d0001/1/1；分别 `0/1`、`1/10` | d0001 骨 84 `n_mount`、85 `n_mount_second`，父均 `j_sebo_a`，T≈(.085,-.250,0)、(-.2571,-.214,0)。**同一骨架不同准乘数**。表+原/高；司机/乘客具体绑定中，不能由存在第二根骨推出开放乘坐。 |
| 151 雷迦利亚 | 2135 → Type 3,m0457/1/1；`3/57` | 4 座，骨 103 `n_mount` 的父骨为 `n_body_frame`，T≈(0,.3885,-.45)。EID 的四个局部帧区分座次；不能生成 `n_mount_2/3/4`。 |
| 420 传承之翼 | 4789 → Type 3,m0997/1/1；`0/179` | 骨 55 `n_mount`，父 `n_hara`，T≈(0,0,0)。原/高。与车、陆行鸟的父骨和局部位置不同；不能复制某种人形坐姿作为通则。 |
| 动作与座位偏移 | `ActionTimeline[165/166/167]` 对应 `mount/mount_start,idle,run`（完整后两键为 `mount/mount_idle, mount/mount_run`）；本机三个 TMB 含 `cbnm_mt_start, cbnm_mt_id0, cbnm_mt_02f_lp0`。`MountCustomize` 有各体型 Scale/CameraHeight；Mount 另有 rider tilt、MountAction。 | 表+原/高。这些分别是动画入口、缩放/相机、倾斜和动作选择线索，均不是每座的 XYZ。两套 PAP 的变速、落地过渡、相位和乘客选择未验证；不能用“同时间播放第一条 clip”代替。 |
| 鸟甲 | 本机 `BuddyEquip[1]` 的 `ModelTop,ModelBody,ModelLegs`（固定区 +20,+24,+28）=65538,65541,65538 → set 2/5/2，variant 均 1；`DB/scripts/pipeline/model_library.py` 投到 d0001 部件 `met/top/sho`，`effects/examples/export_chocobo.rs` 宿主请求 Demihuman 1/1/1。 | 原+实现/高。鸟甲是鸟模型的穿戴部件，骑手是另一个角色；不能把鸟甲套在 `n_mount`。monster body 与 demihuman equipment 的 MDL/IMC/EID 路径也不同（`effects/src/item_vfx.rs`）。 |

独立对照：[FFXIVClientStructs `a318c0b`](https://github.com/aers/FFXIVClientStructs/tree/a318c0b058f99585f2a4a559dfb7ef7e01bacb92/FFXIVClientStructs/FFXIV/Client) 的 `Graphics/Scene/Attach.cs` 描述 type 3（mounted player）、type 4（weapon），含 `TargetSkeleton`、`BoneIndexMask`、`ChildTransform`；`Game/Character/MountContainer.cs` 有 `MountObject, MountId` 和 7 项 mounted entity ID。社区结构/中；既没有座位偏移表，也没有采到本机座次。验证时至少需固定 Mount 行、种族/体型和座号，分别读取司机/每个乘客同帧的父 partial、bone、child TRS 与双方 animation record、相位；对照站立、行走、飞行的多个采样点。优先以 1/34 控制宿主骨架，再测 151 四座。

## AVFX 与家具：同样有变换，引用的对象不同

| 关系 | 证据与坐标 | 时序、置信边界 |
|---|---|---|
| 武器常驻 | IMC subset/part 的 VfxId → 武器 body 的 `vfx/eff/vw….avfx`。MDL ElementId 每条 32 B：id、父骨名字在 MDL 字符串表的偏移、T3/R3。实读 `w5004/b0008` 的 id 3/4/5 都指 `n_hara`，id 5 的 T≈(-.0873,.8485,0)。 | 原/高。`effects/vendor/icexiv-data-avfx/src/formats/{mdl/metadata.rs,avfx/parser.rs}`、`effects/src/offhand.rs`：给 Binder 的是所属实例的当前父骨帧 × 点局部矩阵，不是顶点 skin 矩阵。每个常驻 Document 有自己的年龄、scheduler/trigger；不能把 id 5 或开始时刻跨实例共用。实现/高。 |
| 角色装备常驻（完整连接样本） | e0806 subset 1/part 1 的 IMC VfxId=2 → `chara/equipment/e0806/vfx/eff/ve0002.avfx`：Start、bind point 0、target point 3、BPID 28。`c0101e0806_top.mdl` 的 ElementId 数 **0**；`eid_c0101b0001.eid` 有 50 条，28 的父骨 `j_sebo_c`，T≈(0,.124109,0)，R≈(-1.868904,-1.570796,0)。 | 原/高。EID 有 16 B 头，64 B 记录（32 B 父名、u32 id、T3、R3、4 B 尾）；BPID 是查找键，不是骨索引。`effects/src/{eid,item_vfx,actor}.rs`：着装可传实际 actor EID，其他类别用主人 EID，启用 MDL 点的路径补不重复的 id。去重优先级属实现；不从缺点补造真实骨。 |
| 动作 AVFX | `effects/tools/import_action.rs` 解 C012 两个 `(origin,kind,id)`、position/rotation/scale、颜色、flags、命令链。16041 的 `sp03.pap` 命令 16，start 12、duration 30、带条件；命中 `siva_emt0f.avfx`，两端 `(1,0,-1),(2,0,-1)`，TRS 单位。施术者人物/主武器/副武器、目标分别解析；`effects/examples/stone-preview.json` 特意给两只武器各自的 id 5 以及目标原点。 | 清单+实现/高。后例是**人工宿主坐标**。目标选择器、Binder BPID、人物 EID、方向查询、AVFX 内部发射/尾部是不同层。资源不提供一次施放时对方的世界姿态；同 AVFX 也可多次发射。 |
| C012 坐标与时序证据 | `effects/tools/c012-evidence.md` 的本机同 SHA 可执行文件静态记录：命令包列向量 TRS 为 `T·Rz·Ry·Rx·S`；选择器另传。`effects/tools/tmtr-evidence.md`、`effects/src/timeline.rs` 记录条件和父/子窗口；`docs/action.md` 区分命令结束、外部触发与 Document 尾部。 | 同构建静态/高（命令矩阵），全局最终摆放未知。不能泛化为所有 Binder 都再乘一次 caster world；跟随/缓存/方向失败取决于 Binder 和宿主输入。C198 与 C012 也不是所有动作视觉命令：抱书 PAP 同时含 C173，VFXEditor 称 Async VFX，不能从 `bundle.effects` 推出文件只有 C012。 |
| 家具共享组 | 实读 14008 `bgcommon/hou/indoor/general/0220/asset/fun_b0_m0220.sgb`：layer 65537 的实例 1/type 1 指 general/0143 的 MDL；实例 7/type 6 指 `bgcommon/hou/outdoor/hana/0000/asset/han_f0_m0000.sgb`，T=(0,.2,0)，R=0，S=1。 | 原/高。父实例的局部帧用于放置子场景；没有角色骨、皮肤权重、EID 或左右手。`Data/src/sgb.rs` 保留同路径的多个实例及 TRS，不执行状态/动画；`DB/scripts/pipeline/model_audit.py::scene` 为资源清单按路径 visited 去重，不能逆推出实例树。实例类型 4 的 VFX 也不能直接当成物品 IMC 常驻。 |

## 复核方法

在 renderer 根目录使用已有 `Data` 可执行文件。以下仅向管道输出，不生成资源包：

```sh
game="$HOME/Games/ffxiv/game"
read_game() { ../icexiv-data/target/debug/icexiv-data --game-dir "$game" extract "$1" -o /dev/stdout --force; }
validate=../icexiv-data/target/debug/examples
read_game chara/monster/m0457/skeleton/base/b0001/skl_m0457b0001.sklb | "$validate/validate_skeleton" /dev/stdin
read_game chara/equipment/e0806/vfx/eff/ve0002.avfx | "$validate/validate_binder" /dev/stdin
"$validate/validate_imc" "$game/sqpack" chara/equipment/e0806/e0806.imc
read_game bgcommon/hou/indoor/general/0220/asset/fun_b0_m0220.sgb | "$validate/validate_sgb" /dev/stdin
```

C198 统计探针（Python 3；按记录长度读取，不搜索字节串；独立 TMB 集合按上文并集定义）：

```python
from pathlib import Path
from collections import Counter
import hashlib, json, os, struct, subprocess
db = Path("../icexiv-db")
models = db/"game-assets/models"
index = json.loads((db/"sources/action-library.json").read_text())["items"]
seen, tmb, counts, slots = set(), set(), Counter(), Counter()
def u(b, i): return struct.unpack_from("<I", b, i)[0]
def game(p):
    return subprocess.check_output(["../icexiv-data/target/debug/icexiv-data",
        "--game-dir", os.path.expanduser("~/Games/ffxiv/game"), "extract", p,
        "-o", "/dev/stdout", "--force"])
def entries(b):
    pos = 0
    while pos < len(b):
        assert b[pos:pos+4] == b"TMLB"
        end, at = pos + u(b,pos+4), pos+12
        assert at <= end <= len(b)
        for _ in range(u(b,pos+8)):
            size = u(b,at+4)
            assert size >= 8 and at+size <= end
            yield b[at:at+4], b[at+8:at+size]
            at += size
        pos = (end+3) & ~3
for item, path in index.items():
    b = json.loads((db/"game-assets"/path).read_text())["bundle"]
    counts[len(b["props"])] += 1
    tmb.add(b["entry"])
    tmb.update("chara/action/"+r["key"]+".tmb" for r in b["phases"])
    tmb.update(c["tmb"] for k in ("clips","effects","props","sounds") for r in b[k]
               for c in r["chain"] if c["tmb"].endswith(".tmb"))
    for p,h in b["files"].items():
        if not p.endswith(".pap") or (p,h) in seen: continue
        seen.add((p,h))
        raw = (models/"objects/sha256"/h[:2]/h[2:]).read_bytes()
        assert hashlib.sha256(raw).hexdigest() == h
        for tag, payload in entries(raw[u(raw,22):]):
            if tag == b"C198":
                assert len(payload) == 32
                slots[tuple(payload[20:22])] += 1
                print(item, p, struct.unpack("<HhiiiiBBHHHi",payload))
print(counts, len(seen), slots, len(tmb),
      sum(tag == b"C198" for p in tmb for tag,_ in entries(game(p))))
```

复核 WTD/ATCH 连接：`attach.wtd` SHA-256 `08ca82e15ac560bd8f5194b5177387aaff6cecce944ae8c7a8d0a7031716c960`；`c0101.atch` `e0e31055a2c22dd59ea64e6b41585f2264ba1855bdaf401dcc8fcb28f49afa3d`。ATCH 头 `<HH>` 为 N、S，随后 N 个四字节键（去尾 NUL，再反转）和 32 B 位图。第 i 键、第 j 状态从 `36 + 4*N + 32*(i*S+j)` 读 `<I7f>`：绝对骨名偏移、scale、Txyz、Rxyz。与 VFXEditor `AtchFormat/{AtchFile,Entry/AtchEntryState}.cs` 对读。`attachOffsetExist.waoe` 本机 252 B；其存在清单供工具筛 NPC，不能提供某道具的骨或某座骑手的坐标。本机构建 `exd/root.exl` 没有名含 `attach` 的 sheet；**AttachOffset 是已读到的资源目录**，不应据此设计一张虚构的 Excel 表。另有 `weapontype/{motion,se}.wtd`，用途不能与 attach.wtd 互换。

**判定原则**：预览需要分别保留物品/动作选中的资源、挂载实例、宿主、选择器、解析的骨或元素、局部变换和生效窗口。WTD/ATCH 的实际选行若需升级为客户端结论，可对照同构建的 `/navigate` 在 173 前后及 393 后的角色导出，记录子 MDL、父骨和 `OffsetTransform`；抱书取 loop 中段，并与 `/reference` 对照。若无这种证据，保留原字节、候选行和未知状态，比一律回填右手更可靠。
