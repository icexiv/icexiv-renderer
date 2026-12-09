# Character Sub-Shader Families Verification (`material.shpk_chara`)

Verification record for the 6 character sub-shader families adjacent to `character.shpk`, audited directly against retail Dawntrail (`0xe01`) SM5 DXBC shader packages from `~/LinuxGames/ffxiv/game/sqpack/ffxiv/050000` and rendered on Vulkan (`NVIDIA GeForce RTX 4070 Ti SUPER`, 512×512 via `examples/material_probe.rs`).

All 6 families stay strictly within WebGPU/Dawn-Tint limits (**16/16** fragment sampled textures, **14/15** vertex→fragment inter-stage locations) and use uniform-safe `textureSampleLevel` inside conditional branches.

---

## Summary of Retail GPU Comparisons

Every triptych below shows **Before / Baseline (left) | After / Control (center) | 8× Absolute RGB Diff (right)**.

| Family (`shpk`) | Retail Sample (`MDL` / `MTRL`) | Comparison | Changed (>2) | Changed (>10) | Max Δ | Mean Δ | Image |
|---|---|---|---:|---:|---:|---:|---|
| `charactertransparency.shpk` | `chara/equipment/e6242/model/c0101e6242_top.mdl` (`top_b/c`) | Before vs After (Fresnel grazing) | 11,445 (4.37%) | 4,902 | 90 | 0.39 | `trans_e6242_compare.png` |
| `charactertransparency.shpk` | `chara/equipment/e0199/model/c0101e0199_met.mdl` (`met_b`) | Before vs After (`ENABLE_LIGHTING=Off`) | 20,986 (8.01%) | 20,841 | 97 | 4.71 | `trans_e0199_compare.png` |
| `characterstockings.shpk` | `chara/equipment/e0170/model/c0201e0170_dwn.mdl` (`dwn_b`) | Before vs After (`TileOrb.a` + Fresnel + skin) | 52,671 (20.09%) | 28,450 | 27 | 1.72 | `stock_e0170_compare.png` |
| `characterstockings.shpk` | `chara/equipment/e0170/model/c0201e0170_dwn.mdl` (`dwn_b`) | Dark vs Light wearer `SkinColor` | 32,739 (12.49%) | 21,991 | 20 | 1.27 | `stock_e0170_skin_control_compare.png` |
| `characterscroll.shpk` | `chara/monster/m0153/obj/body/b0004/model/m0153b0004.mdl` (`a`) | Before vs After (dual-layer UV1 scroll) | 119,354 (45.53%) | 117,354 | 242 | 35.74 | `scroll_m0153_compare.png` |
| `characterscroll.shpk` | `chara/monster/m0153/obj/body/b0004/model/m0153b0004.mdl` (`a`) | Clock `t=0.1s` vs `t=2.1s` | 32,949 (12.57%) | 25,773 | 244 | 3.17 | `scroll_m0153_anim_compare.png` |
| `characterreflection.shpk` | `chara/monster/m0311/obj/body/b0004/model/m0311b0004.mdl` (`a`) | Before vs After (MatCap + sheen + spec) | 59,550 (22.72%) | 59,550 | 201 | 16.42 | `refl_m0311_compare.png` |
| `characterreflection.shpk` | `chara/monster/m0072/obj/body/b0002/model/m0072b0002.mdl` (`a`) | After showcase (cosmic nebula MatCap) | — | — | — | — | `refl_m0072_after.png` |
| `charactertattoo.shpk` | `chara/human/c0701/obj/face/f0001/model/c0701f0001_fac.mdl` (`etc_b`) | Default vs `OptionColor` + `DecalColorMode::Alpha` | 1,220 (0.47%) | 900 | 80 | 0.08 | `face_c0701_tattoo_compare.png` |
| `charactertattoo.shpk` | `chara/human/c0801/obj/face/f0001/model/c0801f0001_fac.mdl` (`etc_b`) | Default vs `OptionColor` (`atr_fv_f`) | 341 (0.13%) | 232 | 82 | 0.03 | `face_c0801_tattoo_compare.png` |
| `characterocclusion.shpk` | `chara/human/c0101/obj/face/f0001/model/c0101f0001_fac.mdl` (`etc_c`) | Before vs After (eyelid Multiply shadow) | 1,039 (0.40%) | 930 | 112 | 0.20 | `face_c0101_compare.png` |
| `characterocclusion.shpk` | `chara/human/c0201/obj/face/f0001/model/c0201f0001_fac.mdl` (`etc_c`) | Before vs After (eyelid Multiply shadow) | 1,385 (0.53%) | 1,267 | 116 | 0.32 | `face_c0201_compare.png` |

---

## 1. `charactertransparency.shpk`

