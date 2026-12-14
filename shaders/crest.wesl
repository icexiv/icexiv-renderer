import package::bindings::crest_words;

fn crest_texel(offset: u32, size: vec2<u32>, p: vec2<i32>) -> vec4<f32> {
    let xy = vec2<u32>(clamp(p, vec2<i32>(0), vec2<i32>(size) - 1));
    let i = offset + 2u + 2u * (xy.y * size.x + xy.x);
    return vec4<f32>(unpack2x16float(crest_words[i]), unpack2x16float(crest_words[i + 1u]));
}

fn sample_crest_level(offset: u32, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<u32>(crest_words[offset], crest_words[offset + 1u]);
    let p = uv * vec2<f32>(size) - 0.5;
    let base = vec2<i32>(floor(p));
    let f = fract(p);
    let a = mix(crest_texel(offset, size, base), crest_texel(offset, size, base + vec2<i32>(1, 0)), f.x);
    let b = mix(crest_texel(offset, size, base + vec2<i32>(0, 1)), crest_texel(offset, size, base + vec2<i32>(1)), f.x);
    return mix(a, b, f.y);
}

fn sample_equipment_crest(uv: vec2<f32>) -> vec4<f32> {
    let last = crest_words[0] - 1u;
    let levels = 1u;
    let base = crest_words[levels];
    let size = vec2<f32>(f32(crest_words[base]), f32(crest_words[base + 1u]));
    let footprint = max(length(dpdx(uv) * size), length(dpdy(uv) * size));
    let lod = min(log2(max(footprint, 1.)), f32(last));
    let i = u32(lod);
    let a = sample_crest_level(crest_words[levels + i], uv);
    let b = sample_crest_level(crest_words[levels + min(i + 1u, last)], uv);
    return mix(a, b, fract(lod));
}
