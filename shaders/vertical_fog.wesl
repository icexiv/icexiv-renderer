// Main view of verticalfog.shpk. The preview uses neutral weather lighting,
// a unit instance opacity multiplier, and the package's default scene key.
import package::bindings::{FragmentOutput, VertexInput, camera, material};
import package::skinning::joint_data;

@group(3) @binding(0) var scene_depth: texture_depth_2d;
@group(3) @binding(1) var scene_depth_ms: texture_depth_multisampled_2d;

struct FogVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) height_radius_alpha: vec3<f32>,
};

@vertex
fn vs_main(input: VertexInput) -> FogVertex {
    let world = joint_data.world * vec4<f32>(input.position, 1.0);
    return FogVertex(camera.view_proj * world, vec3<f32>(world.y, length(input.position.xz), input.color.a));
}

fn fog_layer(input: FogVertex, depth: f32) -> vec4<f32> {
    let ndc = input.position.xy / camera.viewport.xy * vec2<f32>(2., -2.) + vec2<f32>(-1., 1.);
    let receiver = camera.inverse_view_proj * vec4<f32>(ndc, depth, 1.);
    let params = material.fog_params;
    let thickness = (input.height_radius_alpha.x - receiver.y / receiver.w) * params.x;
    var alpha = min(max(thickness, 0.), material.fog_color.a);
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
    return vec4<f32>(material.fog_color.rgb, alpha);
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
