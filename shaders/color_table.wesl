import package::bindings::{reflection_catchlight, base_color_sampler, base_color_texture, color_table, color_table_index, emissive_texture, linear_repeat, material, specular_texture};

struct ColorTableBlend {
    a: u32,
    b: u32,
    weight: f32,
}

// Point sampling at L0 with repeat addressing, including negative UVs.
// Source dimensions are u16, so the linear texel offset fits a u32.
@if(table) fn index_rg(uv: vec2<f32>) -> vec2<u32> {
    let size = vec2<u32>(color_table_index.width, color_table_index.height);
    if any(size == vec2<u32>(0u)) || any(size > vec2<u32>(65535u)) {
        return vec2<u32>(0u);
    }
    let xy = min(vec2<u32>(fract(uv) * vec2<f32>(size)), size - 1u);
    let texel = xy.y * size.x + xy.x;
    let word = texel >> 1u;
    if word >= arrayLength(&color_table_index.rg) {
        return vec2<u32>(0u);
    }
    let rg = color_table_index.rg[word] >> ((texel & 1u) * 16u);
    return vec2<u32>(rg & 255u, (rg >> 8u) & 255u);
}

@if(table) fn index_unorm(rg: vec2<u32>) -> vec2<f32> {
    // n/255 = n/256 + (n/256)/255. Keeping the exact n/256 term separate
    // avoids rounding up 126 byte values when multiplying by a rounded reciprocal.
    let high = vec2<f32>(rg) * (1.0 / 256.0);
    return fma(high, vec2<f32>(1.0 / 255.0), high);
}

@if(table) fn decode_index(rg: vec2<u32>, pairs: f32) -> ColorTableBlend {
    let index = index_unorm(rg);
    // Retail 32-row layout uses 17 byte steps. Older tables span the same R range.
    let pair = select(u32(floor(index.r * (pairs - 1.) + 0.5)), (rg.r + 8u) / 17u, pairs == 16.);
    let a = 2u * pair;
    return ColorTableBlend(a, a + 1u, 1.0 - index.g);
}

@if(table) fn lookup_color_table(uv: vec2<f32>) -> ColorTableBlend {
    return decode_index(index_rg(uv), material.tile_lod_params.y);
}

fn sample_color_table_base(uv: vec2<f32>, mip_bias: f32, pair: ColorTableBlend) -> vec4<f32> {
    var diffuse = vec4<f32>(1.);
    if material.tile_lod_params.y == 0. || material.tile_lod_params.w > 0.5 {
        @if(reflection) diffuse = textureSampleBias(reflection_catchlight, base_color_sampler, uv, mip_bias);
        @if(!reflection) diffuse = textureSampleBias(base_color_texture, base_color_sampler, uv, mip_bias);
    }
    @if(table) if material.tile_lod_params.y > 0.5 {
        let color = mix(color_table[pair.a].diffuse.rgb, color_table[pair.b].diffuse.rgb, pair.weight);
        return vec4<f32>(diffuse.rgb * color, diffuse.a);
    }
    return diffuse;
}

fn sample_color_table_specular(uv: vec2<f32>, pair: ColorTableBlend) -> vec4<f32> {
    @if(table) if material.sheen_sphere_params.z > 0.5 {
        return mix(color_table[pair.a].specular, color_table[pair.b].specular, pair.weight);
    }
    @if(!specular) return vec4<f32>(0.,0.,0.,1.);
    @if(specular) return textureSample(specular_texture, linear_repeat, uv);
}

fn sample_color_table_emissive(uv: vec2<f32>, pair: ColorTableBlend) -> vec3<f32> {
    @if(table) if material.tile_lod_params.y > 0.5 && material.sheen_sphere_params.w < 0.5 {
        return mix(color_table[pair.a].emissive.rgb, color_table[pair.b].emissive.rgb, pair.weight);
    }
    @if(!emission) return vec3<f32>(0.);
    @if(emission) return textureSample(emissive_texture, linear_repeat, uv).rgb;
}
