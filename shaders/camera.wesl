import package::camera_types::{Camera, GpuLight};

@group(0) @binding(0)
var<uniform> camera: Camera;


// Retail common/graphics/texture/-attenuation.tex (256x1 R8):
// Texels 0..127 (d^2/r^2 <= 0.5) are identically 255 (1.0); texels 128..255
// are packed below as 32 little-endian u32 words (0 additional texture slots).
const ATTEN_LUT_TAIL = array<u32, 32>(
    0xfdfeffffu, 0xf8fafafbu, 0xf3f4f5f7u, 0xedeef0f1u,
    0xe6e7e9ebu, 0xdfe0e2e5u, 0xd7d9dbddu, 0xcfd1d3d5u,
    0xc6c9cbccu, 0xbec0c2c4u, 0xb4b6b8bbu, 0xabaeb0b2u,
    0xa1a3a6a9u, 0x979a9d9eu, 0x8d8f9295u, 0x8386888bu,
    0x7a7c7e81u, 0x6f717477u, 0x65686a6du, 0x5b5e6163u,
    0x52545659u, 0x484b4d4fu, 0x40414446u, 0x37383b3du,
    0x2e303234u, 0x26282a2cu, 0x1f212224u, 0x17191b1cu,
    0x11121416u, 0x0b0c0d0fu, 0x0607090au, 0x01020405u,
);

fn attenuation_lut_texel(idx: u32) -> f32 {
    if idx < 128u { return 1.; }
    let tail = min(idx - 128u, 127u);
    let word = ATTEN_LUT_TAIL[tail >> 2u];
    return f32((word >> ((tail & 3u) * 8u)) & 255u) / 255.;
}

fn attenuation_lut(u: f32) -> f32 {
    if u <= 0.5 { return 1.; }
    if u >= 1. { return 0.; }
    let pos = clamp(u * 255., 0., 255.);
    let i0 = u32(floor(pos));
    let i1 = min(i0 + 1u, 255u);
    return mix(attenuation_lut_texel(i0), attenuation_lut_texel(i1), fract(pos));
}

fn local_attenuation(light: GpuLight, d: f32, toward_light: vec3<f32>) -> f32 {
    if light.radius == 0. { return min(1., light.color.w / pow(d, light.position.w)); }
    let u = (d * d) / (light.radius * light.radius);
    if u >= 1. { return 0.; }
    // pointlighting / spotlighting ApplyAttenuation: saturate(LUT(d^2/r^2) * scale / d^p).
    let dist_atten = saturate(attenuation_lut(u) * light.color.w / pow(max(d, 1e-3), light.position.w));
    if light.cone.w < 0. { return dist_atten; }
    let cos_theta = dot(-toward_light, light.cone.xyz);
    if cos_theta <= light.cone.w { return 0.; }
    // spotlighting.shpk PS32 insn 50-57: linear cone ramp saturate((cos - outer) / (inner - outer)).
    let cone = saturate((cos_theta - light.cone.w) / max(light.inner_cos - light.cone.w, 1e-5));
    return dist_atten * cone;
}

fn directional_effects(normal: vec3<f32>) -> vec3<f32> {
    var result = vec3<f32>(0.);
    for (var i = 0u; i < 2u; i++) {
        result += camera.directional_ambient[i].rgb + camera.directional_color[i].rgb
            * clamp(dot(normal, camera.directional_vector[i].xyz), 0., 1.);
    }
    return result;
}

// Apricot document lighting has no shadow atlas.
fn effector_irradiance(normal: vec3<f32>, world_position: vec3<f32>) -> vec3<f32> {
    var result = vec3<f32>(0.);
    let count = camera.local_counts.x;
    for (var i = 0u; i < count; i++) {
        let light = camera.local_lights[i];
        let offset = light.position.xyz - world_position;
        let d = max(length(offset), 1e-3);
        let l = offset/d;
        result += light.color.rgb * clamp(dot(normal,l),0.,1.) * local_attenuation(light,d,l);
    }
    return result + directional_effects(normal);
}
