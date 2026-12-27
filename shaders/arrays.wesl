// Model shader module, part of the `package` WESL package
// Compiled for each selected material profile by build.rs.
import package::camera::camera;
import package::bindings::{housing_crest, VertexOutput, base_color_texture, detail_diffuse_array, detail_normal_array, material, linear_repeat, secondary_base_texture, tile_normal_array, tile_orb_array};
import package::surface::{ExtraProperties, resolve_uv};

struct TileArraySample {
    normal: vec3<f32>,
    orb: vec4<f32>,
    orb_alpha: f32,
    normal_weight: f32,
    color_multiplier: f32,
};

struct DetailArraySample {
    diffuse: vec3<f32>,
    normal: vec3<f32>,
    primary_normal: vec3<f32>,
    secondary_normal: vec3<f32>,
    primary_tint: vec3<f32>,
    secondary_tint: vec3<f32>,
    has_primary: f32,
    has_secondary: f32,
    splat_active: f32,
    splat_albedo: vec3<f32>,
    splat_normal: vec3<f32>,
    splat_roughness: f32,
    splat_far_blend: f32,
    splat_macro_strength: f32,
};

fn decode_scaled_array_normal(sampled: vec4<f32>, scale: f32) -> vec3<f32> {
    // Retail character/characterlegacy/bg DXBC reconstructs Z from the unscaled
    // (rg - 0.5) before multiplying XY by tile_alpha or detail_normal_scale.
    let xy = sampled.rg - vec2<f32>(0.5);
    let z = sqrt(max(0.25 - dot(xy, xy), 1.0e-6));
    return normalize(vec3<f32>(xy * scale, z));
}

fn resolve_tile_array(input: VertexOutput, extra: ExtraProperties) -> TileArraySample {
    var out: TileArraySample;
    out.normal = vec3<f32>(0.0, 0.0, 1.0);
    out.orb = vec4<f32>(1.0, 0.5, 1.0, 1.0);
    out.orb_alpha = 1.0;
    out.normal_weight = 0.0;
    out.color_multiplier = 1.0;
    if material.array_params.z <= 0.5 {
        return out;
    }

    @if(tile) {
        let layer_count = max(round(material.array_params.x), 1.0);
        let ramp_layer_a = tile_array_layer(clamp(extra.tile_a.x, 0.0, 1.0) * 64.0, layer_count);
        let ramp_layer_b = tile_array_layer(clamp(extra.tile_b.x, 0.0, 1.0) * 64.0, layer_count);
        let shader_layer = tile_array_layer(material.tile_params.x, layer_count);
        let layer_a = select(shader_layer, ramp_layer_a, extra.flags.x > 0.5);
        let layer_b = select(shader_layer, ramp_layer_b, extra.flags.x > 0.5);
        let shader_alpha = clamp(material.tile_params.y, 0.0, 1.0);
        let tile_alpha_a = select(shader_alpha, max(extra.tile_a.y, 0.0), extra.flags.x > 0.5);
        let tile_alpha_b = select(shader_alpha, max(extra.tile_b.y, 0.0), extra.flags.x > 0.5);
        let orb_alpha_a = clamp(tile_alpha_a, 0.0, 1.0);
        let orb_alpha_b = clamp(tile_alpha_b, 0.0, 1.0);
        let ramp_blend = select(0.0, clamp(extra.tile_blend, 0.0, 1.0), extra.flags.x > 0.5);
        let source_uv = resolve_uv(input, material.uv_sources2.x, material.uv_scroll_masks2.x);
        // Installed character/characterlegacy PS1 uses ColorTable's 2×2 tile_matrix directly
        // (the repeat scale is baked into tile_matrix). Non-ColorTable families (e.g. skin.shpk)
        // scale UV by g_TileScale (`material.tile_params.zw`).
        let tile_uv_scale = select(
            max(abs(material.tile_params.zw), vec2<f32>(0.001)),
            vec2<f32>(1.0),
            extra.flags.w > 0.5,
        );
        let tiled_uv_a = vec2<f32>(
            dot(extra.tile_matrix_a.xy, source_uv),
            dot(extra.tile_matrix_a.zw, source_uv),
        ) * tile_uv_scale;
        let tiled_uv_b = vec2<f32>(
            dot(extra.tile_matrix_b.xy, source_uv),
            dot(extra.tile_matrix_b.zw, source_uv),
        ) * tile_uv_scale;
        let lod_a = exp2(resolve_tile_lod_bias(extra.tile_matrix_a));
        let dx_a = dpdx(tiled_uv_a) * lod_a;
        let dy_a = dpdy(tiled_uv_a) * lod_a;
        let normal_sample_a = textureSampleGrad(tile_normal_array, linear_repeat, tiled_uv_a, i32(layer_a), dx_a, dy_a);
        let orb_sample_a = textureSampleGrad(tile_orb_array, linear_repeat, tiled_uv_a, i32(layer_a), dx_a, dy_a);
        let lod_b = exp2(resolve_tile_lod_bias(extra.tile_matrix_b));
        let dx_b = dpdx(tiled_uv_b) * lod_b;
        let dy_b = dpdy(tiled_uv_b) * lod_b;
        let normal_sample_b = textureSampleGrad(tile_normal_array, linear_repeat, tiled_uv_b, i32(layer_b), dx_b, dy_b);
        let orb_sample_b = textureSampleGrad(tile_orb_array, linear_repeat, tiled_uv_b, i32(layer_b), dx_b, dy_b);
        let decoded_a = decode_scaled_array_normal(normal_sample_a, tile_alpha_a);
        let decoded_b = decode_scaled_array_normal(normal_sample_b, tile_alpha_b);
        // Installed character.shpk PS1 rotates tile normals by the column-normalized
        // tile matrix; characterlegacy.shpk PS1/PS135 keeps them unrotated.
        let is_legacy = material.family_params.x > 0.5;
        let normal_a = select(transform_tile_normal(decoded_a, extra.tile_matrix_a), decoded_a, is_legacy);
        let normal_b = select(transform_tile_normal(decoded_b, extra.tile_matrix_b), decoded_b, is_legacy);
        out.normal = normalize(mix(normal_a, normal_b, ramp_blend));
        let neutral_orb = vec4<f32>(1.0, 0.5, 1.0, 1.0);
        out.orb = mix(
            neutral_orb + orb_alpha_a * (orb_sample_a - neutral_orb),
            neutral_orb + orb_alpha_b * (orb_sample_b - neutral_orb),
            ramp_blend,
        );
        out.orb_alpha = clamp(out.orb.a, 0.0, 1.0);
        out.normal_weight = mix(tile_alpha_a, tile_alpha_b, ramp_blend);
        out.color_multiplier = clamp(out.orb.b, 0.0, 1.0);
    }
    return out;
}

