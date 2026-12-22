// Model shader module, part of the `package` WESL package
// Compiled for each selected material profile by build.rs.

import package::camera::Camera;

struct Material {
    @if(bg) bg_alpha_multi: vec4<f32>, // transition width, normal-alpha mix, mode (0=Multi,1=AlphaMulti,2=AlphaMulti2,3=AlphaMulti3), strength
    @if(!fog) specular_glare: vec4<f32>, // RGB and glare power; zero glare disables BG emission
    @if(!fog) multi_specular_vertex_mode: vec4<f32>, // secondary BG tint; W: ordinary character RGB (-1), other (0), G/B mode (1)
    @if(crystal) crystal_params: vec4<f32>, // x: authored environment blend, y: crystal cube bound
    @if(!fog) diffuse_color: vec4<f32>,
    @if(!fog) emissive_color: vec4<f32>, // a: has emissive texture
    @if(!fog) specular_color: vec4<f32>,
    @if(!fog) params: vec4<f32>, // x: has base, y: metalness, z: has normal, w: has mask
    @if(!fog) properties: vec4<f32>, // x: has indexed ColorTable, y: has specular texture, z: apply vertex color, w: legacy Compatibility specular mode
    @if(!fog) render: vec4<f32>, // x: render mode, y: opacity, z: alpha mode 0=opaque 1=mask 2=blend 3=glass, w: alpha threshold
    @if(!fog) alpha_params: vec4<f32>, // x: aperture, y: offset, z: shadow alpha threshold, w: transparency
    @if(!fog) alpha_policy_params: vec4<f32>, // x: source 0=opaque 1=base alpha 2=normal blue 3=material transparency 4=normal alpha, y: lighting, z: dither depth, w: prepared pass
    @if(!fog) alpha_composition_params: vec4<f32>, // x: vertex alpha remap, y: consume vertex alpha, z: character alpha split
    @if(water) water_deep_color: vec4<f32>, // rgb: deep water, w: shoreline opacity rate
    @if(water) water_refraction_color: vec4<f32>,
    @if(water) water_whitecap_color: vec4<f32>,
    @if(water) water_optics: vec4<f32>, // mode, inverse attenuation distance, reflection power, distance offset
    @if(water) water_wave: vec4<f32>, // primary/secondary clock, secondary normal scale, second map bound
    @if(water) water_wave_scale: vec4<f32>,
    @if(water) water_flow: vec4<f32>, // river layer speeds, river flag, sea wave scale
    @if(!fog) skin_optics: vec4<f32>, // skin enabled, lip roughness scale
    @if(water) whitecap_layers: array<vec4<f32>, 3>,
    @if(!fog) shader_params: vec4<f32>, // x: normal, y: multi normal, z: detail normal, w: multi detail normal
    @if(!fog) tile_params: vec4<f32>, // x: tile index, y: tile alpha, zw: tile repeat uv
    @if(!fog) toon_sheen_params: vec4<f32>, // x: toon index, y: toon light scale, z: sheen rate, w: sheen tint rate
    @if(!fog) toon_params: vec4<f32>, // x: light spec aperture, y: reflection scale, z: spec index, w: 0 = PBR, -1 = retail ramp, 2–8 = preview bands
    @if(!fog) sheen_sphere_params: vec4<f32>, // x: sheen aperture, y: sphere map index, z: use row specular + anisotropy, w: authored emission
    @if(bg) detail_params: vec4<f32>, // x: detail id, y: multi detail id, z: GetMultiValues detail blend
    @if(!fog) array_params: vec4<f32>, // x: tile layers, y: detail layers, z: has tile pair, w: has detail pair
    @if(!fog) tile_lod_params: vec4<f32>, // tile bias, row pair count, modern shaping, multiply diffuse
    @if(bg) detail_color: vec4<f32>,
    @if(bg) multi_detail_color: vec4<f32>,
    @if(!fog) shader_diffuse_color: vec4<f32>,
    @if(!fog) shader_multi_diffuse_color: vec4<f32>,
    @if(!fog) shader_emissive_color: vec4<f32>,
    @if(!fog) shader_multi_emissive_color: vec4<f32>,
    @if(!fog) outline_params: vec4<f32>, // rgb: outline color, a: outline width
    @if(!fog) specular_color_mask: vec4<f32>,
    @if(!fog) surface_params: vec4<f32>, // x: ssao mask, y: texture mip bias, z: shadow pos offset, w: character mip bias
    @if(bg) detail_color_uv_scale: vec4<f32>, // xy: detail color repeat, zw: multi detail color repeat
    @if(bg) detail_normal_uv_scale: vec4<f32>, // xy: detail normal repeat, zw: multi detail normal repeat
    @if(!fog) uv_scroll: vec4<f32>, // xy: uv0 scroll multiplier, zw: uv1 scroll multiplier
    @if(!fog) lightshaft_color: vec4<f32>,
    @if(shaft) lightshaft_tex_anim: vec4<f32>,
    @if(shaft) lightshaft_tex_u: vec4<f32>,
    @if(shaft) lightshaft_tex_v: vec4<f32>,
    @if(shaft) lightshaft_ray: vec4<f32>,
    @if(!fog) uv_sources0: vec4<f32>, // x: base, y: normal, z: mask, w: material map
    @if(!fog) uv_sources1: vec4<f32>, // x: multi, y: specular, z: emissive, w: reserved
    @if(!fog) uv_sources2: vec4<f32>, // secondary base, normal and specular
    @if(!fog) uv_sources3: vec4<f32>, // x: ColorTable index, y: other
    @if(!fog) uv_scroll_masks0: vec4<f32>, // base, normal, mask, material map
    @if(!fog) uv_scroll_masks1: vec4<f32>, // multi, specular, emissive, reserved
    @if(!fog) uv_scroll_masks2: vec4<f32>, // secondary base, normal and specular
    @if(!fog) uv_scroll_masks3: vec4<f32>, // ColorTable index, other
    @if(!fog) feature_params: vec4<f32>, // x: use flow0 tangent, y: water, z: secondary bindings, w: bg specular channels
    @if(pbr) shader_types: array<vec4<f32>, 96>,
    @if(organic) organic_type: array<vec4<f32>, 3>,
    @if(!fog) family_params: vec4<f32>, // x: exact characterlegacy, y: exact character/legacy Final
    @if(!fog) secondary_map_params: vec4<f32>, // xyz: secondary color/normal/specular present, w: GetMultiValues blend
    @if(!fog) draw_role_params: vec4<f32>, // x: lightshaft, y: transparent crest fallback, z: base material fallback
    debug_color: vec4<f32>, // xyz: mesh/draw-role debug color
    @if(!fog) unsupported_color: vec4<f32>, // rgb: unsupported-input diagnostic color
    // 角色颜色通道（uniform 尾部）：RGB 为 squared RGB 线性色，W 为激活/强度。
    // 无 character_colors 的材质全零，全部分支不激活（武器/装备渲染不受影响）。
    @if(!fog) character_skin: vec4<f32>, // rgb: SkinColor, a: 激活
    @if(organic) character_lip: vec4<f32>, // rgb: LipColor, a: 唇釉混合权重
    @if(organic) character_main: vec4<f32>, // rgb: MainColor 发色, a: 激活
    @if(organic) character_mesh: vec4<f32>, // rgb: MeshColor 挑染, a: 混合权重
    @if(organic) character_left_iris: vec4<f32>, // rgb: 左眼色, a: 激活
    @if(organic) character_right_iris: vec4<f32>, // rgb: 右眼色, a: 激活（分侧未实现，备用）
    @if(!fog) character_option: vec4<f32>, // rgb: OptionColor 特征色, a: 激活
    @if(organic || tattoo) character_decal: vec4<f32>, // rgb: DecalColor 面妆色, a: 不透明度
    @if(organic || tattoo) character_decal_uv: vec4<f32>, // x: UV multiplier, y: UV offset, z: reversed, w: 贴图存在
    @if(!fog) character_params: vec4<f32>, // x: hair family 用 mask R 通道作明暗细节, y: obj/face 脸部毛发（alpha 整形）, zw: 保留
    // bg 域逐贴图 UV 缩放（仅 Bg 家族非 1）：xy = map0，zw = map1。
    @if(!fog) uv_scale_a: vec4<f32>, // g_ColorUVScale
    @if(!fog) uv_scale_b: vec4<f32>, // g_NormalUVScale
    @if(!fog) uv_scale_c: vec4<f32>, // g_SpecularUVScale
    // iris.shpk 专用（仅 Iris 家族材质非零）：对齐原包 PS6 / PS3 DXBC。
    @if(organic) iris_white_eye: vec4<f32>,  // rgb: g_WhiteEyeColor（眼白乘色）
    @if(organic) iris_ring_color: vec4<f32>, // rgb: 覆写环色(0x58DE06E2)或 OptionColor, a: 启用
    @if(organic) iris_ring_a: vec4<f32>,     // x: g_IrisRingEmissiveIntensity, yz: g_IrisRingUvRadius.xy, w: 左眼 limbal 强度
    @if(organic) iris_ring_b: vec4<f32>,     // xy: g_IrisRingUvFadeWidth.xy, z: 右眼 limbal 强度, w: 材质覆写环色标记
    @if(fog) fog_color: vec4<f32>,
    @if(bg) bg_noise_range: vec4<f32>,
    bg_env_modes: vec4<f32>,
    @if(fog) fog_layer_color: vec4<f32>,
    @if(fog) fog_layer_depth: vec4<f32>,
    @if(fog) fog_layer_scroll: vec4<f32>,
    @if(fog) fog_params: vec4<f32>, // signed density, radial fade start/end, flags (1: vertex alpha, 2: radial fade)

