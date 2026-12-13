import package::bg_noise::{bg_noise_uv, bg_noise_color, bg_noise_normal};
import package::crest::sample_equipment_crest;
// Model shader module, part of the `package` WESL package
// (compiled to OUT_DIR/model.wgsl by the build script).
import package::alpha::{resolve_material_alpha};
import package::arrays::{DetailArraySample, TileArraySample};
import package::bindings::{VertexOutput, base_color_sampler, base_color_texture, camera, color_table_index_texture, colorset_diffuse_texture, face_decal_sampler, index_sampler, mask_sampler, mask_texture, material, material_properties_sampler, material_properties_texture, multi_map_sampler, multi_map_texture, normal_sampler, normal_texture, sheen_properties_texture, sheen_sampler, sphere_pixels, sphere_properties_texture, sphere_sampler, surface_overlay_sampler, surface_overlay_texture, tile_matrix_texture, tile_properties_texture, tile_sampler};
import package::color_table::{load_packed_material_properties, load_packed_sheen, load_packed_specular, load_packed_sphere, load_packed_tile_matrix, load_packed_tile_properties, sample_color_table_base, sample_color_table_emissive, sample_color_table_specular};
import package::crystal::{crystal_base_color, crystal_normal};
import package::shading::{orient_geometric_normal_toward_viewer, resolve_character_family_base, resolve_emissive, resolve_lightshaft_color, resolve_shader_diffuse_tint, resolve_view_direction};

struct SurfacePassFlags {
    is_lightshaft: bool,
    is_crest_fallback: bool,
    is_mask: bool,
    is_glass: bool,
    uses_alpha: bool,
};

fn resolve_surface_pass_flags() -> SurfacePassFlags {
    var out: SurfacePassFlags;
    out.is_lightshaft = material.draw_role_params.x > 0.5 || material.movement_shaft.w >= 0.0;
    out.is_crest_fallback = material.draw_role_params.y > 0.5;
    out.is_mask = material.render.z > 0.5 && material.render.z < 1.5;
    let is_blend = material.alpha_policy_params.w > 0.5 && material.alpha_policy_params.w < 1.5;
    out.is_glass = material.alpha_policy_params.w > 1.5;
    out.uses_alpha = out.is_mask
        || is_blend
        || out.is_glass
        || out.is_lightshaft
        || out.is_crest_fallback
        || material.render.x > 0.5;
    return out;
}

struct SurfaceSamples {
    primary_noise_normal: vec3<f32>,
    secondary_noise_normal: vec3<f32>,
    base: vec4<f32>,
    secondary_base: vec4<f32>,
    normal: vec4<f32>,
    secondary_normal: vec4<f32>,
    specular: vec4<f32>,
    secondary_specular: vec3<f32>,
    emissive: vec3<f32>,
    mask: vec3<f32>,
    properties: vec4<f32>,
    secondary_blend: f32,
};

struct ColorTableBlend {
    weight: f32,
}

fn resolve_color_table_blend(
    input: VertexOutput,
    normal_sample: vec4<f32>,
) -> ColorTableBlend {
    var out: ColorTableBlend;
    out.weight = 0.0;
    if material.tile_lod_params.y <= 0.5 && material.tile_lod_params.w <= 0.5 {
        return out;
    }

    var source_blend = 0.0;
    if material.tile_lod_params.w > 0.5 {
        let tile_uv = resolve_uv(input, material.uv_sources2.x, material.uv_scroll_masks2.x);
        source_blend = load_packed_tile_properties(tile_uv, 0u).z;
    } else {
        let index_uv = resolve_uv(input, material.uv_sources3.x, material.uv_scroll_masks3.x);
        source_blend = textureSampleLevel(color_table_index_texture, index_sampler, index_uv, 0.0).g;
    }
    let base_weight = 1.0 - clamp(source_blend, 0.0, 1.0);
    out.weight = base_weight;
    if material.tile_lod_params.z <= 0.5 {
        return out;
    }

    let specular_uv = resolve_uv(input, material.uv_sources1.y, material.uv_scroll_masks1.y);
    // The installed shaping sample reads texel column 4, component W. Meddle's
    // ColorTable layout identifies that channel as A-row anisotropy.
    let shaping_anisotropy = max(load_packed_specular(specular_uv, 0u).a, 0.0);
    if shaping_anisotropy <= 0.0001 {
        return out;
    }

    let primary_world = resolve_blend_primary_world_normal(input, normal_sample);
    let view = resolve_view_direction(input.world_position);
    let view_term = clamp(1.0 - abs(dot(primary_world, view)), 0.0, 1.0);
    out.weight = clamp(
        (1.0 - pow(view_term, 1.0 / shaping_anisotropy)) * base_weight,
        0.0,
        1.0,
    );
    return out;
}

fn resolve_blend_primary_world_normal(
    input: VertexOutput,
    normal_sample: vec4<f32>,
) -> vec3<f32> {
    let view = resolve_view_direction(input.world_position);
    let geometric = orient_geometric_normal_toward_viewer(input.normal, view);
    if material.params.z <= 0.5 || dot(input.bitangent.xyz, input.bitangent.xyz) <= 0.0001 {
        return geometric;
    }
    let bitangent = normalize(input.bitangent.xyz);
    let tangent_sign = select(1.0, -1.0, input.bitangent.w < 0.0);
    let tangent = normalize(cross(bitangent, geometric)) * tangent_sign;
    let sampled = decode_normal(normal_sample);
    let scale = clamp(material.shader_params.x, 0.0, 4.0);
    let mapped = normalize(vec3<f32>(
        sampled.x * scale,
        sampled.y * scale * camera.options.y,
        sampled.z,
    ));
    return normalize(tangent * mapped.x + bitangent * mapped.y + geometric * mapped.z);
}

// The four-tap water PS combines two XY pairs at distinct scales and clocks.
fn water_wave_sample(input: VertexOutput) -> vec4<f32> {
    let uv = select(input.world_position.xz * material.water_flow.w, input.uv0, material.water_flow.z > 0.5);
    let phase = fract(camera.options.z * material.water_wave.xy);
    var slope: vec2<f32>;
    if material.water_flow.z > 0.5 {
        let coord = uv.xyxy * material.water_wave_scale
            - vec4<f32>(0., material.water_flow.x, 0., material.water_flow.y) * phase.x;
        slope = textureSample(normal_texture, normal_sampler, coord.xy).rg
            + textureSample(normal_texture, normal_sampler, coord.zw).rg - 1.;
    } else {
        slope = textureSample(normal_texture, normal_sampler, uv * 4. + vec2<f32>(phase.x, 0.)).rg
            + textureSample(normal_texture, normal_sampler, uv * 2. + vec2<f32>(0., phase.x)).rg - 1.;
        if material.water_wave.w > 0.5 {
            let second = textureSample(sheen_properties_texture, sheen_sampler, uv + phase.y).rg
                + textureSample(sheen_properties_texture, sheen_sampler, uv * 2. + vec2<f32>(phase.y, 0.)).rg - 1.;
            slope = slope * material.shader_params.x + second * material.water_wave.z;
        } else {
            slope *= material.shader_params.x;
        }
    }
    if material.water_flow.z > 0.5 { slope *= material.shader_params.x; }
    return vec4<f32>(normalize(vec3<f32>(slope, sqrt(max(1. - dot(slope, slope), 0.01)))).xy * 0.5 + 0.5, 1., 1.);
}