fn transform_tile_normal(normal: vec3<f32>, tile_matrix: vec4<f32>) -> vec3<f32> {
    let axis_u = max(length(tile_matrix.xz), 1.0e-6);
    let axis_v = max(length(tile_matrix.yw), 1.0e-6);
    let normalized_matrix = tile_matrix / vec4<f32>(axis_u, axis_v, axis_u, axis_v);
    return normalize(vec3<f32>(
        dot(normalized_matrix.xy, normal.xy),
        dot(normalized_matrix.zw, normal.xy),
        normal.z,
    ));
}

fn resolve_tile_lod_bias(tile_matrix: vec4<f32>) -> f32 {
    // Installed character/legacy DXBC normalizes these two matrix axes and
    // adds max(log2(minAxis / 128), 0) before g_TileMipBiasOffset.
    let matrix_scale = min(length(tile_matrix.xz), length(tile_matrix.yw)) * 0.0078125;
    let matrix_bias = max(log2(max(matrix_scale, 1.0e-8)), 0.0);
    return clamp(matrix_bias + material.tile_lod_params.x, -16.0, 15.99);
}

fn tile_array_layer(tile_index: f32, layer_count: f32) -> f32 {
    return clamp(floor(max(tile_index, 0.0)), 0.0, layer_count - 1.0);
}

fn neutral_detail_array() -> DetailArraySample {
    var out: DetailArraySample;
    out.diffuse = vec3<f32>(0.5);
    out.normal = vec3<f32>(0.0, 0.0, 1.0);
    out.primary_normal = vec3<f32>(0.0, 0.0, 1.0);
    out.secondary_normal = vec3<f32>(0.0, 0.0, 1.0);
    out.primary_tint = vec3<f32>(1.0);
    out.secondary_tint = vec3<f32>(1.0);
    out.has_primary = 0.0;
    out.has_secondary = 0.0;
    out.splat_active = 0.0;
    out.splat_albedo = vec3<f32>(1.0);
    out.splat_normal = vec3<f32>(0.0, 0.0, 1.0);
    out.splat_roughness = 0.5;
    out.splat_far_blend = 0.0;
    out.splat_macro_strength = 0.0;
    return out;
}

