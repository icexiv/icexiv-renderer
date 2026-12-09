# Tangent-Space Normal Y, Bitangent Skinning, and ColorTable / Tile / Detail Arrays Verification

Verification record for `icexiv-db#11` (Minion Alphinaud `#10074` inverted shading blotches), GPU bitangent skinning (`assembly.skinning`), full 22-family retail SHPK DXBC TBN/normal-Y audit, and `material.feat.colortable_arrays` (ColorTable / Tile / Detail / Multi) alignment.

## 1. Root Cause Summary

1. **Missing GPU Bitangent Skinning (`shaders/skinning.wesl`, `shaders/main.wesl`)**:
   - Retail skinned character vertex shaders (`characterlegacy.shpk` VS18, `character.shpk` VS26, `skin.shpk` VS18, `hair.shpk` VS26, `iris.shpk` VS20, etc.) apply the weighted 3×3 bone linear matrix to both `NORMAL` and unpacked `BINORMAL.xyz` before passing world `B` (and handedness `w`) to the fragment stage.
   - Previously, `shaders/main.wesl` skinned `position` and `normal` but transformed `input.bitangent.xyz` only by `joint_data.world`, causing tangent frames to desynchronize under skeletal animation.
   - **Fix**: `skin_vertex` in `shaders/skinning.wesl` now transforms `bitangent` alongside `normal` inside the existing joint loop (zero overhead when `joint_data.count == 0u`), and `surface_vertex` safely normalizes `world_bitangent` while preserving `input.bitangent.w` handedness.
2. **Inverted Normal-Map Y Sign Default (`src/render/model/options.rs`, `shaders/surface.wesl`)**:
   - Disassembly of all 22 retail `shader/sm5/shpk/*.shpk` packages from `~/LinuxGames/ffxiv/game/sqpack` (via `vkd3d-compiler -x dxbc-tpf -b d3d-asm`) confirms that **all 20 normal-mapping SHPK families unanimously compose tangent-space normals along `+B` (`+Y`)**:
     `T = normalize(cross(B, N) * w)`, `world_N = normalize(T * n_ts.x + B * (+n_ts.y) + N * n_ts.z)`.
   - Previously, `ModelRenderOptions::default().normal_y_sign` was `-1.0`, which multiplied primary and tile normal Y by `-1` in single-layer `resolve_normal` (while `crystal.wesl`, `resolve_blend_primary_world_normal`, and BG multi-layer paths already used `+1`), inverting shading on `characterlegacy`, `character`, `skin`, `hair`, `iris`, single-layer `bg`, etc.
   - **Fix**: Changed `ModelRenderOptions::default().normal_y_sign` to `1.0` and applied `camera.options.y` consistently across `resolve_normal` and `resolve_blend_primary_world_normal`.
3. **ColorTable / Tile / Detail / Multi DXBC Alignment (`material.feat.colortable_arrays`)**:
   - **Legacy ColorTable decoding (`src/assets/loaders/texture.rs`, `material_diagnostics.rs`)**: Fixed `tile_index` to decode f16 `tile_set * 64.0` (instead of raw `u16` bits) and fixed `tile_matrix` lane order from `[rx, ry, s0, s1]` to retail Texel 3 `[rx, s0, s1, ry]`.
   - **Exact-model shared array attachment (`src/assets/loaders/mesh.rs`)**: `load_exact_model_from_async_resource` now attaches Tile and Detail shared arrays (`attach_shared_material_arrays_from_async_resource`) instead of only SphereMap arrays.
   - **Tile Normal / ORB (`shaders/arrays.wesl`, `shaders/surface.wesl`, `shaders/shading.wesl`)**:
     - Removed 16× double UV scaling on ColorTable materials (`tile_matrix` already bakes repeat scale; `g_TileScale` applies only to non-ColorTable families such as `skin.shpk`).
     - Decodes only `.rg` of `g_SamplerTileNormal` (matching DXBC `z = sqrt(max(0.25 - dot(xy, xy), 1e-6))`, `xy * tile_alpha`).
     - Modern `character.shpk` rotates tile normals by column-normalized `tile_matrix` and blends with **RNM** (`blend_rnm_normal`), modulates roughness by `tile_orb.g` via **W3C Soft Light** (`soft_light_roughness`), and modulates specular reflectance by `tile_orb.a`.
     - `characterlegacy.shpk` keeps tile normals unrotated and blends via retail DXBC `swapc` overlay (`blend_legacy_tile_normal`), plus `tile_orb.b` diffuse and `tile_orb.a` specular.
   - **BG Detail & Multi (`bg.shpk` PS972/974/976 & `bguvscroll.shpk` PS4/PS5/VS6/VS7)**:
     - Composes BG Detail Normal via **RNM** and Detail Color blue-channel mask (`detail.b * fade * g_DetailColorStrength`, `0xF769_298E`, default `[0.3; 4]`) with `0..50 m` fade (`1 - saturate(dist * 0.02)`), UV scaled by `textureDimensions(base) / 256` and mip bias `+1.0`.
     - Added `AlphaMulti2` (`secondary_normal.a`) and `AlphaMulti3` (un-scrolled UV1 `secondary_normal.a`) modes plus `BgUvScroll` UV scale support.

