import package::bindings::colorset_diffuse_words;

// Equipment crests follow the AB diffuse ramp in the same storage buffer.
// This leaves the filtered texture slots available for Aura and face paint.
fn crest_texel(offset: u32, size: vec2<u32>, p: vec2<i32>) -> vec4<f32> {
    let xy = vec2<u32>(clamp(p, vec2<i32>(0), vec2<i32>(size) - 1));
    let i = offset + 2u + 2u * (xy.y * size.x + xy.x);
    return vec4<f32>(unpack2x16float(colorset_diffuse_words[i]), unpack2x16float(colorset_diffuse_words[i + 1u]));
}

fn sample_crest_level(offset: u32, uv: vec2<f32>) -> vec4<f32> {
    let size = vec2<u32>(colorset_diffuse_words[offset], colorset_diffuse_words[offset + 1u]);
    let p = uv * vec2<f32>(size) - 0.5;
    let base = vec2<i32>(floor(p));
    let f = fract(p);
    let a = mix(crest_texel(offset, size, base), crest_texel(offset, size, base + vec2<i32>(1, 0)), f.x);
    let b = mix(crest_texel(offset, size, base + vec2<i32>(0, 1)), crest_texel(offset, size, base + vec2<i32>(1)), f.x);
    return mix(a, b, f.y);
}

fn sample_equipment_crest(uv: vec2<f32>) -> vec4<f32> {
    let header = 2u + 2u * colorset_diffuse_words[0] * colorset_diffuse_words[1];
    let last = colorset_diffuse_words[header] - 1u;
    let levels = header + 1u;
    let base = colorset_diffuse_words[levels];
    let size = vec2<f32>(f32(colorset_diffuse_words[base]), f32(colorset_diffuse_words[base + 1u]));
    let footprint = max(length(dpdx(uv) * size), length(dpdy(uv) * size));
    let lod = min(log2(max(footprint, 1.)), f32(last));
    let i = u32(lod);
    let a = sample_crest_level(colorset_diffuse_words[levels + i], uv);
    let b = sample_crest_level(colorset_diffuse_words[levels + min(i + 1u, last)], uv);
    return mix(a, b, fract(lod));
}
