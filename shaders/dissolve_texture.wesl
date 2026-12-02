import package::bindings::{material, multi_map_texture, multi_map_sampler, tile_array_pair_texture, tile_array_sampler, detail_array_pair_texture, detail_array_sampler, surface_overlay, surface_overlay_texture, surface_overlay_sampler};

// Storage sampling leaves all sixteen material / Aura texture bindings available.
// The first 2 x 16 words locate authored mip levels, followed by packed RG texels.
struct DissolveUniform {
    rows: array<vec4<f32>, 23>,
    maps: array<vec4<u32>, 2>,
    sampling: vec4<i32>,
}
@group(2) @binding(1) var<uniform> dissolve: DissolveUniform;
@if(!hardware_dissolve)
@group(2) @binding(2) var<storage, read> dissolve_texels: array<u32>;

@if(!hardware_dissolve)
fn dissolve_address(coord: i32, length: i32, mode: i32) -> i32 {
    if mode == 1 { return clamp(coord, 0, length - 1); }
    let period = select(length, 2 * length, mode == 2);
    let wrapped = ((coord % period) + period) % period;
    return select(wrapped, min(wrapped, period - 1 - wrapped), mode == 2);
}

@if(!hardware_dissolve)
fn dissolve_texel(base: u32, dims: vec2<i32>, xy: vec2<i32>, hdr: bool) -> vec2<f32> {
    let x = dissolve_address(xy.x, dims.x, dissolve.sampling.x);
    let y = dissolve_address(xy.y, dims.y, dissolve.sampling.y);
    let data = dissolve_texels[base + u32(y) * u32(dims.x) + u32(x)];
    if hdr { return unpack2x16float(data); }
    return unpack4x8unorm(data).rg;
}

@if(!hardware_dissolve)
fn dissolve_level(index: u32, uv: vec2<f32>, level: u32) -> vec2<f32> {
    let map = dissolve.maps[index];
    let dims = vec2<i32>(max(map.xy >> vec2<u32>(level), vec2<u32>(1)));
    let pos = uv * vec2<f32>(dims);
    let base = dissolve_texels[index * 16u + level];
    let hdr = map.w != 0u;
    if dissolve.sampling.z == 0 {
        return dissolve_texel(base, dims, vec2<i32>(floor(pos)), hdr);
    }
    let origin = vec2<i32>(floor(pos - 0.5));
    let f = fract(pos - 0.5);
    let bottom = mix(dissolve_texel(base, dims, origin, hdr),
        dissolve_texel(base, dims, origin + vec2<i32>(1, 0), hdr), f.x);
    let top = mix(dissolve_texel(base, dims, origin + vec2<i32>(0, 1), hdr),
        dissolve_texel(base, dims, origin + vec2<i32>(1, 1), hdr), f.x);
    return mix(bottom, top, f.y);
}

@if(!hardware_dissolve)
fn sample_dissolve(index: u32, uv: vec2<f32>) -> vec2<f32> {
    let filter_mode = dissolve.sampling.z;
    let bias = select(0., -0.5 * f32(filter_mode), filter_mode >= 1 && filter_mode <= 4);
    // Only the corresponding active Dissolve replaces these dormant material slots.
    if (dissolve.sampling.w & (1 << index)) == 0 { return vec2<f32>(0.); }
    var slot = material.dissolve_slots[index];
    if slot == 0u && dissolve.sampling.w != 3 {
        slot = material.dissolve_slots[1u - index];
    }
    if slot == 1u {
        return textureSampleBias(tile_array_pair_texture, tile_array_sampler, uv, bias).rg;
    }
    if slot == 2u {
        return textureSampleBias(detail_array_pair_texture, detail_array_sampler, uv, bias).rg;
    }
    if slot == 3u {
        return textureSampleBias(multi_map_texture, multi_map_sampler, uv, bias).rg;
    }
    if surface_overlay.aura_params[15].w < 0. {
        let source = i32(surface_overlay.aura_params[0][index]);
        if source >= 2 {
            return textureSampleBias(surface_overlay_texture, surface_overlay_sampler, uv, source - 2, bias).rg;
        }
    }
    let map = dissolve.maps[index];
    let dx = dpdx(uv);
    let dy = dpdy(uv);
    let size = vec2<f32>(map.xy);
    let lengths = vec2<f32>(length(dx * size), length(dy * size));
    let major = max(lengths.x, lengths.y);
    let max_taps = select(1u, 1u << u32(clamp(dissolve.sampling.z, 0, 4)), dissolve.sampling.z >= 2 && dissolve.sampling.z <= 4);
    let minor = max(major / f32(max_taps), max(min(lengths.x, lengths.y), 1.0));
    let taps = u32(clamp(ceil(major / minor), 1., f32(max_taps)));
    let lod = clamp(log2(minor) + bias, 0., f32(map.z - 1u));
    let lo = u32(lod);
    let hi = min(lo + 1u, map.z - 1u);
    let step_uv = select(dy, dx, lengths.x >= lengths.y) / f32(taps);
    var sum = vec2<f32>(0.);
    for (var tap = 0u; tap < taps; tap++) {
        let p = uv + step_uv * (f32(tap) + 0.5 - 0.5 * f32(taps));
        var color = dissolve_level(index, p, lo);
        if hi != lo { color = mix(color, dissolve_level(index, p, hi), fract(lod)); }
        sum += color;
    }
    return sum / f32(taps);
}

@if(hardware_dissolve)
@group(2) @binding(2) var dissolve_noise: texture_2d<f32>;
@if(hardware_dissolve)
@group(2) @binding(3) var dissolve_distortion: texture_2d<f32>;
@if(hardware_dissolve)
@group(2) @binding(4) var dissolve_sampler: sampler;

@if(hardware_dissolve)
fn sample_dissolve(index: u32, uv: vec2<f32>) -> vec2<f32> {
    let filter_mode = dissolve.sampling.z;
    let bias = select(0., -0.5 * f32(filter_mode), filter_mode >= 1 && filter_mode <= 4);
    if index == 0u {
        return textureSampleBias(dissolve_noise, dissolve_sampler, uv, bias).rg;
    }
    return textureSampleBias(dissolve_distortion, dissolve_sampler, uv, bias).rg;
}
