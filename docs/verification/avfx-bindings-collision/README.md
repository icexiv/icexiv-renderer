# AVFX 绑定、碰撞与算子验证

国服 Win32 `2026.11.25.0000.0000` 共检出 **57,743 份 AVFX**。相对基线 `35f1df3531493cc1ccea9d2ef8d459610ae97a10`，同一固定动作宿主在首个输入回退的文件数为 **503 → 503（0.871%）**。实质变化出现在出生子步碰撞、常驻角色与固定 MDL 挂点、外部目标替换，以及 Camera 读取随机距离时的连接模式处理。4 个已支持项现有 2 个客户端数值对照和 2 个 GPU 视觉对照。

## 扫描口径与回退计数

扫描逐个解压主索引指向的 AVFX，按物理资源统计文档，同一文档中不同 Binder、Particle 和 Effector 分开统计定义。每份原包分别运行基线和本次版本的 `audit_avfx --admission-only`，构造后明确执行一次 `advance(0)`。宿主提供确定性 RNG、相机、一个外部目标、数值 ElementId、伤害圈及空碰撞世界。分类按文件是否含相应定义，组间允许重叠。回退按**整份文档首先报出的原因**记账。[扫描字段与定位](survey.json) · [逐组回退及原因](audit.json)

| 文档集合 | 文件 | 基线回退 | 当前回退 | 当前回退率 |
|---|---:|---:|---:|---:|
| 全包 | 57,743 | 503 | 503 | 0.871% |
| Coll 0、1、2 | 88 | 0 | 0 | 0% |
| ModelSkin，FrsT 低两位为 3 | 2 | 2 | 2 | 100%（该宿主缺少表面） |
| Point | 44,276 | 424 | 424 | 0.958% |
| Camera | 4,165 | 12 | 12 | 0.288% |
| Linear | 2,269 | 12 | 12 | 0.529% |
| LinearAdjust | 167 | 0 | 0 | 0% |
| 含启用的 PrLk 条目 | 54 | 0 | 0 | 0% |
| Polygon / Parameter | 10 / 31 | 0 / 0 | 0 / 0 | 0% |
| DirectionalLight | 533 | 7 | 7 | 1.313% |
| Quake 类型 6 / 9 | 2,493 / 1,151 | 22 / 3 | 22 / 3 | 0.882% / 0.261% |

503 份的首个原因逐文件一致。351 份需要 ModelSkin 表面，115 份需要 Dissolve 表面，24 份需要 Smpl 发射顶点，13 份需要 Smpl 法线。另取 23 份覆盖扫描字段组合的文件，针对两版各执行 0 至 30 帧；各有 21 份完成、2 份遇到缺失的 Aura 表面。两版均产生 20,756 个 Quad 包和 3,287 个 Mesh 包，非有限数值包为 0。23 份的解析警告总数 259 → 208，其中笼统的 Binder 运动及 Camera 距离警告 46 → 0。其余减少的 5 条来自光照和震动的数据采样诊断。

## 核心缺口

| 能力 | 实现与核对 | 目录结果 |
|---|---|---|
| Collision | 非空出生更新共用普通数值更新的轨迹计算，每个子步记录命中点，并立即执行销毁、吸附或反射。控制组在 `z=0.075` 命中，第二条射线从该点反向出发，第三条从第二条终点继续，重置后三条射线逐值一致。原包 6 份在家具 26 的 PCB 上分别产生 0、26、1、1、0、1 条射线，命中 0、26、1、1、0、0 次。对同一原包 Quad 的受控反射为 20 条射线、19 次命中。原包已启用碰撞且 `StFr>0 && bStN` 的组合为 0。 | partial / runtime-only，场景须提供碰撞几何 |
| ModelSkin | 两份原包都是 `FrsT=3, RBDT=10`，散列为 `43c35456e7dff5b5` 和 `43c35456d637ef28`。既有实现将菲涅耳方向经局部和朝向基变换后归一化，退化轴已有数值断言。补充角色表面后两份均在第 1 帧显示，带表面宿主实测 0/2 回退。目录中「原包特殊基回退」已纠正；未识别的 RBDT 仍保留诊断。 | partial / visual-verified，依赖兼容表面 |
| Point | 常驻 Character 对 BPID 低字节为 0 的非空骨名使用宿主命名矩阵。角色默认用 rest pose，随后读取当前骨骼姿态；同编号 ElementId 的局部偏移不会叠加到骨骼。无父骨且有固定 MDL 挂点时保留完整仿射矩阵，进入已有的双层工厂和客户端弹簧读取。原包 `24d6749324c42704` 的 ElementId 30 / 两键 SpS 在 Timeline 与 Item 同时绑定时通过。原包有效非空骨名与 BPID=0 的 Point 为 0，按名路径使用控制骨架。 | partial / visual-verified，常驻施术者按名已接通，外部目标仍只提供数值挂点 |
| Camera | 共 4,420 个定义，1,292 个显式端点均用 `ACT/ACTR=0/0`，3,128 个无端点。距离主曲线有 0 至 4 键。随机距离有 5 个定义，1 个 RanT=0、4 个 RanT=2，均为单键。Common 构造保留端点 XYZ 随机初始化；距离采用独立标量读取。两份真实随机距离及其控制变体比较了非标准值 10–15、多键 Always、重复年龄和最终 RNG。 | partial / runtime-only → assembly-verified，依赖实时视图与部分 bAGS 查询输入 |
| Linear / LinearAdjust | Linear 的 Data 为空 267、仅 COF 3,030、仅 COFR 2；LinearAdjust 分别为空 8、仅 COF 176。零因子和随机因子均有回归。分别读取 5 个原包 Binder，将施术者置于 x=2，目标在 x=4、8、13、19 移动。CoUF=-1 随目标更新，CoUF=0 固定在 x=4。常驻宿主可在同一时间戳替换目标并触发一次 Prepare。原包 LinearAdjust在 RTX 上驱动明确可辨的轨迹。 | 两条均 partial / runtime-only → assembly-verified，宿主提供目标序号与实时姿态 |
| PrLk | 重新扫描 54 份有启用链接的原包，同时启用 CrTm=2 的条目为 0。已运行原包立即与延迟子发射器测试。结束工厂的分配顺序与挂在已结束父对象上的多次延迟回调缺少端到端依据，继续保留诊断。 | partial / assembly-verified |