fn resolve_surface_samples(input: VertexOutput, color_table_weight: f32) -> SurfaceSamples {
    // bg 域逐贴图 UV 缩放（uv_scale_* 仅 Bg 家族非 1；其余家族直乘 1 无操作）。
    let base_uv = resolve_uv(input, material.uv_sources0.x, material.uv_scroll_masks0.x)
        * material.uv_scale_a.xy * select(vec2<f32>(1.), material.uv_scale_b.xy, material.bg_env_modes.x > 0.);
    let normal_uv = resolve_uv(input, material.uv_sources0.y, material.uv_scroll_masks0.y)
        * material.uv_scale_b.xy;
    var secondary_base_uv = resolve_uv(input, material.uv_sources2.x, material.uv_scroll_masks2.x)
        * material.uv_scale_a.zw * select(vec2<f32>(1.), material.uv_scale_b.zw, material.bg_env_modes.x > 0.);
    if material.draw_role_params.w > 1.5 {
        secondary_base_uv = input.uv1_texcoord2.xy * material.uv_scale_a.zw;
    }
    let secondary_normal_uv = resolve_uv(input, material.uv_sources2.y, material.uv_scroll_masks2.y)
        * material.uv_scale_b.zw;
    let secondary_specular_uv = resolve_uv(input, material.uv_sources2.z, material.uv_scroll_masks2.z)
        * material.uv_scale_c.zw;
    let mask_uv = resolve_uv(input, material.uv_sources0.z, material.uv_scroll_masks0.z);
    let specular_uv = resolve_uv(input, material.uv_sources1.y, material.uv_scroll_masks1.y)
        * material.uv_scale_c.xy;
    let emissive_uv = resolve_uv(input, material.uv_sources1.z, material.uv_scroll_masks1.z);
    let material_properties_uv = resolve_uv(input, material.uv_sources1.w, material.uv_scroll_masks1.w);
    let mip_bias = resolve_texture_mip_bias();

    var out: SurfaceSamples;
    out.normal = textureSampleBias(normal_texture, normal_sampler, normal_uv, mip_bias);
    if material.feature_params.y > 0.5 && material.params.z > 0.5 {
        out.normal = water_wave_sample(input);
    }
    out.secondary_normal = textureSample(
        sheen_properties_texture,
        sheen_sampler,
        secondary_normal_uv,
    );
    if material.skin_optics.z > 0.5 {
        let mask = textureSampleLevel(multi_map_texture, multi_map_sampler, input.uv0, 0.) * input.flow0;
        let n2 = textureSampleLevel(sheen_properties_texture, sheen_sampler, input.uv0, 0.);
        let extra = n2.ba * input.flow1.xy;
        let w = saturate(max(max(mask.x, mask.y), max(max(mask.z, mask.w), max(extra.x, extra.y))));
        let detail = decode_normal(n2);
        let weighted = normalize(vec3<f32>(detail.xy * w, max(detail.z, 0.001)));
        let blended = normalize(mix(decode_normal(out.normal), weighted, w));
        out.normal = select(out.normal, vec4<f32>(blended.xy * 0.5 + 0.5, out.normal.ba), w > 0.);
    }
    out.secondary_blend = clamp(input.color.a, 0.0, 1.0) * material.secondary_map_params.w;
    if material.secondary_map_params.w > 0.5 {
        if material.bg_alpha_multi.z > 2.5 {
            // bguvscroll PS5 + VS7 (AlphaMulti3): secondary_blend comes from un-scrolled UV1 normal alpha.
            let un_scrolled_normal_uv = input.uv1_texcoord2.xy * material.uv_scale_b.zw;
            out.secondary_blend = saturate(textureSample(
                sheen_properties_texture,
                sheen_sampler,
                un_scrolled_normal_uv,
            ).a);
        } else if material.bg_alpha_multi.z > 1.5 {
            // bguvscroll PS4 (AlphaMulti2): secondary_blend comes from scrolled secondary normal alpha.
            out.secondary_blend = saturate(out.secondary_normal.a);
        } else if material.bg_alpha_multi.z > 0.5 {
            // BG PS7 (AlphaMulti) uses both normal-map alphas and a signed COLOR0.a offset.
            let edge = input.color.a * 2.0 - 1.0;
            let normal_alpha = mix(out.normal.a, out.secondary_normal.a, material.bg_alpha_multi.y);
            out.secondary_blend = saturate(normal_alpha
                + sign(edge) * saturate(abs(edge) - material.bg_alpha_multi.x) * material.bg_alpha_multi.w);
        }
    }
    out.specular = sample_color_table_specular(specular_uv, color_table_weight);
    out.secondary_specular = textureSample(
        sphere_properties_texture,
        sphere_sampler,
        secondary_specular_uv,
    ).rgb;
    let effective_specular_sample = mix(
        out.specular.rgb,
        out.secondary_specular,
        out.secondary_blend * material.secondary_map_params.z,
    );
    out.mask = resolve_mask(mask_uv);
    out.properties = resolve_material_properties(material_properties_uv, out.mask, color_table_weight);
    let has_bg_specular = material.properties.y > 0.5 || material.secondary_map_params.z > 0.5;
    if material.feature_params.w > 0.5 && has_bg_specular {
        out.properties.x = effective_specular_sample.b;
        out.properties.y = effective_specular_sample.g;
    }
    out.base = sample_color_table_base(base_uv, mip_bias, color_table_weight);
    out.secondary_base = textureSample(
        tile_properties_texture,
        tile_sampler,
        secondary_base_uv,
    );
    let layers = u32(material.bg_env_modes.x);
    let depth = dot(camera.camera_position.xyz - input.world_position, camera.view_dir.xyz);
    if (layers & 1u) != 0u {
        let uv = bg_noise_uv(normal_uv, depth, material.bg_noise_range.xy);
        out.base = bg_noise_color(base_color_texture, base_color_sampler, uv, out.base);
        out.primary_noise_normal = bg_noise_normal(normal_texture, normal_sampler, uv,
            out.normal.rg, material.shader_params.x);
    }
    if (layers & 2u) != 0u && material.secondary_map_params.w > 0.5 {
        let uv = bg_noise_uv(secondary_normal_uv, depth, material.bg_noise_range.zw);
        out.secondary_base = bg_noise_color(tile_properties_texture, tile_sampler, uv, out.secondary_base);
        out.secondary_noise_normal = bg_noise_normal(sheen_properties_texture, sheen_sampler, uv,
            out.secondary_normal.rg, material.shader_params.y);
    }
    out.emissive = sample_color_table_emissive(emissive_uv, color_table_weight);
    return out;
}

