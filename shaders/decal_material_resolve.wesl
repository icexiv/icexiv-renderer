// Keep each MSAA sample independent for the subsequent material lighting pass.
@group(0) @binding(0) var parameter_1x: texture_2d<f32>;
@group(0) @binding(1) var albedo_1x: texture_2d<f32>;
@group(0) @binding(2) var parameter_4x: texture_multisampled_2d<f32>;
@group(0) @binding(3) var albedo_4x: texture_multisampled_2d<f32>;

@vertex
fn vs_resolve(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vertex << 1u) & 2u);
    let y = f32(vertex & 2u);
    return vec4<f32>(x * 2. - 1., y * 2. - 1., 0., 1.);
}

fn pack_material(parameter: vec4<f32>, albedo: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(albedo.rgb, select(-1., max(0., parameter.b), parameter.a > 0.));
}

@fragment
fn fs_resolve_1x(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let xy = vec2<i32>(position.xy);
    return pack_material(textureLoad(parameter_1x, xy, 0), textureLoad(albedo_1x, xy, 0));
}

struct ResolvedSamples {
    @location(0) first: vec4<f32>,
    @location(1) second: vec4<f32>,
    @location(2) third: vec4<f32>,
    @location(3) fourth: vec4<f32>,
}
fn load_sample(xy: vec2<i32>, index: i32) -> vec4<f32> {
    return pack_material(textureLoad(parameter_4x, xy, index), textureLoad(albedo_4x, xy, index));
}
@fragment
fn fs_resolve_4x(@builtin(position) position: vec4<f32>) -> ResolvedSamples {
    let xy = vec2<i32>(position.xy);
    return ResolvedSamples(load_sample(xy, 0), load_sample(xy, 1), load_sample(xy, 2), load_sample(xy, 3));
}
