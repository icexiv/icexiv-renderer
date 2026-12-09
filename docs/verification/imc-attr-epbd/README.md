# IMC 属性名映射修复与跨种族 EPBD 变形验证

两组对比画面均在同一国服游戏目录、同一相机参数与 NVIDIA GeForce RTX 4070 Ti SUPER（Vulkan，驱动 620.73.04）下离线渲染（单帧 512×512）。基线为 `e0a0547`（`v0.2.1`），对比为本分支实现。

## 1. IMC 变体位按 MDL 属性名映射（`icexiv-db#10`）

### 根因与修复
- 旧路径在单件（`src/scene/standalone.rs`）、试穿（`src/assets/loaders/outfit.rs`）与通用模型准备（`src/assets/model.rs`）中将 IMC 的 10 位变体掩码（bit 0..9 对应变体字母 `A–J`）直接按位与 MDL 本地 `attribute_index_mask` 比较。
- 以寄叶五三式强袭军装（`#30690`，`e0672_top`，IMC subset 2，mask `0x3FE`）为例：
  - 男模 `c0101e0672_top.mdl` 本地属性表序为 `["atr_lod", "atr_tv_a", "atr_ude", "atr_tv_b", "atr_hij"]`，女模 `c0201e0672_top.mdl` 为 `["atr_lod", "atr_tv_b", "atr_tv_a", "atr_ude", "atr_hij"]`。
  - `0x3FE` 关闭 bit 0（`atr_tv_a`），但旧逻辑误关本地 bit 0（`atr_lod`，366 三角形腰带/裙摆），同时错误保留了应隐藏的短袖 `atr_tv_a`。
- 修复后由 `imc_variant_attribute_bit` / `is_attribute_enabled_by_imc` / `ModelSubmeshInfo::imc_enabled_attribute_mask` / `is_visible_for_imc` 统一按属性名映射 IMC 变体位：
  - 完整原包扫描确认的变体前缀：`atr_mv_`（头）、`atr_tv_`（身）、`atr_gv_`（手）、`atr_dv_`（腿）、`atr_sv_`（脚）、`atr_bv_`（武器/怪物/部分饰品与亚人），并兼容饰品前缀 `atr_ev_`/`atr_nv_`/`atr_wv_`/`atr_rv_`/`atr_lv_`（`a..j` → bit `0..9`），显式排除捏脸位 `atr_fv_*` 与所有非变体属性（`atr_lod`、`atr_ude`、`atr_hij`、`atr_hiz`、`atr_sne`、`atr_nek`、`atr_arm`、`atr_leg`、`atr_parts_*` 等）。
  - 全量原包扫描（20,425 件装备/饰品、8,789 件武器）：修前共波及 **1,940 件装备/饰品（524 个独立 MDL）** 与 **933 件武器**；修后全部非变体属性 0 误杀，Inspector 原始 MDL 全开模式（`enabled_attribute_mask = u32::MAX`）不受影响。
  - 同时在试穿路径补齐跨槽位 EQP 装备本体遮挡（长/中手套 `HAND_HIDE_FOREARM` / `HAND_HIDE_ELBOW` 遮蔽上衣 `atr_ude`/`atr_hij`、头盔 `HEAD_HIDE_NECK` 遮蔽上衣 `atr_nek`、长靴 `FOOT_HIDE_ANKLE` / `FOOT_HIDE_KNEE+CALF` 遮蔽下装 `atr_sne`/`atr_hiz`）。

### `#30690` 单件原色（`c0101`）修前 vs 修后（左：修前，右：修后；104,734 像素变化）

![#30690 单件 c0101 修前 vs 修后](30690-standalone-c0101.png)

### `#30690` 试穿敖龙男 `6-0`（左）与敖龙女 `6-1`（右）（上：修前，下：修后）

![#30690 敖龙男女试穿修前 vs 修后](30690-dressed-aura.png)

### `#30690` 搭配短手套 `#30691`（左）与长手套 `e0160`（右）（上：修前，下：修后）

短手套（`HAND_HIDE_FOREARM=0`）保留上衣手臂网格（LOD0 2,080 三角形）；长手套（`HAND_HIDE_FOREARM=1, HAND_HIDE_ELBOW=1`）自动隐藏上衣 `atr_ude`/`atr_hij`（LOD0 降至 1,828 三角形），无袖料穿模。

![#30690 短手套与长手套遮挡对照](30690-glove-occlusion.png)

## 2. 跨种族 EPBD 变形与缺骨祖先继承（`assembly.race_deform`）

- 接入 `human.pbd` 的 `EPBD` PACK 扩展查询（`resolve_chain`）：对借用头饰（`_met.mdl`）按 `(wearer, model)` / `(wearer, direct_parent)` 与局部 `selector` 查询内嵌 PBD（覆盖原包全部 4 条 EPBD 记录：`1501→901 [1]`、`1601→201 [1]`、`1701→101 [1]`、`1801→201 [1,2,3,4,6]`），未命中时回退主表 PBD。
- 补齐缺骨逐边祖先继承（`PbdDeformChain::matrix_for_bone`）：当某根骨在路径任一边缺失同名矩阵时（如 `c0201` 缺 `j_kami_a`/`j_kami_b`、`c1401`/`c1801`/`c1201` 缺 `n_sippo_a..e`、`c1701` 缺 `n_sippo_b..e`、全族缺 `n_hara_noanim_trans`），沿源骨架 `parent_indices` 向上继承该边最近的已录制祖先骨矩阵，不再整根退回刚性绑定姿态。

### 跨种族头饰主表 PBD（上）vs 扩展 EPBD（下）

左列：硌狮男 `c1501` 穿借用 `c0101e0800_met`（晨野遮阳帽，119,365 像素变化，帽檐抬升倾角贴合狮头且不再压眼穿耳）；中列：硌狮男 `c1501` 穿 `c0101e0149_met`（宵光头冠，4,889 像素变化，头冠上移露出双目）；右列：维埃拉女 `c1801` 穿 `c0201e0149_met`（29,845 像素变化，头部 0.93× 缩放贴合额颞）。

![跨种族头饰主表 PBD 与扩展 EPBD 对照](epbd-headgear.png)

## 复验命令

```sh
XIV_GAME_DIR=~/LinuxGames/ffxiv/game cargo run --locked --release --example imc_epbd_capture -- post /tmp/imc_epbd_captures
XIV_GAME_DIR=~/LinuxGames/ffxiv/game cargo test --locked --lib -- --ignored --nocapture \
  retail_30690_standalone_and_dressed_imc_and_glove_occlusion \
  retail_audit_imc_variant_mapping_across_all_items \
  retail_epbd_selectors_and_missing_bone_inheritance \
  retail_prebone_geometry_matches_row_major_resource_points
XIV_GAME_DIR=~/LinuxGames/ffxiv/game XIV_ALLOW_GPU_TESTS=1 cargo test --locked --features gpu-tests --test imc_attr_epbd_gpu -- --ignored
```