struct SurfaceState {
    base: vec3<f32>,
    normal: vec3<f32>,
    mask: vec3<f32>,
    properties: vec4<f32>,
    material_specular: vec3<f32>,
    bg_specular_weight: vec3<f32>,
    tile_specular_scale: f32,
    anisotropy: f32,
    emissive: vec3<f32>,
    emissive_texture_term: vec3<f32>,
    color_table_emissive: vec3<f32>,
    lightshaft: vec4<f32>,
    alpha: f32,
    ring_emission: vec3<f32>,
    stocking_blend: f32,
    occlusion_mult: vec3<f32>,
    water_foam: f32,
    water_surface_alpha: f32,
};

// Reoriented Normal Mapping (RNM), verified against character.shpk PS1 and bg.shpk PS972/974/976.
fn blend_rnm_normal(base: vec3<f32>, detail: vec3<f32>) -> vec3<f32> {
    let t = base + vec3<f32>(0.0, 0.0, 1.0);
    let u = vec3<f32>(-detail.x, -detail.y, detail.z);
    return normalize(t * (dot(t, u) / max(t.z, 1.0e-5)) - u);
}

// Legacy tile normal overlay (DXBC swapc), verified against characterlegacy.shpk PS1/PS135.
fn blend_legacy_tile_normal(base: vec3<f32>, tile: vec3<f32>) -> vec3<f32> {
    let s = select(vec3<f32>(1.0), vec3<f32>(-1.0), base > vec3<f32>(0.0));
    let blended = (vec3<f32>(1.0) - abs(base)) * (tile + s) - s;
    let len_sq = dot(blended, blended);
    return select(base, blended * inverseSqrt(max(len_sq, 1.0e-8)), len_sq > 1.0e-8);
}

// W3C Soft Light roughness modulation, verified against character.shpk PS1 (tile ORB.g).
fn soft_light_roughness(base_r: f32, tile_g: f32) -> f32 {
    let r = clamp(base_r, 0.0, 1.0);
    let g = clamp(tile_g, 0.0, 1.0);
    let low = 2.0 * r * g + r * r * (1.0 - 2.0 * g);
    let high = 2.0 * r * (1.0 - g) + sqrt(r) * (2.0 * g - 1.0);
    return clamp(select(high, low, g <= 0.5), 0.0, 1.0);
}

fn sample_sphere_wrap_linear(uv: vec2<f32>, layer: f32) -> vec3<f32> {
    let layers = u32(material.cloth_params.x);
    let width = u32(material.cloth_params.w);
    if layers == 0u || width == 0u {
        return vec3<f32>(1.0);
    }
    let height = arrayLength(&sphere_pixels) / (width * layers);
    if height == 0u {
        return vec3<f32>(1.0);
    }
    let wrapped = fract(uv);
    let pixel = wrapped * vec2<f32>(f32(width), f32(height)) - vec2<f32>(0.5);
    let base_i = vec2<i32>(floor(pixel));
    let w_i = i32(width);
    let h_i = i32(height);
    let lo_x = u32(((base_i.x % w_i) + w_i) % w_i);
    let lo_y = u32(((base_i.y % h_i) + h_i) % h_i);
    let hi_x = (lo_x + 1u) % width;
    let hi_y = (lo_y + 1u) % height;
    let start = u32(clamp(round(layer), 0.0, f32(layers - 1u))) * width * height;
    let a = unpack4x8unorm(sphere_pixels[start + lo_y * width + lo_x]).rgb;
    let b = unpack4x8unorm(sphere_pixels[start + lo_y * width + hi_x]).rgb;
    let c = unpack4x8unorm(sphere_pixels[start + hi_y * width + lo_x]).rgb;
    let d = unpack4x8unorm(sphere_pixels[start + hi_y * width + hi_x]).rgb;
    let f = fract(pixel);
    let srgb = mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
    return srgb * srgb;
}

fn sample_character_scroll_layer(uv: vec2<f32>, use_catchlight: bool, sphere_layer: f32) -> vec3<f32> {
    if use_catchlight && material.character_subshader.z > 0.5 {
        return textureSampleLevel(multi_map_texture, multi_map_sampler, uv, 0.0).rgb;
    }
    if material.cloth_params.x > 0.0 {
        return sample_sphere_wrap_linear(uv, sphere_layer);
    }
    return vec3<f32>(1.0);
}

// river.shpk VS1 + PS6: COLOR0 weights G/R/B from three independently
// scaled whitecap lookups. TEXCOORD2.xy supplies only the blue layer.
fn river_whitecap_weight(input: VertexOutput, world_normal: vec3<f32>) -> f32 {
    let scales = material.whitecap_layers[0];
    let extra = material.whitecap_layers[1];
    let phase = fract(extra.z * camera.options.z);
    let scroll = material.whitecap_layers[2].xyz * phase;
    let view_xz = vec2<f32>(dot(camera.view_right.xyz, world_normal), dot(camera.view_dir.xyz, world_normal));
    let distortion = length(view_xz);
    let a = input.uv23.xy * scales.xy - vec2<f32>(0.0, scroll.x) + distortion * vec2<f32>(0.01, 0.02);
    let b = input.uv23.zw * scales.zw - vec2<f32>(0.0, scroll.y) + distortion * vec2<f32>(0.02, 0.04);
    let c = input.uv1_texcoord2.zw * extra.xy - vec2<f32>(0.0, scroll.z) + vec2<f32>(0.1 * distortion);
    let layers = vec3<f32>(
        textureSample(mask_texture, mask_sampler, a).g,
        textureSample(mask_texture, mask_sampler, b).r,
        textureSample(mask_texture, mask_sampler, c).b,
    );
    return clamp(dot(layers, input.color.rgb), 0.0, 1.0);
}

