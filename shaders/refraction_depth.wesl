// Single-sample scene depth snapshot for screen-space glass/water refraction.
// In 4x MSAA, taking the nearest (minimum) depth across samples conservatively
// rejects mixed foreground/background edge pixels from leaking into refraction.

import package::camera::Camera;
@group(0) @binding(2) var caustics: texture_3d<f32>;
@group(0) @binding(3) var periodic: sampler;
@group(0) @binding(4) var<uniform> camera: Camera;

// Keep exact depth bits and two filtered material phases at the same receiver
// texel. The model pass can then reject each tap before it filters the light.
fn receiver(pos: vec4<f32>, depth: f32) -> vec2<u32> {
    var light = vec2<f32>(0.);
    if depth < 0.999999 && textureDimensions(caustics).z > 1u {
        let uv = pos.xy / camera.viewport.xy;
        let h = camera.inverse_view_proj * vec4<f32>(uv * vec2<f32>(2., -2.) + vec2<f32>(-1., 1.), depth, 1.);
        let bed = h.xz / h.w;
        light.x = textureSampleLevel(caustics, periodic, vec3<f32>(bed * 0.28, camera.options.z * 0.25), 0.).r;
        light.y = textureSampleLevel(caustics, periodic, vec3<f32>(bed * 0.4, camera.options.z * 0.4), 0.).r;
    }
    return vec2<u32>(bitcast<u32>(depth), pack2x16unorm(light));
}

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
fn fs_depth_1x(@builtin(position) pos: vec4<f32>) -> @location(0) vec2<u32> {
    return receiver(pos, textureLoad(scene_depth, vec2<i32>(pos.xy), 0));
}

@fragment
fn fs_depth_4x(@builtin(position) pos: vec4<f32>) -> @location(0) vec2<u32> {
    let p = vec2<i32>(pos.xy);
    let d0 = textureLoad(scene_depth_ms, p, 0);
    let d1 = textureLoad(scene_depth_ms, p, 1);
    let d2 = textureLoad(scene_depth_ms, p, 2);
    let d3 = textureLoad(scene_depth_ms, p, 3);
    return receiver(pos, min(min(d0, d1), min(d2, d3)));
}
