struct DissolveUniform {
    rows: array<vec4<f32>, 23>,
    sampling: vec4<i32>,
}
@group(2) @binding(1) var<uniform> dissolve: DissolveUniform;
@group(2) @binding(2) var dissolve_noise: texture_2d<f32>;
@group(2) @binding(3) var dissolve_distortion: texture_2d<f32>;
@group(2) @binding(4) var dissolve_sampler: sampler;

fn sample_dissolve(index: u32, uv: vec2<f32>) -> vec2<f32> {
    let filter_mode = dissolve.sampling.x;
    let bias = select(0., -0.5 * f32(filter_mode), filter_mode >= 1 && filter_mode <= 4);
    if index == 0u {
        return textureSampleBias(dissolve_noise, dissolve_sampler, uv, bias).rg;
    }
    return textureSampleBias(dissolve_distortion, dissolve_sampler, uv, bias).rg;
}
