import package::vfx_decal_gbuffer::{MaterialDecalOutput, project_material_decal};
import package::vfx_decal_common::{DecalVertexOutput, decal_blend, decal_multiply, decal_screen, vs_decal};

@group(2) @binding(1) var decal_depth: texture_depth_2d;
@group(2) @binding(8) var scene_depth: texture_depth_2d;

fn receiver_depth(input: DecalVertexOutput, level: i32) -> f32 {
    let coord = vec2<i32>(input.clip_position.xy);
    let depth = textureLoad(decal_depth, coord, level);
    if depth >= 1.0 || depth > textureLoad(scene_depth, coord, level) {
        discard;
    }
    return depth;
}

@fragment
fn fs_decal_multiply(input: DecalVertexOutput) -> @location(0) vec4<f32> {
    return decal_multiply(input, receiver_depth(input, 0));
}

@fragment
fn fs_decal_screen(input: DecalVertexOutput) -> @location(0) vec4<f32> {
    return decal_screen(input, receiver_depth(input, 0));
}

@fragment
fn fs_decal_blend(input: DecalVertexOutput) -> @location(0) vec4<f32> {
    return decal_blend(input, receiver_depth(input, 0));
}

@fragment
fn fs_material_decal(input: DecalVertexOutput) -> MaterialDecalOutput {
    let depth = textureLoad(decal_depth, vec2<i32>(input.clip_position.xy), 0);
    if depth >= 1.0 { discard; }
    return project_material_decal(input, depth);
}