Linear 数值样本均来自 `ffxiv/080000.win32.dat0`。偏移/索引为 130043136/0、2749971840/4、264099328/0、2377054464/0 和 2916727552/0。最后一份自适应定义使用 COF=1、零位置偏移和持续查询。GPU 对照只保留一个受控标记以隔离绑定，连续三帧目标 x 为 −0.5、0、0.5；96×96 输出中的标记中心 x 为 18.44、47.50、76.56 像素。完整 Stone 法术的 60 个输入另外与原客户端方向查询矩阵对照通过。

| 轨迹第 0 帧 | 第 1 帧 | 第 2 帧 |
|---|---|---|
| ![起点](flight-0.png) | ![中点](flight-1.png) | ![终点](flight-2.png) |

## 四个已支持项的独立证据

| 能力 | 结论及发现 | 目录变更 |
|---|---|---|
| Polygon | 国服有 10 份、12 个定义。原包 `9fd3a912bf47b48b` 的 Ptcl[11] 为八边形，年龄 0、1、15、30、60 均输出 24 个绘制顶点。客户端 Disc/Polygon 固定夹具共有 960 行，其中 Polygon 为 16 组 × 2 实例 × 6 步，共 192 行；对照构造、曲线、纹理和几何读取。本次未发现计算偏差。 | supported / runtime-only → assembly-verified |
| Parameter | 国服有 31 份、42 个定义。原包 `97e81f6e13e19b5c` 的 Ptcl[7,8,9,19] 各核对构造后的 14 个 First 字节、随机状态、7 个年龄的三组 XYZ、RGBA，以及每个接收通道的 f32 位值。四个定义均匹配。新测试使用国服资源和已保存的客户端数值，不需要显示设备。 | supported / runtime-only → assembly-verified |
| DirectionalLight | 原包 `97bc69e50c198ae9` Efct[0] 单独作用于角色；与基准相比最多改变 2,608 像素。解析器曾将实际已采样的 Data 报为未采样，现保留针对未知字段的诊断。 | supported / runtime-only → visual-verified |
| CameraQuake | 类型 6 用 `14050bcf530f1c90` Efct[1]，类型 9 用 `029041391225003a` Efct[0]。相同机位的最大像素变化分别为 3,754 和 3,637。两种类型的旧 Data 错报一并修正。 | supported / runtime-only → visual-verified |

Parameter 参考来自 Win32 `2026.11.03` 客户端（SHA-256 `52042b60631cf2c48851b3aaee36e9ec4fedd6d7f2c68f0e9a8c3befb0af9f98`）。构造片段 VA `0x1403d044c`，缓存求值 `0x1403bf9f0`，接收方读取 `0x1403e75a0/0x1403e75f0/0x1403e7640/0x1403e76a0`。参考固定在该版本；本次运行从 11 月 25 日安装包读取输入定义。[Parameter 逐位参考](../../../crates/avfx/src/sim/fixtures/parameter-retail.json) · [Disc/Polygon 原客户端参考](../../../crates/avfx/src/sim/fixtures/disc-polygon-geometry.json)

GPU 条件为 NVIDIA GeForce RTX 4070 Ti SUPER、Vulkan、驱动 620.73.04。光照与震动的采样年龄为 0、1、3、6、12、24、40 帧，图中保留变动像素最多的一帧，关闭算子后重新读取的基准逐像素一致。Aura 使用原包 AVFX 和贴图、指定宿主角色，在同一时间单独开关表面资源。这些 PNG 来自本项目渲染器的 A/B 读回。

| 对照 | 基准 | 开启 | 改变 RGB 的像素 |
|---|---|---|---:|
| Aura，`43c35456e7dff5b5` | ![基准一](aura-one-off.png) | ![开启一](aura-one-on.png) | 2,651 |
| Aura，`43c35456d637ef28` | ![基准二](aura-two-off.png) | ![开启二](aura-two-on.png) | 2,407 |
| DirectionalLight | ![角色基准](character.png) | ![光照](parallel.png) | 2,608 |
| CameraQuake 6 | 同一角色基准 | ![类型 6](quake6.png) | 3,754 |
| CameraQuake 9 | 同一角色基准 | ![类型 9](quake9.png) | 3,637 |

