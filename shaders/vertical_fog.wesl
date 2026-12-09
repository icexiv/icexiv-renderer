import package::world_environment::weather_fog;
import package::bindings::{FragmentOutput, VertexInput, camera, material, mask_texture, mask_sampler};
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
        let n = textureSample(mask_texture, mask_sampler, input.noise_uv).b;
        let limits = layer.x * vec2<f32>(1. - layer.y, 1. + layer.y);
        let h = max(height - mix(limits.y, limits.x, n), 0.);
        let pattern = textureSample(mask_texture, mask_sampler, mix(input.layers.zw, input.layers.xy, n)).rg;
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
    return vec4<f32>(weather_fog(camera, color, input.world_position), alpha);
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