- **Retail DXBC Audit (`PS1` / `PS2` / `PS5` / `PS9` / `PS11`)**:
  - Vertex alpha remap via `g_VertexAlphaToOne` (`0xAD94E254`, `cb0[15].x`): `alpha = normal.b * mix(v_color.a, 1.0, g_VertexAlphaToOne)` in both main and `DRAW_DEPTH_MODE=Dither` (`PS5`) passes.
  - Grazing Fresnel sheer thickening (`cb0[14].z = g_AlphaAperture`, `cb0[14].w = g_AlphaOffset`):
    `if base_alpha < 1.0 && alpha_offset > 0.0 { alpha = sat(base_alpha + pow(1 - |N·V|, alpha_aperture) * alpha_offset * sat(base_alpha * 3.333333)); }`.
  - Special lighting branch `ENABLE_LIGHTING=Off` (`0x93D6C21A`, `PS9` / `PS11`): still evaluates cloth sheen and shades with hemisphere/SH ambient + soft camera-facing fill (instead of raw unshaded flat albedo), skipping directional specular and IBL reflections.
  - Uses modern ColorTable anisotropy blend shaping and Final ColorTable emissive luminance scaling.
- **Automated Tests**: `gpu_character_transparency_fresnel_grazing_and_unlit_branch`, `character_subshader_params_and_channels_match_dxbc_contracts`.

![e6242 sheer gauze comparison](trans_e6242_compare.png)
![e0199 unlit veil comparison](trans_e0199_compare.png)

---

## 2. `characterstockings.shpk`

- **Retail DXBC Audit (`PS1` / `PS2`)**:
  - Renders **Opaque** (`PreparedRenderPass::Opaque`), compositing sheer stocking fabric over underlying skin in-shader.
  - Stocking coverage (`PS1` lines 124–171): `raw_alpha = normal.b * mix(v_color.a, 1.0, g_VertexAlphaToOne) * tile_orb.a` (the sheer weave/denier transparency pattern is authored in `TileOrbArray` alpha, e.g. layer 43 on `e0170_dwn_b` and `e0737_dwn_b`).
  - Grazing Fresnel thickening (`PS1` lines 330–343): identical `pow(1 - |N·V|, g_AlphaAperture) * g_AlphaOffset * sat(raw_alpha * 3.333333)` curve.
  - Exact double-attenuated skin transmission (`PS1` lines 344–359):
    `diffuse = stock_blend * stocking_diffuse + (1 - stock_blend)^2 * skin_diffuse`; interpolates geometric vs stocking normal, roughness (`0.55`), metalness (`0.0`), dielectric F0 (`0.04`), scales sheen & emissive by `stock_blend`, and blends warm skin wrap-lighting by `1 - stock_blend`. Does not sample `g_SamplerSphereMap`.
  - Wearer `SkinColor` is forwarded from dressed character assembly (`chara.rs` / `outfit.rs`) into `ModelMaterial::character_colors`; standalone equipment previews fall back to warm-neutral `DEFAULT_STOCKINGS_SKIN_COLOR` (`[0.72, 0.48, 0.37, 1.0]`). Also fixed standalone `mesh.rs` to attach shared `TileNormalArray` / `TileOrbArray`.
- **Known Residual Boundary**: Runtime host body skin detail textures (`g_SamplerSkinDiffuse` / `g_SamplerSkinNormal` / `g_SamplerSkinMask` at `UV2`) are approximated via uniform wearer `SkinColor` + skin roughness/wrap lighting because adding 3 extra fragment textures would exceed WebGPU's 16-texture binding limit.
- **Automated Tests**: `gpu_character_stockings_skin_transmission_and_tile_orb_alpha`, `character_subshader_params_and_channels_match_dxbc_contracts`.

![e0170 stockings before vs after](stock_e0170_compare.png)
![e0170 stockings dark vs light skin control](stock_e0170_skin_control_compare.png)

---

## 3. `characterscroll.shpk`

- **Retail DXBC Audit (`PS3` / `PS12` / `PS17`)**:
  - Supports all 3 `ScrollVariant` (`0xF886E10E`) permutations:
    - `0x69EB4AE0` (`PS3`): Layer 0 = `SphereMapArray`, Layer 1 = `SphereMapArray`
    - `0xD21B9BED` (`PS12`): Layer 0 = `g_SamplerCatchlight` (2D), Layer 1 = `SphereMapArray`
    - `0x9A8A46F5` (`PS17`): Layer 0 = `g_SamplerCatchlight` (2D), Layer 1 = `g_SamplerCatchlight` (2D)
  - Extracts all 8 UV1 scroll constants (`cb0[19].w..cb0[22].x`): Slot 0 (`0x43345395`, `0x4172EDCC`, `0x738A241C`, `0x71CC9A45`) and Slot 1 (`0xDA3D022F`, `0xD87BBC76`, `0xEA8375A6`, `0xE8C5CBFF`), plus `g_SamplerCatchlight` (`0xFEA0F3D2`, bound in unused `multi_map_texture` with Repeat + SrgbColor).
  - Preserves Dawntrail ColorTable pixel 5 alpha (`unknown8` -> `ColorTableRowColors::scroll_slot`) in `sphere_properties_ab_rgba_f32[..][2]` for Row A (Layer 0) and Row B (Layer 1).
  - Evaluates wrapped UV1 scroll (`uv1 * scale + speed * clock`), with Layer 1 **Additive** when `mask1 >= 0` (`scroll + tex1 * mask1`) and **Multiplicative** when `mask1 < 0` (`scroll * mix(1, tex1, -mask1)`), modulating ColorTable emissive. Disables view-normal sphere reflection in cloth lighting (fixing washed-out dark metallic surfaces on `m0153b0004`).