## 新增回归入口

| 能力 | 新测试函数 |
|---|---|
| Collision | `prewarm_reflection_changes_the_next_birth_substep_and_replays` |
| ModelSkin | `retail_modelskin_fresnel_three_draws_both_authored_body_auras` |
| Point | `named_character_point_reads_the_posed_bone_without_its_element_offset`、`fixed_elements_drive_compound_point_binders_with_an_animated_spring`、`retail_point_spring_drives_a_fixed_element_at_both_factory_levels` |
| Camera | `retail_camera_random_distance_preserves_rng_across_unused_connection_modes` |
| Linear / LinearAdjust | `retail_linear_endpoints_follow_external_objects_until_the_authored_deadline`、`mounted_retail_linear_adjust_tracks_a_replaced_target_at_the_same_timestamp`、`retail_linear_adjust_target_motion_moves_the_drawn_marker_across_the_frame` |
| Polygon | `retail_octagon_emits_twenty_four_vertices_at_each_age` |
| Parameter | `retail_parameter_caches_and_recipient_channels_match_client_bits` |
| DirectionalLight / 两种 Quake | `retail_directional_light_and_both_quakes_change_the_character_frame` |

## 复现

先按本轨约束进入 `nix develop`，取消 `NIX_LDFLAGS`、`NIX_CFLAGS_LINK` 和 `NIX_CFLAGS_COMPILE`，设置外置 `CARGO_TARGET_DIR`、`TMPDIR`、`CARGO_PROFILE_DEV_DEBUG=0`、`XIV_ALLOW_GPU_TESTS=1` 和 `XIV_GAME_DIR`。以下命令在该环境中运行。

```bash
report=docs/verification/avfx-bindings-collision
records="$TMPDIR/avfx-first-input"
python3 "$report/survey.py" "$XIV_GAME_DIR" --audit-dir "$records" \
  --probe-records "$TMPDIR/avfx-representatives" > "$TMPDIR/avfx-survey.json"
cargo build --locked -p icexiv-avfx --example audit_avfx
audit="$CARGO_TARGET_DIR/debug/examples/audit_avfx"
for i in 0 1 2 3 4 5 6 7; do
  "$audit" --admission-only < "$records/records-$i" > "$records/after-$i.jsonl"
done
"$audit" < "$TMPDIR/avfx-representatives" > "$records/after-sample.jsonl"
cargo test --locked -p icexiv-avfx --lib retail_ -- --ignored
for case in retail_point_spring mounted_retail_linear_adjust retail_particles_query_furniture \
            retail_stone_follows retail_linked_child_emitters; do
  cargo test --locked --lib "$case" -- --ignored
done
XIV_AVFX_CAPTURE="$PWD/$report" cargo test --locked --features gpu-tests
```

基线使用同一探针源码与 `35f1df3` 的库。外置缓存共用时，为基线单独设置 Cargo 配置 `--config profile.dev.package.icexiv-avfx.codegen-units=23`，避免同名探针链接另一工作区的产物。对相同输入保存 `before-*.jsonl` 和 `before-sample.jsonl` 后执行以下汇总。脚本验证两版逐文件键集、重复键和探针错误。

```bash
python3 "$report/audit_summary.py" --cohorts "$records/cohorts.tsv" \
  --before "$records"/before-[0-7].jsonl --after "$records"/after-[0-7].jsonl \
  --before-sample "$records/before-sample.jsonl" --after-sample "$records/after-sample.jsonl"
```


## 验收门禁

| 门禁 | 实测结果 |
|---|---|
| `cargo check --locked --workspace --all-targets` | 通过 |
| `cargo check --locked --target wasm32-unknown-unknown --lib` | 通过 |
| `cargo test --locked --workspace` | 1,854 通过，0 失败，137 个标记忽略；其中 AVFX 库 1,175 通过 |
| `cargo test --locked --features gpu-tests` | 692 通过，0 失败，113 个标记忽略；新增的双 Aura、光照/双震动、飞行标记三项真实 GPU 测试均执行 |
| 原包单独运行 | AVFX 四项 DAT 测试、固定弹簧、挂载时的外部目标更新、家具碰撞、Stone 端点及 PrLk 子发射器均通过 |
| `node scripts/check-webgpu-wgsl.mjs --deny-warnings` | 真实 Chromium Dawn/Tint，SwiftShader，12 模块，0 错误、0 警告 |
| `python3 tools/capabilities/build.py --check` | A–D 与生成数据一致性通过，AVFX 的 supported + runtime-only 为 0 |
| Python / Node 能力树测试 | unittest 9/9、Node 7/7 通过 |

构建产物均在 `/home/azurice/Files/orca/cargo-targets/wave5-avfx-bindings-collision`，原包扫描分片在外置临时目录。图像及数值证据保存在本报告目录。