// bg.shpk reserves GBuffer1.x = 1 for separately encoded RGB specular.
fn bg_specular_weight(tint: vec3<f32>, mask: f32, emitting: bool) -> vec3<f32> {
    if all(tint == tint.rrr) {
        let gray = mask * saturate(tint.r);
        return vec3<f32>(select(gray, gray * (254.0 / 255.0), emitting));
    }
    // When emission takes the RGB slot, only the GBuffer1 coefficient survives.
    if emitting { return vec3<f32>(1.0); }
    let encoded = mask * tint;
    return saturate(encoded * encoded);
}

fn resolve_surface_state(
    input: VertexOutput,
    pass_flags: SurfacePassFlags,
    samples: SurfaceSamples,
    tile_array: TileArraySample,
    detail_array: DetailArraySample,
    extra: ExtraProperties,
) -> SurfaceState {
    var out: SurfaceState;
    out.stocking_blend = 1.0;
    out.occlusion_mult = vec3<f32>(1.0);
    let subshader = u32(round(material.character_subshader.x));
    out.normal = resolve_normal(
        input,
        samples,
        samples.secondary_blend,
        tile_array,
        detail_array,
    );
    out.mask = samples.mask;
    out.properties = samples.properties;
    // Modern character.shpk PS1 modulates roughness via W3C Soft Light with tile ORB.g.
    if material.array_params.z > 0.5 && material.family_params.x <= 0.5 && tile_array.normal_weight > 0.001 {
        out.properties.y = soft_light_roughness(out.properties.y, tile_array.orb.g);
    }
    out.tile_specular_scale = select(1.0, clamp(tile_array.orb.a, 0.0, 2.0), material.array_params.z > 0.5);
    var primary_texture = select(vec3<f32>(1.0), samples.base.rgb, material.params.x > 0.5);
    if material.crystal_params.x != 0.0 {
        primary_texture = crystal_base_color(primary_texture, resolve_view_direction(input.world_position),
            crystal_normal(input, samples.normal.rg), material.crystal_params.x, camera.env_rotation);
    }
    let primary_diffuse = primary_texture * detail_array.primary_tint;
    let secondary_diffuse = samples.secondary_base.rgb * detail_array.secondary_tint;
    let secondary_color_weight = samples.secondary_blend * material.secondary_map_params.x;
    let scroll_texture_mix = mix(
        primary_diffuse * material.shader_diffuse_color.rgb,
        secondary_diffuse * material.shader_multi_diffuse_color.rgb,
        secondary_color_weight,
    );
    let texture_mix = select(
        primary_diffuse,
        scroll_texture_mix,
        material.secondary_map_params.w > 0.5,
    );
    let primary_alpha = select(1.0, samples.base.a, material.params.x > 0.5);
    let base_texture_alpha = mix(primary_alpha, samples.secondary_base.a, secondary_color_weight);
    out.lightshaft = resolve_lightshaft_color(
        samples.base.rgb,
        samples.secondary_base.rgb,
        input.color,
    );

    let primary_specular = select(
        material.specular_color.rgb,
        samples.specular.rgb,
        material.properties.y > 0.5,
    );
    let generic_material_specular = mix(
        primary_specular,
        samples.secondary_specular,
        samples.secondary_blend * material.secondary_map_params.z,
    );
    out.material_specular = select(
        generic_material_specular,
        material.specular_color.rgb,
        material.feature_params.w > 0.5,
    );
    out.anisotropy = select(
        0.0,
        clamp(samples.specular.a, 0.0, 1.0),
        material.sheen_sphere_params.z > 0.5,
    );

    let shader_tint = resolve_shader_diffuse_tint();
    let generic_base = material.diffuse_color.rgb
        * texture_mix
        * shader_tint
        * tile_array.color_multiplier;
    let scroll_base = texture_mix;
    let family_base = select(
        generic_base,
        scroll_base,
        material.secondary_map_params.w > 0.5,
    );
    out.base = family_base;
    var water_coverage = 1.;
    if material.feature_params.y > 0.5 {
        let view = resolve_view_direction(input.world_position);
        let column = max(input.flow1.w, 0.);
        let path = column / max(abs(view.y), 0.12);
        var depth = max(distance(camera.camera_position.xyz, input.world_position) - material.water_optics.w, 0.);
        if material.water_optics.x > 0.5 {
            depth = path;
            if material.water_optics.x > 1.5 { depth += column; }
        }
        // Normalize extinction by hue so high-dynamic-range authored colors stay intact.
        let deep = max(material.water_deep_color.rgb, vec3<f32>(0.));
        let peak = max(max(deep.r, deep.g), max(deep.b, 0.001));
        let extinction = vec3<f32>(1.5) - 0.5 * deep / peak;
        let water_absorption = 1. - exp(-material.water_optics.y * depth * extinction);
        out.base = mix(material.water_refraction_color.rgb, material.water_deep_color.rgb, water_absorption);
        water_coverage = 1. - exp(-path * material.water_deep_color.a);
        out.properties = vec4<f32>(0., 0.18, 0., 1.);
        out.material_specular = vec3<f32>(0.25);
    }
    if material.skin_optics.x > 0.5 {
        let lip = select(0., clamp(samples.normal.a * material.character_lip.a, 0., 1.), material.params.z > 0.5);
        out.properties.y *= mix(1., material.skin_optics.y, lip);
    }
    var foam = 0.;
    if material.whitecap_layers[1].w > 1.5 {
        // Water PS16 samples the red and green crest layers at two warped coordinates.
        let controls = material.whitecap_layers[0];
        let uv = input.world_position.xz * controls.x;
        let noise_uv = uv + fract(camera.options.z * controls.y * 0.01);
        let noise = textureSample(normal_texture, normal_sampler, noise_uv).rg * 2. - 1.;
        let offsets = material.whitecap_layers[1].xy;
        let crests = textureSample(mask_texture, mask_sampler, uv + noise * offsets.x).r
            + textureSample(mask_texture, mask_sampler, uv + noise.yx * offsets.y).g;
        let shore = clamp(1. - max(input.flow1.w, 0.) * controls.z, 0., 1.);
        let weight = clamp(max(input.color.r, shore * input.color.b), 0., 1.);
        foam = clamp(crests, 0., 1.) * weight * clamp(material.water_whitecap_color.a, 0., 1.);
    } else if material.whitecap_layers[1].w > 0.5 {
        foam = river_whitecap_weight(input, out.normal);
    }
    if material.whitecap_layers[1].w > 0.5 {
        out.base = mix(out.base, material.water_whitecap_color.rgb, foam);
    }
    var ring_emission = vec3<f32>(0.0);
    out.base = resolve_character_family_base(input, out.base, samples, &ring_emission);
    out.ring_emission = ring_emission;
    if material.multi_specular_vertex_mode.w > 0.5 {
        out.base *= input.color.g;
        out.material_specular *= input.color.b;
    } else if material.multi_specular_vertex_mode.w < 0.0 {
        out.base *= input.color.rgb;
    }

    if material.draw_role_params.w > 0.5 {
        var uv = input.uv1_texcoord2.xy;
        var crest = samples.secondary_base;
        if material.draw_role_params.w > 1.5 {
            uv *= material.uv_scale_a.zw;
        } else {
            crest = sample_equipment_crest(uv);
        }
        let has_uv_span = any(fwidth(uv) > vec2<f32>(0.));
        let inside = all(uv >= vec2<f32>(0.)) && all(uv <= vec2<f32>(1.)) && has_uv_span;
        let weight = select(1., saturate(input.color.a), material.draw_role_params.w > 1.5);
        out.base = mix(out.base, crest.rgb, select(0., crest.a * weight, inside));
    }
    let opacity_vertex_alpha = select(
        input.color.a,
        1.0,
        material.secondary_map_params.w > 0.5,
    );
    let surface_alpha = resolve_material_alpha(
        opacity_vertex_alpha,
        base_texture_alpha,
        samples.normal.b,
        samples.normal.a,
        pass_flags.is_lightshaft,
        pass_flags.is_crest_fallback,
    );
    out.alpha = select(surface_alpha, out.lightshaft.a, pass_flags.is_lightshaft);
    out.water_foam = foam;
    out.water_surface_alpha = surface_alpha;
    if material.feature_params.y > 0.5 {
        out.alpha *= max(water_coverage, foam);
    }
    out.emissive = resolve_emissive(samples.emissive, out.base, samples.normal.a);
    if material.crystal_params.y > 0.5 {
        // crystal PS writes sqrt(mixedBase² * emissiveRGB * instanceWeight * specular.a)
        // to the deferred emission target. An un-authored emissive stays dark.
        let emission = mix(material.shader_emissive_color.rgb, input.flow0.rgb, input.flow0.w);
        out.emissive = select(vec3<f32>(0.), primary_texture * primary_texture * emission * input.flow1.x * samples.specular.a,
            any(material.shader_emissive_color.rgb > vec3<f32>(0.)));
    }
    out.bg_specular_weight = vec3<f32>(1.0);
    if material.bg_specular_glare.w >= 0.0 {
        let blend = samples.secondary_blend;
        let base_emission = primary_texture * material.shader_emissive_color.rgb;
        // Single-map BG programs mask emission with specular alpha. In the
        // two-color-map programs each layer supplies its own emissive color.
        let spec_alpha = select(1.0, samples.specular.a, material.properties.y > 0.5);
        out.emissive = mix(base_emission * select(spec_alpha, 1.0, material.secondary_map_params.x > 0.5),
            samples.secondary_base.rgb * material.shader_multi_emissive_color.rgb, secondary_color_weight);
        let tint = mix(material.bg_specular_glare.rgb, material.multi_specular_vertex_mode.rgb, blend);
        let mask = mix(select(1.0, samples.specular.r, material.properties.y > 0.5),
            samples.secondary_specular.r, blend * material.secondary_map_params.z);
        let emitting = dot(out.emissive, vec3<f32>(0.29891, 0.58661, 0.11448)) > 0.0;
        out.bg_specular_weight = bg_specular_weight(tint, mask, emitting);
        out.material_specular = vec3<f32>(1.0);
    }
    out.emissive_texture_term = samples.emissive * material.emissive_color.a;
    out.color_table_emissive =
        out.emissive_texture_term * camera.dynamic_emissive_color.rgb;

    // 1. charactertransparency.shpk (PS1/PS2/PS9/PS11): grazing Fresnel sheer thickening.
    if subshader == 1u && out.alpha < 1.0 && material.alpha_params.y > 0.0 {
        let view = resolve_view_direction(input.world_position);
        let ndotv = min(abs(dot(normalize(out.normal), view)), 1.0);
        let fresnel = pow(1.0 - ndotv, max(material.alpha_params.x, 0.01)) * material.alpha_params.y;
        out.alpha = clamp(out.alpha + fresnel * clamp(out.alpha * 3.333333, 0.0, 1.0), 0.0, 1.0);
    }

    // 2. characterstockings.shpk (PS1/PS2): grazing sheer coverage + double-attenuated skin transmission.
    if subshader == 2u {
        let view = resolve_view_direction(input.world_position);
        let geometric_normal = orient_geometric_normal_toward_viewer(input.normal, view);
        let remapped_v_alpha = mix(
            clamp(input.color.a, 0.0, 1.0),
            1.0,
            material.alpha_composition_params.x,
        );
        let raw_alpha = clamp(
            select(1.0, samples.normal.b, material.params.z > 0.5)
                * remapped_v_alpha
                * tile_array.orb_alpha,
            0.0,
            1.0,
        );
        var stock_blend = raw_alpha;
        if raw_alpha < 1.0 && raw_alpha > 0.0 && material.alpha_params.y > 0.0 {
            let ndotv = min(abs(dot(normalize(out.normal), view)), 1.0);
            let fresnel = pow(1.0 - ndotv, max(material.alpha_params.x, 0.01)) * material.alpha_params.y;
            stock_blend = clamp(raw_alpha + fresnel * clamp(raw_alpha * 3.333333, 0.0, 1.0), 0.0, 1.0);
        }
        let inv = 1.0 - stock_blend;
        var skin_rgb = material.character_skin.rgb;
        var skin_normal = geometric_normal;
        var roughness = 0.55;
        let tint = material.character_subshader.yzw;
        if material.skin_optics.x < 0. && inv > 0. {
            // VS2 o3.w/o4.w = TEXCOORD1.xy. PS1 squares raw diffuse and
            // vertex color. Normal B gates customization, mask RG drives PBR.
            let uv = input.uv23.xy;
            let d = textureSampleLevel(sphere_properties_texture, normal_sampler, uv, 0.).rgb;
            let n = textureSampleLevel(colorset_diffuse_texture, normal_sampler, uv, 0.);
            let m = textureSampleLevel(multi_map_texture, normal_sampler, uv, 0.);
            let vertex = input.flow1.rgb;
            let albedo = d * tint;
            skin_rgb = albedo * albedo * vertex.g * mix(vec3<f32>(1.), skin_rgb, n.b);
            roughness = m.g;
            out.mask = mix(vec3<f32>(m.r * vertex.b, m.gb), out.mask, stock_blend);
            // The second packed tangent frame arrives in the MDL flow channel.
            let frame = input.flow0;
            let b = frame.xyz / max(length(frame.xyz), 1e-6);
            let t = cross(b, geometric_normal) * frame.w;
            if camera.options.x > 0.5 && dot(t, t) > 0.0001 {
                let xy = n.rg - 0.5;
                let z = sqrt(max(0.25 - dot(xy, xy), 1e-6));
                skin_normal = normalize(normalize(t) * xy.x + b * xy.y + geometric_normal * z);
            }
        }
        out.base = stock_blend * out.base + inv * inv * skin_rgb;
        out.normal = normalize(mix(skin_normal, out.normal, stock_blend));
        out.properties.x = mix(0.0, out.properties.x, stock_blend);
        out.properties.y = mix(roughness, out.properties.y, stock_blend);
        out.material_specular = mix(vec3<f32>(0.04), out.material_specular, stock_blend);
        out.emissive *= stock_blend;
        out.emissive_texture_term *= stock_blend;
        out.color_table_emissive *= stock_blend;
        out.stocking_blend = stock_blend;
        out.alpha = 1.0;
    }

    // 3. characterscroll.shpk (PS3/PS12/PS17): UV1 dual-layer additive/multiplicative scroll modulation.
    if subshader == 3u && extra.flags.z > 0.5 {
        let slot0 = i32(round(extra.sphere_a.z));
        let mask0 = extra.sphere_a.y;
        let layer0 = round(extra.sphere_a.x * 255.0);
        let slot1 = i32(round(extra.sphere_b.z));
        let mask1 = extra.sphere_b.y;
        let layer1 = round(extra.sphere_b.x * 255.0);
        let clock = camera.options.z;
        var scroll_val = vec3<f32>(1.0);
        var scroll_active = false;
        if slot0 > 0 {
            let p0 = select(material.scroll_slot1, material.scroll_slot0, slot0 == 1);
            let uv0 = input.uv1_texcoord2.xy * p0.xy + p0.zw * clock;
            let use_catch0 = material.character_subshader.y > 0.5;
            let tex0 = sample_character_scroll_layer(uv0, use_catch0, layer0);
            scroll_val = tex0 * max(mask0, 0.0);
            scroll_active = true;
        }
        if slot1 > 0 {
            let p1 = select(material.scroll_slot1, material.scroll_slot0, slot1 == 1);
            let uv1 = input.uv1_texcoord2.xy * p1.xy + p1.zw * clock;
            let use_catch1 = material.character_subshader.y > 1.5;
            let tex1 = sample_character_scroll_layer(uv1, use_catch1, layer1);
            if mask1 >= 0.0 {
                scroll_val = scroll_val + tex1 * mask1;
            } else {
                scroll_val = scroll_val * (vec3<f32>(1.0) - mask1 * (tex1 - vec3<f32>(1.0)));
            }
            scroll_active = true;
        }
        if scroll_active {
            let scroll_mod = max(scroll_val, vec3<f32>(0.0));
            let base_emissive_non_tex = out.emissive - out.emissive_texture_term;
            out.emissive_texture_term *= scroll_mod;
            out.color_table_emissive *= scroll_mod;
            out.emissive = base_emissive_non_tex + out.emissive_texture_term;
        }
    }

    // 4. characterreflection.shpk (PS1/PS3/PS4): view-space normal MatCap via g_SamplerCatchlight.
    if subshader == 4u {
        let normal_w = normalize(out.normal);
        let matcap_uv = clamp(
            vec2<f32>(dot(normal_w, camera.view_right.xyz), -dot(normal_w, camera.view_up.xyz)) * 0.5
                + vec2<f32>(0.5),
            vec2<f32>(0.001),
            vec2<f32>(0.999),
        );
        let matcap = select(
            out.base,
            textureSampleLevel(
                base_color_texture,
                base_color_sampler,
                matcap_uv,
                max(resolve_texture_mip_bias(), 0.0),
            ).rgb * material.shader_diffuse_color.rgb,
            material.character_subshader.y > 0.5,
        );
        out.base = matcap;
        out.emissive = material.shader_emissive_color.rgb * material.shader_emissive_color.rgb;
        out.emissive_texture_term = vec3<f32>(0.0);
        out.color_table_emissive = vec3<f32>(0.0);
    }

    // 5. charactertattoo.shpk (VS0/PS0/PS1): squared vertex color + normal.b OptionColor mix
    //    + DecalColorMode face paint blend + g_DiffuseColor^2.
    if subshader == 5u {
        let view = resolve_view_direction(input.world_position);
        out.normal = orient_geometric_normal_toward_viewer(input.normal, view);
        out.alpha = clamp(
            select(1.0, samples.normal.a, material.params.z > 0.5) * clamp(input.color.a, 0.0, 1.0),
            0.0,
            1.0,
        );
        let v_color_sq = input.color.rgb * input.color.rgb;
        var tattoo_base = v_color_sq;
        if material.character_option.a > 0.5 {
            let opt_weight = select(1.0, clamp(samples.normal.b, 0.0, 1.0), material.params.z > 0.5);
            tattoo_base = mix(v_color_sq, material.character_option.rgb, opt_weight);
        }
        if material.character_subshader.y > 0.5
            && material.character_decal.a > 0.0
            && material.character_decal_uv.w > 0.5
        {
            let uv1 = input.uv1_texcoord2.xy;
            let use_uv1 = dot(uv1, uv1) > 1e-6;
            let decal_src = select(input.uv0, uv1, use_uv1);
            let decal_uv = vec2<f32>(
                decal_src.x * material.character_decal_uv.x + material.character_decal_uv.y,
                decal_src.y,
            );
            var decal_sample: vec4<f32>;
            if material.character_decal_uv.w > 1.5 {
                decal_sample = textureSampleLevel(colorset_diffuse_texture, face_decal_sampler, decal_uv, 0.0);
            } else {
                decal_sample = textureSampleLevel(surface_overlay_texture, surface_overlay_sampler, decal_uv, 0, 0.0);
            }
            let opt_for_luma = select(v_color_sq, material.character_option.rgb, material.character_option.a > 0.5);
            let luma_mod = 0.7 + 0.3 * clamp(dot(opt_for_luma, vec3<f32>(0.29891, 0.58661, 0.11448)), 0.0, 1.0);
            if material.character_subshader.y > 1.5 {
                let decal_w = clamp(decal_sample.a * material.character_decal.a * luma_mod, 0.0, 1.0);
                tattoo_base = mix(tattoo_base, decal_sample.rgb * material.character_decal.rgb, decal_w);
            } else {
                let decal_w = clamp(decal_sample.r * material.character_decal.a * luma_mod, 0.0, 1.0);
                tattoo_base = mix(tattoo_base, material.character_decal.rgb, decal_w);
            }
        }
        out.base = tattoo_base * (material.shader_diffuse_color.rgb * material.shader_diffuse_color.rgb);
    }

    // 6. characterocclusion.shpk (VS0/PS0): normal.a * vertex.a mask + multiplicative albedo/AO darkening.
    if subshader == 6u {
        out.alpha = clamp(
            select(1.0, samples.normal.a, material.params.z > 0.5) * clamp(input.color.a, 0.0, 1.0),
            0.0,
            1.0,
        );
        let v_color_sq = input.color.rgb * input.color.rgb;
        let albedo_sqrt = mix(1.0, v_color_sq.g, out.alpha);
        let spec_ao = mix(1.0, v_color_sq.b, out.alpha);
        let dark = clamp(albedo_sqrt * albedo_sqrt * mix(1.0, spec_ao, 0.35), 0.0, 1.0);
        out.occlusion_mult = vec3<f32>(dark);
        out.base = out.occlusion_mult;
    }

    return out;
}

