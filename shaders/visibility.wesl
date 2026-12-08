// Point and directional maps and screen visibility share one storage binding.
// This leaves all sampled texture slots available to the material on WebGPU.
import package::bindings::camera;

@group(0) @binding(2) var<storage, read> visibility_words: array<f32>;

const RECEIVER_DEPTH_BIAS_TEXELS = 0.65;

fn cascade_pcf(layer: u32, world: vec3<f32>, normal: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>) -> f32 {
    let side = camera.visibility_layout.y;
    let texel = camera.cascade_params[2u + layer];
    let light = normalize(camera.light_dir.xyz);
    let n = normalize(normal);
    let offset = n * sign(dot(n, light)) * texel * (1. - abs(dot(n, light))) + light * texel * RECEIVER_DEPTH_BIAS_TEXELS;
    let clip = camera.cascade_projection[layer] * vec4<f32>(world + offset, 1.);
    let uv = clip.xy * vec2<f32>(0.5,-0.5) + 0.5;
    if any(uv < vec2<f32>(0.)) || any(uv > vec2<f32>(1.)) || clip.z < 0. || clip.z > 1. { return 1.; }
    // Compare each tap against the receiver plane at that texel center.
    // A constant reference depth makes a flat, obliquely lit floor shadow itself.
    let vp = camera.cascade_projection[layer];
    let plane = cross((vp * vec4<f32>(dx, 0.)).xyz, (vp * vec4<f32>(dy, 0.)).xyz);
    var gradient = vec2<f32>(0.);
    if abs(plane.z) > 1e-12 { gradient = clamp(-plane.xy / plane.z, vec2<f32>(-2.), vec2<f32>(2.)); }
    let center = vec2<i32>(uv * f32(side));
    var sum = 0.;
    let start = camera.visibility_layout.x + layer * side * side;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let p = vec2<u32>(clamp(center + vec2<i32>(x,y), vec2<i32>(0), vec2<i32>(i32(side)-1)));
            let delta_uv = (vec2<f32>(p) + 0.5) / f32(side) - uv;
            let reference = clip.z + dot(gradient, delta_uv * vec2<f32>(2., -2.));
            sum += select(0., 1., reference <= visibility_words[start + p.y * side + p.x]);
        }
    }
    return sum / 9.;
}

fn directional_visibility(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    if camera.visibility_layout.y == 0u { return 1.; }
    let dx = dpdx(world);
    let dy = dpdy(world);
    let depth = dot(camera.camera_position.xyz - world, camera.view_dir.xyz);
    let far_weight = smoothstep(camera.cascade_params.x - camera.cascade_params.y,
        camera.cascade_params.x + camera.cascade_params.y, depth);
    if far_weight == 0. { return cascade_pcf(0u, world, normal, dx, dy); }
    if far_weight == 1. { return cascade_pcf(1u, world, normal, dx, dy); }
    return mix(cascade_pcf(0u, world, normal, dx, dy), cascade_pcf(1u, world, normal, dx, dy), far_weight);
}

fn screen_visibility(pixel: vec4<f32>) -> f32 {
    if camera.visibility_layout.w == 0u { return 1.; }
    let p = vec2<u32>(min(pixel.xy / camera.viewport.xy * camera.occlusion_params.xy, camera.occlusion_params.xy - 1.));
    let index = camera.visibility_layout.z + p.y * camera.visibility_layout.w + p.x * 2u;
    // Alpha-blended foreground layers should not inherit an opaque surface's AO.
    let view_depth = 1. / max(pixel.w, 1e-8);
    let delta = abs(visibility_words[index + 1u] - view_depth);
    return mix(visibility_words[index], 1., smoothstep(0.05, 0.35, delta / camera.occlusion_params.z));
}