- **Automated Tests**: `gpu_character_scroll_dual_layer_uv1_animation_and_blend_modes`, `character_scroll_variant_and_slot_constants_parse_all_dxbc_values`, `dawntrail_color_table_rows_preserve_scroll_slot_in_float_sphere_ramp`.

![m0153 before vs after](scroll_m0153_compare.png)
![m0153 scroll animation t=0.1s vs t=2.1s](scroll_m0153_anim_compare.png)

---

## 4. `characterreflection.shpk`

- **Retail DXBC Audit (`PS1` / `PS3` / `PS4`)**:
  - Removed spurious `g_AlphaThreshold` cutout on `characterreflection.shpk` (`PS1` never alpha-clips on `normal.b`; keeps `Opaque` unless explicitly `Blend`/`Glass`).
  - Samples `g_SamplerCatchlight` (`0xFEA0F3D2`, bound as `SrgbColor` in `base_color_texture`) via view-space normal MatCap UV `vec2(dot(N, view_right), -dot(N, view_up)) * 0.5 + 0.5`.
  - Applies mirror/chrome reflection shading without N·L diffuse darkening on the MatCap base: adds cloth sheen (`g_SheenRate/TintRate/Aperture`), adds `mask.r^2`-weighted GGX direct specular and IBL environment specular (`roughness = mask.g`, `metalness = mask.b`, `F0 = mix(0.04, refl_base, metalness)`), plus `g_EmissiveColor^2`.
- **Automated Tests**: `gpu_character_reflection_matcap_and_metallic_specular`, `character_reflection_does_not_apply_spurious_alpha_threshold_cutout`.

![m0311 reflection before vs after](refl_m0311_compare.png)
![m0072 cosmic crystal reflection showcase](refl_m0072_after.png)

---

## 5. `charactertattoo.shpk`

- **Retail DXBC Audit (`VS0` / `PS0` / `PS1`)**:
  - `VS0` squares vertex RGB (`COLOR0.rgb^2`); `PS0`/`PS1` compute `alpha = normal.a * COLOR0.a` (discard `< 0.001`) and render in `Transparent` pass with geometric normal and skin wrap-lighting so markings match underlying facial skin.
  - Mixes `mix(COLOR0.rgb^2, OptionColor, normal.b)` instead of flat-overwriting with `OptionColor`.
  - Implements `DecalColorMode` (`0xD2777173`): `Alpha` (`0x584265DD`) and `Rgba` (`0xF35F5131`) face paint blending over the tattoo using `luma_mod = 0.7 + 0.3 * luma(opt)` and reversed face paint UV support (`[-1, 1]`), reusing `@binding(15)` with zero extra texture slots.
  - Multiplies final base color by `g_DiffuseColor^2` (e.g. `1.4^2 = 1.96` on retail face `etc_b.mtrl`).
- **Automated Tests**: `gpu_character_tattoo_option_color_diffuse_square_and_decal_modes`, `character_subshader_params_and_channels_match_dxbc_contracts`.

![c0701 tattoo option and decal comparison](face_c0701_tattoo_compare.png)
![c0801 tattoo option comparison](face_c0801_tattoo_compare.png)

---

## 6. `characterocclusion.shpk`

- **Retail DXBC Audit (`VS0` / `PS0`..`PS3`)**:
  - Retail Dawntrail `0xe01` `characterocclusion.shpk` has **no `GetSubColor` key or `SubColor` constant read** in any of its 4 pixel shaders (earlier notes assuming `SubColor` were outdated pre-DXBC guesses).
  - Every retail PS samples `g_SamplerNormal.a`, computes `alpha = normal.a * COLOR0.a` (discard `< 0.001`), and outputs multiplicative GBuffer factors: `o2.rgb = mix(1, COLOR0.g^2, alpha)` (sqrt-albedo multiplier) and `o1.x = mix(1, COLOR0.b^2, alpha)` (specular/AO multiplier).
  - Routed to `PreparedAlphaSource::NormalAlpha` + `PreparedRenderPass::Transparent`, dispatched to a dedicated `ModelPipelineBlend::Multiply` pipeline (`color: Zero/Src`, `alpha: Zero/One`, `depth_write: false`, `glare_delta = vec4(1.0)`), producing smooth eyelid-shadow darkening (`eyelids_shadow.tex`) without affecting destination alpha.
- **Automated Tests**: `gpu_character_occlusion_multiply_darkens_background_preserving_alpha`, `model_pipeline_blend_multiply_preserves_dst_alpha_and_disables_depth_write`.

![c0101 face eyelid occlusion comparison](face_c0101_compare.png)
![c0201 face eyelid occlusion comparison](face_c0201_compare.png)