fn resolve_texture_mip_bias() -> f32 {
    return select(
        0.0,
        clamp(material.surface_params.y, -16.0, 15.99),
        material.surface_params.w > 0.5,
    );
}

fn resolve_mask(uv: vec2<f32>) -> vec3<f32> {
    if material.params.w <= 0.5 {
        return vec3<f32>(1.0, material.specular_color.a, material.params.y);
    }
    return textureSampleBias(mask_texture, mask_sampler, uv, resolve_texture_mip_bias()).rgb;
}

fn resolve_material_properties(uv: vec2<f32>, mask: vec3<f32>, color_table_weight: f32) -> vec4<f32> {
    if material.properties.x > 0.5 {
        if material.tile_lod_params.y > 0.5 {
            return mix(
                load_packed_material_properties(uv, 0u),
                load_packed_material_properties(uv, 1u),
                color_table_weight,
            );
        }
        return textureSample(material_properties_texture, material_properties_sampler, uv);
    }

    if material.properties.w > 0.5 {
        let metalness = clamp(material.params.y, 0.0, 1.0);
        let roughness = clamp(material.specular_color.a, 0.08, 1.0);
        let gloss_strength = clamp((1.0 - roughness) * 0.75 + 0.25, 0.0, 1.0);
        return vec4<f32>(metalness, roughness, gloss_strength, 1.0);
    }

    // 皮肤族（family_params.z）：皮肤/毛发是介电质，mask.b 是族别数据通道
    // （皮肤次表面强度等），不当金属度——否则敖龙 mask.b≈0.61 渲染成铜金属。
    let mask_metalness = mask.b * material.params.w * select(1.0, 0.0, material.family_params.z > 0.5);
    let metalness = clamp(max(material.params.y, mask_metalness), 0.0, 1.0);
    let roughness = clamp(mix(material.specular_color.a, mask.g, material.params.w), 0.08, 1.0);
    let specular_strength = mix(1.0, mask.r, material.params.w);
    let gloss_strength = clamp((1.0 - roughness) * 0.75 + 0.25, 0.0, 1.0);
    return vec4<f32>(metalness, roughness, gloss_strength, specular_strength);
}

