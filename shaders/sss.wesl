// Guide stores resolved coverage, P00, P11 and linear view depth.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var guide: texture_2d<f32>;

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

fn diffusion(p: vec2<i32>, axis: vec2<i32>) -> vec4<f32> {
    let center = textureLoad(source, p, 0);
    let g = textureLoad(guide, p, 0);
    if g.x < 1. { discard; }
    let size = vec2<i32>(textureDimensions(guide));
    let projected = 0.5 * g.y;
    let radius = min(projected * 0.01 / g.w, 1. / 36.);
    let step = vec2<f32>(axis * size) * vec2<f32>(g.y / g.z, 1.) * radius;
    var sum = center.rgb * KERNEL[0].rgb;
    for (var i = 1; i < 9; i++) {
        let tap = KERNEL[i];
        for (var side = -1; side <= 1; side += 2) {
            let offset = step * (f32(side) * tap.a);
            let q = clamp(p + vec2<i32>(round(offset)), vec2<i32>(0), size - 1);
            let h = textureLoad(guide, q, 0);
            var color = center.rgb;
            if h.x >= 1. {
                let fade = saturate(abs(h.w - g.w) * projected * 30.);
                color = mix(textureLoad(source, q, 0).rgb, center.rgb, fade);
            }
            sum += color * tap.rgb;
        }
    }
    return vec4<f32>(sum, center.a);
}

@fragment
fn fs_x(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return diffusion(vec2<i32>(p.xy), vec2<i32>(1,0));
}
@fragment
fn fs_y(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return diffusion(vec2<i32>(p.xy), vec2<i32>(0,1));
}
