import package::world_environment::weather_fog;
import package::camera::camera;
import package::bindings::{FragmentOutput, VertexInput, linear_repeat, mask_texture, material};
import package::skinning::joint_data;

@group(3) @binding(0) var scene_depth: texture_depth_2d;
@group(3) @binding(1) var scene_depth_ms: texture_depth_multisampled_2d;

struct FogVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) height_radius_alpha: vec4<f32>,
    @location(1) layers: vec4<f32>,
    @location(2) noise_uv: vec2<f32>,
    @location(3) world_position: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> FogVertex {
    let world = joint_data.world * vec4<f32>(input.position, 1.0);
    let eye_offset = world.xyz - camera.camera_position.xyz;
    let layer = material.fog_layer_depth;
    let projected = eye_offset.xz * layer.x / max(-sign(material.fog_params.x) * eye_offset.y, 0.001);
    let near = world.xz + projected * (1. - layer.y);
    let far = world.xz + projected * (1. + layer.y);
    let scroll = material.fog_layer_scroll;
    let time = camera.options.z / 2048.;
    return FogVertex(camera.view_proj * world, vec4<f32>(world.y, length(input.position.xz), input.color.a, joint_data.bg_environment.w),
        vec4<f32>(near, far) * scroll.z - round(2. * scroll.xy).xyxy * time,
        (near + far) * (0.5 * scroll.z) - round(scroll.xy) * time, world.xyz);
}

// PS0/PS5: t2.r sets a lower bound on extinction, t2.g blends the sky
// into the ambient fog tint only on the alternate two-ramp path.
fn sky_fog(color: vec3f, position: vec3f) -> vec3f {
    let fog = camera.weather_fog;
    if camera.weather_fog_color.w < 0. { return weather_fog(color, position); }
    if camera.weather_key.w == 0. { return color; }
    let delta = position - camera.camera_position.xyz;
    let range = max(length(delta), 1e-4);
    let ray = delta / range;
    let view_z = -dot(delta, camera.view_dir.xyz);
    // RVA 3696d0 generates RG16F from a clipped linear ramp and zero G.
    // cb3[2].zw maps the endpoints to texel centers. Evaluate the ramp directly.
    let cap = camera.weather_sh[6].w;
    let start = camera.weather_sh[7].w;
    let slope = camera.weather_sh[8].w;
    let weight = max(0., min(cap, (view_z - start) * slope));
    let second = camera.weather_fog_second;
    let falloff = max(vec2f(fog.z, second.z) * 0.05, vec2f(1e-4));
    let layers = exp2(clamp((vec2f(fog.y, second.y) - position.y) * falloff * 0.545968354, vec2f(-126.), vec2f(126.)));
    let density = dot(layers, 0.01 * vec2f(fog.x, camera.weather_fog_color.w));
    let travel = max(range - max(fog.w, 0.), 0.);
    let height_weight = 1. - exp2(-density * travel);
    let directional = 1. - exp2(-density * max(travel - second.w, 0.));
    let scatter = camera.weather_fog_scatter;
    let cosine = clamp(dot(ray, camera.light_dir.xyz), -1., 1.);
    let phase = pow(max(cosine, 0.), max(scatter.w, 1.));
    let h = (1.075 * ray.y - 0.075) * 1.274e7;
    let path = sqrt(h * h + 4.07936e11) - h;
    let ambient = camera.weather_fog_color.rgb;
    let air = ambient + vec3f(0.0596831031 * (1. + cosine * cosine) * (1. - exp2(-1e-5 * path)))
        + scatter.rgb * phase * directional;
    // cb3[9] defaults at 369615 and reciprocal interval at 369660.
    let suppression = saturate((0.2 - ray.y) / (0.2 - (-1.))) * 0.5;
    return mix(color, mix(max(ambient, vec3f(0.)) * (1. - suppression), max(air, vec3f(0.)), height_weight),
        max(height_weight, weight));
}

fn fog_layer(input: FogVertex, depth: f32) -> vec4<f32> {
    let ndc = input.position.xy / camera.viewport.xy * vec2<f32>(2., -2.) + vec2<f32>(-1., 1.);
    let receiver = camera.inverse_view_proj * vec4<f32>(ndc, depth, 1.);
    let params = material.fog_params;
    let near = camera.vertical_fog_instance[0];
    let far = camera.vertical_fog_instance[1];
    let layer = material.fog_layer_depth;
    let height = (input.height_radius_alpha.x - receiver.y / receiver.w) * sign(params.x);
    let gain = input.height_radius_alpha.w;
    let thickness = max(height * abs(params.x) * near.a * gain, 0.);
    let base = min(thickness, material.fog_color.a);
    let base_tint = mix(far.rgb, near.rgb, 1. / (1. + layer.w * thickness));
    var color = material.fog_color.rgb * base_tint;
    var alpha = base;
    if far.a > 0. && material.bg_env_modes.w > 0.5 {
        // PS5: B selects the two projected depths and UVs, then mixes G toward R.
        let n = textureSample(mask_texture, linear_repeat, input.noise_uv).b;
        let limits = layer.x * vec2<f32>(1. - layer.y, 1. + layer.y);
        let h = max(height - mix(limits.y, limits.x, n), 0.);
        let pattern = textureSample(mask_texture, linear_repeat, mix(input.layers.zw, input.layers.xy, n)).rg;
        let extra = gain * far.a * saturate(h * layer.z) * mix(pattern.g, pattern.r, n);
        let remain = base * (1. - extra);
        alpha = remain + extra;
        let falloff = 1. / (1. + max(limits * abs(params.x), vec2<f32>(0.)) * layer.w * vec2<f32>(1. - layer.y, 1. + layer.y));
        let tint = mix(far.rgb, near.rgb, mix(falloff.y, falloff.x, n));
        color = mix(material.fog_layer_color.rgb * tint, color, remain / max(base + extra, 0.001));
    }
    if (u32(params.w) & 2u) != 0u {
        let radius = input.height_radius_alpha.y;
        if radius > params.z { discard; }
        if params.y != params.z {
            alpha *= 1. - saturate((radius - params.y) / (params.z - params.y));
        }
    }
    if (u32(params.w) & 1u) != 0u {
        if input.height_radius_alpha.z < 1e-5 { discard; }
        alpha *= input.height_radius_alpha.z;
    }
    if camera.options.w == 13. { return material.debug_color; }
    return vec4<f32>(sky_fog(color, input.world_position), alpha);
}

@fragment
fn fs_vertical_fog(input: FogVertex) -> FragmentOutput {
    let fog = fog_layer(input, textureLoad(scene_depth, vec2<i32>(input.position.xy), 0));
    return FragmentOutput(fog, vec4<f32>(0., 0., 0., fog.a));
}

@fragment
fn fs_vertical_fog_ms(input: FogVertex, @builtin(sample_index) sample_index: u32) -> FragmentOutput {
    let fog = fog_layer(input, textureLoad(scene_depth_ms, vec2<i32>(input.position.xy), i32(sample_index)));
    return FragmentOutput(fog, vec4<f32>(0., 0., 0., fog.a));
}

// VS1/PS1 repeats the geometry without radial/alpha clipping; color writes
// are masked by the second submission's fixed-function state.
@fragment
fn fs_vertical_fog_depth() -> @location(0) vec4<f32> {
    return vec4<f32>(0.);
}
