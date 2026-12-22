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


fn local_attenuation(light: GpuLight, d: f32, toward_light: vec3<f32>) -> f32 {
    if light.radius == 0. { return min(1., light.color.w / pow(d,light.position.w)); }
    let t = d / light.radius;
    let falloff = max(0.,1.-t*t);
    if light.cone.w < 0. { return falloff*falloff; }
    return falloff*falloff*smoothstep(light.cone.w,light.inner_cos,dot(-toward_light,light.cone.xyz));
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