    @if(!fog) cloth_params: vec4<f32>, // sphere layers, character cloth, iris reflection, authored multi-map
    @if(glass) glass_optics: vec4<f32>, // IOR, maximum thickness, glass enabled
    @if(!fog) movement_shaft: vec4<f32>, // movement scale and limit (m), shaft angle floor and near scale
    @if(bg) detail_color_strength: vec4<f32>, // bg.shpk cb0[4] (0xF769298E): layer0 min/max, layer1 min/max
    // x: subshader id (1=transparency, 2=stockings, 3=scroll, 4=reflection, 5=tattoo, 6=occlusion)
    // y: variant/mode (scroll variant / tattoo DecalColorMode / reflection catchlight present)
    // z: scroll catchlight present, w: reserved
    @if(stockings) underlay_tint: vec4<f32>,
    @if(!fog) character_subshader: vec4<f32>,
    @if(scroll) scroll_slot0: vec4<f32>, // scale_u, scale_v, speed_u, speed_v
    @if(scroll) scroll_slot1: vec4<f32>, // scale_u, scale_v, speed_u, speed_v
};

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) texcoord0: vec4<f32>,
    @location(3) bitangent: vec4<f32>,
    @location(4) color: vec4<f32>,
    @location(5) texcoord1: vec4<f32>,
    @location(6) texcoord2: vec2<f32>,
    @location(7) texcoord5: vec4<f32>,
    @location(8) color1: vec4<f32>,
    @location(9) normal1: vec3<f32>,
    @location(10) bitangent1: vec4<f32>,
    @location(11) flow0: vec4<f32>,
    @location(12) flow1: vec4<f32>,
    @location(13) joints: vec2<u32>, // u8×8 打包（低字节在前）：槽位 0..3 在 x，4..7 在 y
    @location(14) weights0: vec4<f32>,
    @location(15) weights1: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @if(full) @location(0) normal: vec3<f32>,
    @location(1) uv0: vec2<f32>,
    @if(full) @location(2) bitangent: vec4<f32>,
    @location(3) color: vec4<f32>,
    @if(!full) @location(4) uv1: vec2<f32>,
    @if(full) @location(4) uv1_texcoord2: vec4<f32>,
    @if(full) @location(5) uv23: vec4<f32>,
    @location(6) @interpolate(flat) modulation: vec4<f32>,
    @if(full) @location(7) world_position: vec3<f32>,
    @if(full) @location(8) model_position: vec4<f32>, // xyz unposed object coordinates, w interpolated wetness
    @if(stockings) @location(9) underlay_frame: vec4<f32>,
    @if(stockings) @location(10) underlay_color: vec4<f32>,
    @if(organic) @location(9) wrinkle_weights: vec4<f32>,
    @if(organic) @location(10) wrinkle_weights_extra: vec2<f32>,
    @if(organic) @location(11) face_paint_uv: vec2<f32>,
    @if(organic) @location(13) strand: vec3<f32>,
    @if(crystal) @location(9) crystal_emission: vec4<f32>,
    @if(crystal) @location(10) crystal_gain: f32,
    @if(water) @location(9) water_column: f32,
    @if(bg) @location(9) normal1: vec3<f32>,
    @if(bg) @location(10) bitangent1: vec4<f32>,
    @if(bg || water || pbr) @location(11) authored_tangent: vec3<f32>,
    @if(debug_view) @location(12) debug_attribute: vec3<f32>,
};

