// Single-sample scene depth snapshot for screen-space glass/water refraction.
// In 4x MSAA, taking the nearest (minimum) depth across samples conservatively
// rejects mixed foreground/background edge pixels from leaking into refraction.

@group(0) @binding(0) var scene_depth: texture_depth_2d;
@group(0) @binding(1) var scene_depth_ms: texture_depth_multisampled_2d;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(positions[index], 0.0, 1.0);
}

@fragment
fn fs_depth_1x(@builtin(position) pos: vec4<f32>) -> @location(0) f32 {
    return textureLoad(scene_depth, vec2<i32>(pos.xy), 0);
}

@fragment
fn fs_depth_4x(@builtin(position) pos: vec4<f32>) -> @location(0) f32 {
    let p = vec2<i32>(pos.xy);
    let d0 = textureLoad(scene_depth_ms, p, 0);
    let d1 = textureLoad(scene_depth_ms, p, 1);
    let d2 = textureLoad(scene_depth_ms, p, 2);
    let d3 = textureLoad(scene_depth_ms, p, 3);
    return min(min(d0, d1), min(d2, d3));
}