fn resolve_specular_mask_factor(mask_red: f32) -> f32 {
    if material.properties.w > 1.5 {
        return mask_red * mask_red;
    }
    return 1.0;
}

fn decode_normal(sampled: vec4<f32>) -> vec3<f32> {
    let xy = sampled.rg * 2.0 - vec2<f32>(1.0);
    return normalize(vec3<f32>(xy, sqrt(max(1.0 - dot(xy, xy), 0.001))));
}

struct ExtraProperties {
    tile_a: vec4<f32>,
    tile_b: vec4<f32>,
    sheen: vec4<f32>,
    sphere: vec4<f32>,
    sphere_a: vec4<f32>,
    sphere_b: vec4<f32>,
    tile_matrix_a: vec4<f32>,
    tile_matrix_b: vec4<f32>,
    tile_blend: f32,
    flags: vec4<f32>,
};

fn resolve_extra_properties(input: VertexOutput, color_table_weight: f32) -> ExtraProperties {
    var extra: ExtraProperties;
    let has_tile = material.extra_properties.x > 0.5;
    let has_sheen = material.extra_properties.y > 0.5;
    let has_sphere = material.extra_properties.z > 0.5 && material.character_subshader.x != 2.;
    let has_tile_matrix = material.extra_properties.w > 0.5;
    extra.flags = vec4<f32>(
        select(0.0, 1.0, has_tile),
        select(0.0, 1.0, has_sheen),
        select(0.0, 1.0, has_sphere),
        select(0.0, 1.0, has_tile_matrix),
    );
    extra.tile_a = vec4<f32>(0.0, 1.0, 0.0, 1.0);
    extra.tile_b = vec4<f32>(0.0, 1.0, 0.0, 1.0);
    extra.sheen = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    extra.sphere = vec4<f32>(0.0, 0.0, 1.0, 1.0);
    extra.sphere_a = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    extra.sphere_b = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    extra.tile_matrix_a = vec4<f32>(1.0, 0.0, 0.0, 1.0);
    extra.tile_matrix_b = vec4<f32>(1.0, 0.0, 0.0, 1.0);
    extra.tile_blend = 0.0;
    if has_tile {
        let tile_uv = resolve_uv(input, material.uv_sources2.x, material.uv_scroll_masks2.x);
        if material.tile_lod_params.w > 0.5 {
            extra.tile_a = load_packed_tile_properties(tile_uv, 0u);
            extra.tile_b = load_packed_tile_properties(tile_uv, 1u);
            extra.tile_blend = color_table_weight;
        } else {
            extra.tile_a = textureSample(tile_properties_texture, tile_sampler, tile_uv);
            extra.tile_b = extra.tile_a;
        }
    }
    if has_sheen {
        extra.sheen = textureSample(sheen_properties_texture, sheen_sampler, resolve_uv(input, material.uv_sources2.y, material.uv_scroll_masks2.y));
        if material.tile_lod_params.y > 0.5 {
            extra.sheen = mix(
                load_packed_sheen(resolve_uv(input, material.uv_sources2.y, material.uv_scroll_masks2.y), 0u),
                load_packed_sheen(resolve_uv(input, material.uv_sources2.y, material.uv_scroll_masks2.y), 1u),
                color_table_weight,
            );
        }
    }
    if has_sphere {
        extra.sphere = textureSample(sphere_properties_texture, sphere_sampler, resolve_uv(input, material.uv_sources2.z, material.uv_scroll_masks2.z));
        extra.sphere_a = extra.sphere;
        extra.sphere_b = extra.sphere;
        if material.tile_lod_params.y > 0.5 {
            let uv = resolve_uv(input, material.uv_sources2.z, material.uv_scroll_masks2.z);
            let a = load_packed_sphere(uv, 0u);
            let b = load_packed_sphere(uv, 1u);
            extra.sphere_a = a;
            extra.sphere_b = b;
            extra.sphere = mix(a, b, color_table_weight);
            extra.sphere.x = select(a.x, b.x, color_table_weight > 0.5);
        }
    }
    if has_tile_matrix {
        let matrix_uv = resolve_uv(input, material.uv_sources2.w, material.uv_scroll_masks2.w);
        if material.tile_lod_params.w > 0.5 {
            extra.tile_matrix_a = load_packed_tile_matrix(matrix_uv, 0u);
            extra.tile_matrix_b = load_packed_tile_matrix(matrix_uv, 1u);
        } else {
            extra.tile_matrix_a = textureLoad(tile_matrix_texture, vec2<i32>(fract(matrix_uv) * vec2<f32>(textureDimensions(tile_matrix_texture))));
            extra.tile_matrix_b = extra.tile_matrix_a;
        }
    }
    return extra;
}