@if(bg) fn resolve_terrain_splat(input: VertexOutput) -> DetailArraySample {
    var out = neutral_detail_array();
    let layer_count = max(u32(round(material.array_params.y)), 1u);
    let splat_count = select(4u, 8u, material.detail_params.w > 4.5);
    let active_layers = min(splat_count, layer_count);
    let tile_uv = input.uv0 * max(abs(material.detail_color_uv_scale.xy), vec2<f32>(0.001));
    // Compute derivatives in uniform control flow before per-layer weight gating.
    let dx = dpdx(tile_uv);
    let dy = dpdy(tile_uv);
    let w_lo = max(input.color, vec4<f32>(0.0));
    let w_hi = select(vec4<f32>(0.0), max(input.uv23, vec4<f32>(0.0)), splat_count > 4u);
    let normal_scale = clamp(material.shader_params.z, 0.0, 4.0);

    var albedo_acc = vec3<f32>(0.0);
    var normal_acc = vec3<f32>(0.0);
    var rough_acc = 0.0;
    var w_total = 0.0;

    for (var k = 0u; k < active_layers; k++) {
        let wk = select(w_hi[k - 4u], w_lo[k], k < 4u);
        if wk <= 1e-4 {
            continue;
        }
        let col = textureSampleGrad(detail_diffuse_array, linear_repeat, tile_uv, i32(k), dx, dy);
        let nrm = textureSampleGrad(detail_normal_array, linear_repeat, tile_uv, i32(k), dx, dy);
        // Height-modulated splat weight (normal.a carries layer height; neutral 1.0 gives linear blend).
        let eff = wk * (0.25 + 0.75 * saturate(nrm.a));
        albedo_acc += col.rgb * eff;
        normal_acc += decode_scaled_array_normal(nrm, normal_scale) * eff;
        rough_acc += clamp(nrm.b, 0.08, 1.0) * eff;
        w_total += eff;
    }

    if w_total <= 1e-5 {
        let col0 = textureSampleGrad(detail_diffuse_array, linear_repeat, tile_uv, 0, dx, dy);
        let nrm0 = textureSampleGrad(detail_normal_array, linear_repeat, tile_uv, 0, dx, dy);
        albedo_acc = col0.rgb;
        normal_acc = decode_scaled_array_normal(nrm0, normal_scale);
        rough_acc = clamp(nrm0.b, 0.08, 1.0);
        w_total = 1.0;
    }

    let depth = distance(camera.camera_position.xyz, input.world_position);
    let far_near = material.detail_color_uv_scale.z;
    let far_far = max(material.detail_color_uv_scale.w, far_near + 0.001);
    let far_t = smoothstep(far_near, far_far, depth);
    let n_len_sq = dot(normal_acc, normal_acc);

    out.splat_active = 1.0;
    out.splat_albedo = albedo_acc / w_total;
    out.splat_normal = select(vec3<f32>(0.0, 0.0, 1.0), normal_acc * inverseSqrt(max(n_len_sq, 1e-8)), n_len_sq > 1e-8);
    out.splat_roughness = clamp(rough_acc / w_total, 0.08, 1.0);
    out.splat_far_blend = far_t;
    out.splat_macro_strength = clamp(material.detail_color_strength.x, 0.0, 1.0);
    out.has_primary = 1.0;
    return out;
}