@group(0) @binding(0)
var<uniform> camera: Camera;

@group(1) @binding(0)
var<uniform> material: Material;

struct ColorTableRow {
    diffuse: vec4<f32>,
    specular: vec4<f32>, // alpha: anisotropy
    emissive: vec4<f32>,
    properties: vec4<f32>, // metalness, roughness, gloss and specular strength
    tile: vec4<f32>,
    sheen: vec4<f32>,
    sphere: vec4<f32>, // layer / 255, mask, scroll slot
    tile_matrix: vec4<f32>,
}

@if(reflection) @group(1) @binding(34) var reflection_catchlight: texture_2d<f32>;
@if(!reflection) @group(1) @binding(1) var base_color_texture: texture_2d<f32>;
@if(!shaft && !fog) @group(1) @binding(2) var normal_texture: texture_2d<f32>;
@if(has_mask) @group(1) @binding(3) var mask_texture: texture_2d<f32>;
@if(emission) @group(1) @binding(4) var emissive_texture: texture_2d<f32>;
@if(specular) @group(1) @binding(5) var specular_texture: texture_2d<f32>;
@if(housing) @group(1) @binding(33) var housing_crest: texture_2d<f32>;
@if((bg && !housing) || shaft) @group(1) @binding(6) var secondary_base_texture: texture_2d<f32>;
@if(bg || water) @group(1) @binding(7) var secondary_normal_texture: texture_2d<f32>;
@if(bg) @group(1) @binding(8) var secondary_specular_texture: texture_2d<f32>;
@if(paint || tattoo) @group(1) @binding(9) var face_decal_texture: texture_2d<f32>;
@if(multi) @group(1) @binding(10) var multi_map_texture: texture_2d<f32>;
@if(tile) @group(1) @binding(11) var tile_normal_array: texture_2d_array<f32>;
@if(tile) @group(1) @binding(35) var tile_orb_array: texture_2d_array<f32>;
@if(bg) @group(1) @binding(12) var detail_diffuse_array: texture_2d_array<f32>;
@if(bg) @group(1) @binding(36) var detail_normal_array: texture_2d_array<f32>;
@if(table) struct ColorTableIndex {
    width: u32,
    height: u32,
    rg: array<u32>,
}
@if(table) @group(1) @binding(13) var<storage, read> color_table_index: ColorTableIndex;
@if(crystal) @group(1) @binding(14) var environment_cube: texture_cube<f32>;
@if(table) @group(1) @binding(15) var sphere_array: texture_2d_array<f32>;
@if(pbr) @group(1) @binding(16) var<storage, read> crest_words: array<u32>;
@if(table) @group(1) @binding(17) var<uniform> color_table: array<ColorTableRow, 32>;
@group(1) @binding(18) var linear_repeat: sampler;
@group(1) @binding(19) var linear_clamp: sampler;

