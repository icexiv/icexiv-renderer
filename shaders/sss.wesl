import package::scatter::{vs_filter, guide_at, guide, light_depth, source};
import package::camera_types::Camera;
@group(0) @binding(5) var weights_tex: texture_2d<f32>;
@group(0) @binding(6) var linear_clamp: sampler;
@group(0) @binding(7) var<uniform> camera: Camera;

// -sss_kernel_ssst.tex, RGBA16F row 0 columns 13..21. RGB is per tap,
// A is the symmetric offset. chara_shader_param.spm row 1 has width 0.5.
const KERNEL = array<vec4<f32>, 9>(
    vec4<f32>(0.5361328125, 0.62451171875, 0.74853515625, -0.0),
    vec4<f32>(0.032440185546875, 0.06561279296875, 0.053253173828125, 0.03125),
    vec4<f32>(0.0582275390625, 0.06597900390625, 0.041107177734375, 0.125),
    vec4<f32>(0.057098388671875, 0.0287322998046875, 0.01727294921875, 0.28125),
    vec4<f32>(0.03472900390625, 0.015106201171875, 0.0087127685546875, 0.5),
    vec4<f32>(0.0216217041015625, 0.00794219970703125, 0.0037689208984375, 0.78125),
    vec4<f32>(0.01445770263671875, 0.0031719207763671875, 0.0010633468627929688, 1.125),
    vec4<f32>(0.01003265380859375, 0.0009145736694335938, 0.00027561187744140625, 1.53125),
    vec4<f32>(0.003173828125, 0.0001347064971923828, 3.7670135498046875e-05, 2.0),
);

const PROFILE_5 = array<vec4<f32>, 9>(
    vec4<f32>(0.0533447265625, 0.0533447265625, 0.0533447265625, -0.0),
    vec4<f32>(0.06622314453125, 0.06622314453125, 0.06622314453125, 0.03125),
    vec4<f32>(0.118896484375, 0.118896484375, 0.118896484375, 0.125),
    vec4<f32>(0.1165771484375, 0.1165771484375, 0.1165771484375, 0.28125),
    vec4<f32>(0.07086181640625, 0.07086181640625, 0.07086181640625, 0.5),
    vec4<f32>(0.044158935546875, 0.044158935546875, 0.044158935546875, 0.78125),
    vec4<f32>(0.029510498046875, 0.029510498046875, 0.029510498046875, 1.125),
    vec4<f32>(0.0204925537109375, 0.0204925537109375, 0.0204925537109375, 1.53125),
    vec4<f32>(0.00647735595703125, 0.00647735595703125, 0.00647735595703125, 2.0),
);
const PROFILE_6 = array<vec4<f32>, 9>(
    vec4<f32>(0.5166015625, 0.5166015625, 0.5166015625, -0.0),
    vec4<f32>(0.033782958984375, 0.033782958984375, 0.033782958984375, 0.03125),
    vec4<f32>(0.060638427734375, 0.060638427734375, 0.060638427734375, 0.125),
    vec4<f32>(0.059478759765625, 0.059478759765625, 0.059478759765625, 0.28125),
    vec4<f32>(0.036163330078125, 0.036163330078125, 0.036163330078125, 0.5),
    vec4<f32>(0.02252197265625, 0.02252197265625, 0.02252197265625, 0.78125),
    vec4<f32>(0.0150604248046875, 0.0150604248046875, 0.0150604248046875, 1.125),
    vec4<f32>(0.0104522705078125, 0.0104522705078125, 0.0104522705078125, 1.53125),
    vec4<f32>(0.0033054351806640625, 0.0033054351806640625, 0.0033054351806640625, 2.0),
);

// Retail chara_shader_param.spm P8 (width) per local ShaderType row (ID - 32).
fn spm_sss_width(row: u32) -> f32 {
    if row == 1u || row == 15u { return 0.5; }
    if row == 7u { return 0.2; }
    if row >= 9u && row <= 11u { return 1.0; }
    if row == 16u { return 0.25; }
    return 0.5;
}

// Compare the entire local ShaderType ID plus profile, not just the kernel.
// A tag is an exactly representable half in [1,1.219), zero means bypass.
fn diffusion(p: vec2<i32>, horizontal: bool) -> vec3<f32> {
    let tag = guide_at(p).a;
    if tag < 1. { discard; }
    let encoded = u32(round((tag - 1.) * 1024.));
    let row = encoded & 31u;
    let profile = encoded >> 5u;
    var kernel = KERNEL;
    if profile == 5u { kernel = PROFILE_5; }
    if profile == 6u { kernel = PROFILE_6; }
    let center = textureLoad(source,p,0).rgb;
    let z = textureLoad(light_depth,p,0).a;
    let width = spm_sss_width(row) * length(transpose(camera.view_proj)[0].xyz);
    let size = vec2<i32>(textureDimensions(guide));
    let inv_size = 1. / vec2<f32>(size);
    let center_uv = (vec2<f32>(p) + 0.5) * inv_size;
    let radius = f32(size.y) * min(0.01 * width / max(z,1e-5), 1. / 36.);
    let step = select(vec2<f32>(0.,radius), vec2<f32>(radius,0.), horizontal);
    var sum = center * kernel[0].rgb;
    var weights = kernel[0].rgb;
    for (var i = 1; i < 9; i++) {
        let tap = kernel[i];
        for (var side = -1; side <= 1; side += 2) {
            let offset_px = step * (f32(side) * tap.a);
            let q = clamp(p + vec2<i32>(round(offset_px)), vec2<i32>(0), size - 1);
            let uv = clamp(center_uv + offset_px * inv_size, 0.5 * inv_size, 1. - 0.5 * inv_size);
            var color = center;
            if guide_at(q).a == tag {
                let sample_z = textureSampleLevel(light_depth, linear_clamp, uv, 0.).a;
                let fade = saturate(30. * width * abs(sample_z - z));
                color = mix(textureSampleLevel(source, linear_clamp, uv, 0.).rgb, center, fade);
            }
            sum += color * tap.rgb;
            weights += tap.rgb;
        }
    }
    return sum / weights;
}

// subsurfaceblur.0:355 blends back at the end of X pass.
@fragment
fn fs_x(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let blurred = diffusion(p, true);
    let center = textureLoad(source, p, 0).rgb;
    let weight = textureLoad(weights_tex, p, 0).a;
    return vec4<f32>(mix(center, blurred, weight), 1.);
}

// subsurfaceblur.2:351 blends back at the end of Y pass. Add only the
// irradiance correction so specular, emission and coverage stay sharp.
@fragment
fn fs_y(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let blurred = diffusion(p, false);
    let center_x = textureLoad(source, p, 0).rgb;
    let weight = textureLoad(weights_tex, p, 0).a;
    let final_irrad = mix(center_x, blurred, weight);
    let delta = final_irrad - textureLoad(light_depth, p, 0).rgb;
    return vec4<f32>(delta * textureLoad(guide, p, 0).rgb, 0.);
}