fn resolve_normal(
    input: VertexOutput,
    samples: SurfaceSamples,
    secondary_blend: f32,
    tile_array: TileArraySample,
    detail_array: DetailArraySample,
) -> vec3<f32> {
    let view = resolve_view_direction(input.world_position);
    let geometric_normal = orient_geometric_normal_toward_viewer(input.normal, view);
    let has_primary = material.params.z > 0.5 || material.secondary_map_params.y > 0.5;
    let has_array_normal = tile_array.normal_weight > 0.001
        || detail_array.has_primary > 0.5
        || detail_array.has_secondary > 0.5;
    let has_bitangent = dot(input.bitangent.xyz, input.bitangent.xyz) > 0.0001;
    let flow_tangent_plane = input.flow0.xyz - geometric_normal * dot(input.flow0.xyz, geometric_normal);
    let uses_flow = material.feature_params.x > 0.5 && dot(flow_tangent_plane, flow_tangent_plane) > 0.0001;
    if camera.options.x <= 0.5 || (!has_primary && !has_array_normal) || (!has_bitangent && !uses_flow) {
        return geometric_normal;
    }

    let safe_bitangent = input.bitangent.xyz + select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0), has_bitangent);
    let primary_bitangent = normalize(safe_bitangent);
    let tangent_sign = select(1.0, -1.0, input.bitangent.w < 0.0);
    let primary_tangent = normalize(cross(primary_bitangent, geometric_normal)) * tangent_sign;
    let safe_flow_tangent = flow_tangent_plane + select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0), uses_flow);
    let flow_tangent = normalize(safe_flow_tangent);
    let flow_bitangent_unoriented = normalize(cross(geometric_normal, flow_tangent));
    let flow_orientation = select(
        1.0,
        -1.0,
        has_bitangent && dot(flow_bitangent_unoriented, primary_bitangent) < 0.0,
    );
    let tangent = select(primary_tangent, flow_tangent, uses_flow);
    let bitangent = select(primary_bitangent, flow_bitangent_unoriented * flow_orientation, uses_flow);
    let primary_sampled = select(
        vec3<f32>(0.0, 0.0, 1.0),
        decode_normal(samples.normal),
        material.params.z > 0.5,
    );
    let primary_scale = select(clamp(material.shader_params.x, 0.0, 4.0), 1., material.feature_params.y > 0.5);
    let secondary_scale = clamp(material.shader_params.y, 0.0, 4.0);
    var scaled_primary = normalize(vec3<f32>(
        primary_sampled.xy * primary_scale,
        primary_sampled.z,
    ));
    let decoded_secondary = decode_normal(samples.secondary_normal);
    var scaled_secondary = normalize(vec3<f32>(
        decoded_secondary.xy * secondary_scale,
        decoded_secondary.z,
    ));
    if samples.primary_noise_normal.z > 0. && material.params.z > 0.5 { scaled_primary = samples.primary_noise_normal; }
    if samples.secondary_noise_normal.z > 0. && material.secondary_map_params.y > 0.5 { scaled_secondary = samples.secondary_noise_normal; }
    if detail_array.has_primary > 0.5 {
        scaled_primary = blend_rnm_normal(scaled_primary, detail_array.primary_normal);
    }
    if detail_array.has_secondary > 0.5 {
        scaled_secondary = blend_rnm_normal(scaled_secondary, detail_array.secondary_normal);
    }
    let uses_secondary_maps = material.secondary_map_params.w > 0.5;
    if uses_secondary_maps {
        let secondary_geometric_normal = orient_geometric_normal_toward_viewer(input.normal1, view);
        let has_secondary_bitangent = dot(input.bitangent1.xyz, input.bitangent1.xyz) > 0.0001;
        let safe_secondary_bitangent = input.bitangent1.xyz + select(
            vec3<f32>(1.0, 0.0, 0.0),
            vec3<f32>(0.0),
            has_secondary_bitangent,
        );
        let secondary_bitangent = normalize(safe_secondary_bitangent);
        let secondary_tangent_sign = select(1.0, -1.0, input.bitangent1.w < 0.0);
        let secondary_tangent = normalize(cross(secondary_bitangent, secondary_geometric_normal))
            * secondary_tangent_sign;
        let primary_world = normalize(
            tangent * scaled_primary.x
                + bitangent * (scaled_primary.y * camera.options.y)
                + geometric_normal * scaled_primary.z,
        );
        let secondary_world = normalize(
            secondary_tangent * scaled_secondary.x
                + secondary_bitangent * (scaled_secondary.y * camera.options.y)
                + secondary_geometric_normal * scaled_secondary.z,
        );
        return normalize(mix(
            primary_world,
            secondary_world,
            secondary_blend * material.secondary_map_params.y,
        ));
    }
    var tangent_normal = scaled_primary;
    if tile_array.normal_weight > 0.001 {
        if material.family_params.x > 0.5 {
            tangent_normal = blend_legacy_tile_normal(tangent_normal, tile_array.normal);
        } else {
            tangent_normal = blend_rnm_normal(tangent_normal, tile_array.normal);
        }
    }
    let mapped = normalize(vec3<f32>(
        tangent_normal.x,
        tangent_normal.y * camera.options.y,
        tangent_normal.z,
    ));
    return normalize(tangent * mapped.x + bitangent * mapped.y + geometric_normal * mapped.z);
}

fn resolve_uv(input: VertexOutput, source: f32, scroll_enabled: f32) -> vec2<f32> {
    if source > 2.5 {
        return input.uv23.zw;
    }
    if source > 1.5 {
        return input.uv23.xy;
    }
    if source > 0.5 {
        return input.uv1_texcoord2.xy + material.uv_scroll.zw * camera.options.z * scroll_enabled;
    }
    return input.uv0 + material.uv_scroll.xy * camera.options.z * scroll_enabled;
}