@group(1) @binding(22) var base_color_sampler: sampler;

@if(stockings) @group(1) @binding(23) var underlay_base: texture_2d<f32>;
@if(stockings) @group(1) @binding(24) var underlay_normal: texture_2d<f32>;
@if(stockings) @group(1) @binding(25) var underlay_mask: texture_2d<f32>;
@if(organic && !iris) @group(1) @binding(26) var wrinkle_normal: texture_2d<f32>;
@if(organic && !iris) @group(1) @binding(27) var wrinkle_mask: texture_2d<f32>;
@if(water) @group(1) @binding(28) var whitecap_texture: texture_2d<f32>;
@if(toon) @group(1) @binding(29) var toon_ramp: texture_2d<f32>;
@if(scroll) @group(1) @binding(30) var scroll_catchlight: texture_2d<f32>;
@if(auxiliary) @group(1) @binding(31) var aura_auxiliary: texture_2d<f32>;
@if(iris) @group(1) @binding(32) var iris_reflection: texture_2d_array<f32>;

struct SurfaceOverlay {
    aura_params: array<vec4<f32>, 16>,
};

@group(3) @binding(0)
var<uniform> surface_overlay: SurfaceOverlay;

@group(3) @binding(1)
var surface_overlay_texture: texture_2d_array<f32>;

@group(3) @binding(2)
var surface_overlay_sampler: sampler;

@group(3) @binding(3)
var<uniform> aura_separate_slot: vec4<u32>;

struct FragmentOutput {
    @location(0) color: vec4<f32>,
    @location(1) glare_delta: vec4<f32>,
};