## 2. SHPK TBN & Normal-Y DXBC Assembly Audit Table (All 22 Retail Families)

Disassembled directly from local retail SqPack (`~/LinuxGames/ffxiv/game/sqpack`, `shader/sm5/shpk/*.shpk`) via `vkd3d-compiler -x dxbc-tpf -b d3d-asm --formatting=+signatures`.

| SHPK Family | Audited VS / PS | `BINORMAL` Unpack & Skinning | Tangent Basis (`T`) | Normal Decode (`rg`) & `+B` Sign | Tile / Detail Blend | Pre-Fix SDK Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| `characterlegacy.shpk` | VS18 / PS1, PS135/156/391/412 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Unrotated `swapc` overlay + ORB.b/a | **Inverted (-Y) & B unskinned** -> Fixed |
| `character.shpk` | VS26 / PS1 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Matrix-rotated **RNM** + ORB.b/g(SoftLight)/a | **Inverted (-Y) & B unskinned** -> Fixed |
| `characterinc.shpk` | VS25 / PS1 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Matrix-rotated RNM + ORB | **Inverted (-Y) & B unskinned** -> Fixed |
| `skin.shpk` | VS18 / PS0 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Tile array (`g_TileScale`) + RNM | **Inverted (-Y) & B unskinned** -> Fixed |
| `hair.shpk` | VS26 / PS1 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Primary normal | **Inverted (-Y) & B unskinned** -> Fixed |
| `iris.shpk` | VS20 / PS1 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Primary normal | **Inverted (-Y) & B unskinned** -> Fixed |
| `characterglass.shpk` | VS10 / PS4 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | RNM + ORB | **Inverted (-Y) & B unskinned** -> Fixed |
| `charactertransparency.shpk` | VS12 / PS1 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | RNM + ORB | **Inverted (-Y) & B unskinned** -> Fixed |
| `characterstockings.shpk` | VS12 / PS1 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | RNM + ORB | **Inverted (-Y) & B unskinned** -> Fixed |
| `characterscroll.shpk` | VS22 / PS1 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | RNM + ORB | **Inverted (-Y) & B unskinned** -> Fixed |
| `characterreflection.shpk` | VS20 / PS1 | `B = skin3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Primary normal | **Inverted (-Y) & B unskinned** -> Fixed |
| `charactertattoo.shpk` | PS0 | No normal mapping (uses normal B/A mask) | N/A | N/A | None | OK (unchanged) |
| `characterocclusion.shpk` | PS0 | No normal mapping | N/A | N/A | None | OK (unchanged) |
| `bg.shpk` | VS8 / PS9, PS972/974/976 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Detail **RNM** + `0xF769298E` blue-mask tint | Single-layer **Inverted (-Y)** & Detail uncomposed -> Fixed; Multi-layer already `+Y` |
| `bgprop.shpk` | VS6 / PS4 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Primary normal | **Inverted (-Y)** -> Fixed |
| `bgcolorchange.shpk` | VS5 / PS3 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Primary normal | **Inverted (-Y)** -> Fixed |
| `bgcrestchange.shpk` | VS5 / PS3 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Primary normal | **Inverted (-Y)** -> Fixed |
| `bguvscroll.shpk` | VS5/6/7 / PS3/4/5 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | `Multi`, `AlphaMulti2` (PS4), `AlphaMulti3` (PS5) | Single-layer **Inverted (-Y)**; `AlphaMulti2/3` added |
| `crystal.shpk` | VS5 / PS3 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Own `crystal_normal` (`+B`) | Already `+Y` (`crystal.wesl`); preserved |
| `terrain.shpk` | VS8 / PS9 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | `rg - 0.5`, **`+B` (+Y)** | Multi-layer terrain | Already `+Y` (multi-layer) / Single fixed |
| `river.shpk` | VS1 / PS1 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | Wave slope, **`+B` (+Y)** | Dual-wave slope | Single-layer **Inverted (-Y)** -> Fixed |
| `water.shpk` | VS1 / PS1 | `B = world3x3(v*2-1)`, `w = v.w*2-1` | `normalize(cross(B, N) * w)` | Wave slope, **`+B` (+Y)** | Dual-wave slope | Single-layer **Inverted (-Y)** -> Fixed |

> **Key conclusion**: Every single normal-mapping SHPK in FFXIV uses **`+B` (`+Y`)**; there are zero `-Y` families. Setting the SDK default `normal_y_sign = 1.0` unifies all 20 normal-mapping families without breaking `crystal.shpk` or multi-layer `bg.shpk` (which already used `+B`).

## 3. Vulkan GPU Before / After Comparisons (RTX 4070 Ti SUPER)

Generated with `examples/tangent_normal_probe.rs` at 512×512 (panels: **Left = Before**, **Middle = After**, **Right = 8× Amplified Diff**).

| Sample | SHPK / Features | MAE (0–255) | Max Δ | Changed Pixels | Visual Result |
| :--- | :--- | ---: | ---: | ---: | :--- |
| `#10074` Minion Alphinaud Front (`cbnm_id0` @ `0.7333s`) | `characterlegacy.shpk`, skinned + mirrored UV | 3.88 | 124 | 48,310 (18.43%) | Inverted dark blotches on bangs, cheeks, coat lapels, and legs completely eliminated |
| `#10074` Minion Alphinaud Closeup (`cbnm_id0` @ `0.7333s`) | `characterlegacy.shpk`, face/bangs/collar | 7.84 | 134 | 95,158 (36.30%) | Smooth top-lit hair strands, natural cheek roll-off, crisp collar/clasp relief |
| `#10074` Minion Alphinaud World Normal Debug | `ModelDebugMode::Normal` | 2.76 | 195 | 56,187 (21.43%) | Continuous world normals across posed limbs, hair, and mirrored halves |
| `c0101e6050_top.mdl` | `characterlegacy.shpk` + 32-row ColorTable + Tile overlay | 2.88 | 109 | 56,747 (21.65%) | Right-side-up waist pleats and fabric micro-weave |
| `c0101e6220_top.mdl` | 7.0 `character.shpk` + 32-row ColorTable + Tile RNM/ORB | 3.90 | 205 | 71,684 (27.35%) | Embossed brass trim now top-lit; crisp hammered-metal & leather Tile RNM/ORB micro-detail |
| `fun_b0_m0072.mdl` | `bg.shpk` `AlphaMulti` + Detail `(5, 5)` + `bgcolorchange` | 2.33 | 97 | 40,102 (15.30%) | Carved shell relief right-side-up + visible stone/wood Detail RNM & tint |
| `fun_b0_m0105.mdl` | `bg.shpk` `Single` + Detail `(7, 0)` | 0.39 | 65 | 9,662 (3.69%) | Crisp metal sconce normal relief & detail micro-grain |

