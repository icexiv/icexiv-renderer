// Both axes consume coverage-premultiplied light and projected depth.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var albedo: texture_2d<f32>;

@vertex
fn vs_sss(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(index & 1u) * 4. - 1., f32(index & 2u) * 2. - 1., 0., 1.);
}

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

// The packed alpha is at least coverage and strictly below coverage + 1/4.
// Recover profile and the cosine of the view-normal angle after unweighting.
fn decode_guide(alpha: f32) -> vec3<f32> {
    let coverage = floor(alpha * 4.) * 0.25;
    let packed = (alpha / max(coverage, 0.25) - 1.) * 32.;
    return vec3<f32>(coverage, floor(packed), fract(packed) / 0.875);
}

@group(0) @binding(2) var residual: texture_2d<f32>;
@group(0) @binding(3) var samples: texture_multisampled_2d<f32>;

fn diffusion(p: vec2<i32>, axis: vec2<i32>) -> vec4<f32> {
    let guide = decode_guide(textureLoad(albedo, p, 0).a);
    let coverage = guide.x;
    var kernel = KERNEL;
    if guide.y == 5. { kernel = PROFILE_5; }
    if guide.y == 6. { kernel = PROFILE_6; }
    if coverage == 0. { discard; }
    let center = textureLoad(source, p, 0) / coverage;
    let size = vec2<i32>(textureDimensions(source));
    let radius = min(0.01 / center.a, 1. / 36.);
    let step = vec2<f32>(axis) * f32(size.y) * radius;
    var sum = center.rgb * kernel[0].rgb;
    var weights = kernel[0].rgb;
    for (var i = 1; i < 9; i++) {
        let tap = kernel[i];
        for (var side = -1; side <= 1; side += 2) {
            let q = clamp(p + vec2<i32>(round(step * (f32(side) * tap.a))), vec2<i32>(0), size - 1);
            let other = decode_guide(textureLoad(albedo, q, 0).a);
            var color = center.rgb;
            if other.x > 0. && other.y == guide.y {
                let neighbor = textureLoad(source, q, 0) / other.x;
                let fade = saturate(max(abs(neighbor.a - center.a) * 30., abs(guide.z - other.z)));
                color = mix(neighbor.rgb, center.rgb, fade);
            }
            sum += color * tap.rgb;
            weights += tap.rgb;
        }
    }
    return vec4<f32>(sum / weights, center.a);
}

@fragment
fn fs_x(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(p.xy);
    return diffusion(pixel, vec2<i32>(1,0)) * decode_guide(textureLoad(albedo, pixel, 0).a).x;
}

struct Composite {
    @location(0) scene: vec4<f32>,
    @location(1) glare_delta: vec4<f32>,
};

fn compose(p: vec2<i32>) -> Composite {
    let light = diffusion(p, vec2<i32>(0,1));
    let base = textureLoad(albedo, p, 0);
    let coverage = decode_guide(base.a).x;
    let root = base.rgb / coverage;
    let spec = textureLoad(residual, p, 0) / coverage;
    let rgb = spec.rgb + light.rgb * root * root;
    return Composite(vec4<f32>(rgb, 1.), vec4<f32>(rgb * (spec.a - 1.), 1.));
}

@fragment
fn fs_y(@builtin(position) p: vec4<f32>) -> Composite {
    return compose(vec2<i32>(p.xy));
}

// Only overwrite the original covered samples. Hair and clothes keep their
// own color and depth at the silhouette through subsequent transparent passes.
@fragment
fn fs_y_msaa(@builtin(position) p: vec4<f32>, @builtin(sample_index) index: u32) -> Composite {
    let pixel = vec2<i32>(p.xy);
    if textureLoad(samples, pixel, i32(index)).a == 0. { discard; }
    return compose(pixel);
}
