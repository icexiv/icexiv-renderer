// Shared CPU CameraUniform layout for model, VFX and decal shaders.
struct GpuLight {
    position: vec4<f32>, // xyz, AVFX exponent
    color: vec4<f32>, // RGB intensity, AVFX reach
    cone: vec4<f32>, // unit direction, outer cosine or -1 for point
    inner_cos: f32,
    radius: f32, // 0 selects AVFX attenuation
    shadow_slot: u32,
    padding: u32,
};

struct Camera {
    view_proj: mat4x4<f32>,
    inverse_view_proj: mat4x4<f32>,
    light_dir: vec4<f32>,
    view_dir: vec4<f32>,
    camera_position: vec4<f32>,
    options: vec4<f32>, // x: normal mapping, y: normal y sign, z: uv scroll time, w: debug mode
    dynamic_emissive_color: vec4<f32>, // xyz dynamic emissive, w Common[2].x specular glare
    instance_env_parameter: vec4<f32>, // x: runtime InstanceParameter.m_EnvParameter.w
    viewport: vec4<f32>, // x/y framebuffer dimensions in pixels, z: key light scale, w: ambient scale
    view_right: vec4<f32>, // view rotation axes, before projection
    view_up: vec4<f32>,
    particle_tone: vec4<f32>, // T.x, T.w, center sample red, unused
    local_lights: array<GpuLight, 16>,
    local_counts: vec4<u32>,
    directional_vector: array<vec4<f32>, 2>,
    directional_color: array<vec4<f32>, 2>,
    directional_ambient: array<vec4<f32>, 2>,
    shadow_projection: array<mat4x4<f32>, 16>,
    shadow_info: array<vec4<u32>, 4>, // light index, spot, caster mask, first depth layer
    weather_key: vec4<f32>,
    weather_fill: vec4<f32>,
    weather_sh: array<vec4<f32>, 9>,
    weather_fog: vec4<f32>,
    weather_fog_color: vec4<f32>,
    weather_fog_second: vec4<f32>,
    weather_fog_scatter: vec4<f32>,
    cascade_projection: array<mat4x4<f32>, 4>,
    cascade_texels: vec4<f32>,
    cascade_splits: vec4<f32>,
    cascade_focus: vec4<f32>,
    cascade_params: vec4<f32>, // slice count, blend half-width, filter, light depth span
    wave_area: vec4<f32>, // world XZ center, inverse radius, saturation
    wave_params: vec4<f32>, // sample scale, bend amplitude, PbrParameterCommon[0].z, material diffusion
    occlusion_params: vec4<f32>, // AO width, height, world sampling radius, GTAO
    bg_wind: vec4<f32>, // secondary displacement xyz, phase rate w
    vertical_fog_instance: array<vec4<f32>, 2>, // near/far RGB, base/additional opacity
    env_rotation: vec4<f32>, // normalized world-to-cube quaternion XYZW
    material_optics: vec4<f32>, // skin diffusion, water reflection, uniform wetness, mirror
    water_plane: vec4<f32>,
    env_probe: vec4<f32>, // gain, Y rotation, mip bias, secondary weight

};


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

fn directional_effects(camera: Camera, normal: vec3<f32>) -> vec3<f32> {
    var result = vec3<f32>(0.);
    for (var i = 0u; i < 2u; i++) {
        result += camera.directional_ambient[i].rgb + camera.directional_color[i].rgb
            * clamp(dot(normal, camera.directional_vector[i].xyz), 0., 1.);
    }
    return result;
}

// Apricot document lighting has no shadow atlas.
fn effector_irradiance(camera: Camera, normal: vec3<f32>, world_position: vec3<f32>) -> vec3<f32> {
    var result = vec3<f32>(0.);
    for (var i = 0u; i < camera.local_counts.x; i++) {
        let light = camera.local_lights[i];
        let offset = light.position.xyz - world_position;
        let d = max(length(offset), 1e-3);
        let l = offset/d;
        result += light.color.rgb * clamp(dot(normal,l),0.,1.) * local_attenuation(light,d,l);
    }
    return result + directional_effects(camera,normal);
}