### Comparison Strips

![Alphinaud Front](alphinaud_front_compare.png)
![Alphinaud Closeup](alphinaud_closeup_compare.png)
![Alphinaud Normal Debug](alphinaud_normal_debug_compare.png)
![Legacy e6050](legacy_e6050_compare.png)
![7.0 Character e6220](chara70_e6220_compare.png)
![BG Detail m0072](bg_detail_m0072_compare.png)
![BG Detail m0105](bg_detail_m0105_compare.png)

## 4. Reproduction & Automated Regression Tests

```sh
cargo run --locked --example tangent_normal_probe -- ~/LinuxGames/ffxiv <out_dir>
```

New automated tests in `src/render/model/tests.rs`:
- `model_render_options_default_normal_y_sign_is_positive`
- `model_shader_skins_bitangent_and_uses_retail_tile_and_multi_formulas`
- `model_shader_applies_verified_bg_detail_composition_in_final`
- `material_detail_color_strength_and_bguvscroll_uv_scales_preserve_values`
- `gpu_bitangent_skinning_rotates_tangent_normal_under_large_bone_rotation` (GPU: rest, 90° Z, and 120° Z bone rotations verified against analytical `R * n_world`)
- `gpu_mirrored_uv_handedness_preserves_symmetric_normals_static_and_skinned` (GPU: static & 90° Z skinned `handedness = ±1` mirrored halves)
- `gpu_tile_rnm_orb_and_bg_detail_composition_affect_final_render` (GPU: BG Detail RNM + blue-channel tint, `bguvscroll` `AlphaMulti2`, modern `character.shpk` Tile RNM + ORB diffuse & Soft Light roughness)