@if(bg) fn resolve_detail_array(input: VertexOutput) -> DetailArraySample {
    var out = neutral_detail_array();
    if material.array_params.w <= 0.5 {
        return out;
    }
    if material.detail_params.w > 0.5 {
        return resolve_terrain_splat(input);
    }

    let layer_count = max(round(material.array_params.y), 1.0);
    // Installed bg.shpk PS972/974/976 uses round_z (trunc) on g_DetailID / g_MultiDetailID,
    // and gates each layer on ID != 0.
    let detail_layer = clamp(trunc(max(material.detail_params.x, 0.0)), 0.0, layer_count - 1.0);
    let multi_layer = clamp(trunc(max(material.detail_params.y, 0.0)), 0.0, layer_count - 1.0);
    let has_primary = abs(material.detail_params.x) > 0.5;
    let has_secondary = material.secondary_map_params.w > 0.5 && abs(material.detail_params.y) > 0.5;

    // bg.shpk scales detail UVs by base texture dimensions / 256 and normal UV scale,
    // and samples the 2D arrays with mip bias +1.0 (gradient scale 2.0).
    let base0_scale = vec2<f32>(textureDimensions(base_color_texture)) * 0.00390625;
    @if(housing) let base1_scale = vec2<f32>(textureDimensions(housing_crest)) * 0.00390625;
    @if(!housing) let base1_scale = vec2<f32>(textureDimensions(secondary_base_texture)) * 0.00390625;
    let uv0_scaled = resolve_uv(input, material.uv_sources0.y, material.uv_scroll_masks0.y)
        * material.uv_scale_b.xy;
    let uv1_scaled = resolve_uv(input, material.uv_sources2.y, material.uv_scroll_masks2.y)
        * material.uv_scale_b.zw;

    let detail_diffuse_uv = uv0_scaled * max(abs(material.detail_color_uv_scale.xy), vec2<f32>(0.001)) * base0_scale;
    let detail_diffuse = textureSampleGrad(detail_diffuse_array, linear_repeat, detail_diffuse_uv, i32(detail_layer), dpdx(detail_diffuse_uv) * 2., dpdy(detail_diffuse_uv) * 2.).rgb;
    let multi_diffuse_uv = uv1_scaled * max(abs(material.detail_color_uv_scale.zw), vec2<f32>(0.001)) * base1_scale;
    let multi_diffuse = textureSampleGrad(detail_diffuse_array, linear_repeat, multi_diffuse_uv, i32(multi_layer), dpdx(multi_diffuse_uv) * 2., dpdy(multi_diffuse_uv) * 2.).rgb;
    let detail_normal_uv = uv0_scaled * max(abs(material.detail_normal_uv_scale.xy), vec2<f32>(0.001)) * base0_scale;
    let detail_normal_sample = textureSampleGrad(detail_normal_array, linear_repeat, detail_normal_uv, i32(detail_layer), dpdx(detail_normal_uv) * 2., dpdy(detail_normal_uv) * 2.);
    let multi_normal_uv = uv1_scaled * max(abs(material.detail_normal_uv_scale.zw), vec2<f32>(0.001)) * base1_scale;
    let multi_normal_sample = textureSampleGrad(detail_normal_array, linear_repeat, multi_normal_uv, i32(multi_layer), dpdx(multi_normal_uv) * 2., dpdy(multi_normal_uv) * 2.);

    // Installed bg.shpk PS972/974/976 fades detail over 0..50 m: 1 - saturate(dist * 0.02).
    let fade = 1.0 - clamp(distance(camera.camera_position.xyz, input.world_position) * 0.02, 0.0, 1.0);
    let scaled_detail_normal = decode_scaled_array_normal(
        detail_normal_sample,
        fade * clamp(material.shader_params.z, 0.0, 4.0),
    );
    let scaled_multi_normal = decode_scaled_array_normal(
        multi_normal_sample,
        fade * clamp(material.shader_params.w, 0.0, 4.0),
    );

    // bg.shpk samples detail color array blue channel (`t4.zxyw`), multiplies by
    // fade * cb0[4] (0xF769298E), and lerps between 1 and g_DetailColor in gamma-2 space.
    let mask0 = detail_diffuse.b * fade * clamp(material.detail_color_strength.x, 0.0, 4.0);
    let mask1 = multi_diffuse.b * fade * clamp(material.detail_color_strength.z, 0.0, 4.0);
    let gamma_tint0 = max(mix(vec3<f32>(1.0), material.detail_color.rgb, mask0), vec3<f32>(0.0));
    let gamma_tint1 = max(mix(vec3<f32>(1.0), material.multi_detail_color.rgb, mask1), vec3<f32>(0.0));

    let multi_blend = select(0.0, clamp(input.color.a, 0.0, 1.0), material.detail_params.z > 0.5);
    out.diffuse = mix(detail_diffuse, multi_diffuse, multi_blend);
    out.normal = normalize(mix(scaled_detail_normal, scaled_multi_normal, multi_blend));
    out.primary_normal = select(vec3<f32>(0.0, 0.0, 1.0), scaled_detail_normal, has_primary);
    out.secondary_normal = select(vec3<f32>(0.0, 0.0, 1.0), scaled_multi_normal, has_secondary);
    out.primary_tint = select(vec3<f32>(1.0), gamma_tint0 * gamma_tint0, has_primary);
    out.secondary_tint = select(vec3<f32>(1.0), gamma_tint1 * gamma_tint1, has_secondary);
    out.has_primary = select(0.0, 1.0, has_primary);
    out.has_secondary = select(0.0, 1.0, has_secondary);
    return out;
}

@if(!bg) fn resolve_detail_array(input: VertexOutput) -> DetailArraySample { return neutral_detail_array(); }
