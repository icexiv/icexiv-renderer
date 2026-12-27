// Single-sample scene depth snapshot for screen-space glass/water refraction.
// In 4x MSAA, taking the nearest (minimum) depth across samples conservatively
// rejects mixed foreground/background edge pixels from leaking into refraction.

import package::camera_types::Camera;
@group(0) @binding(2) var caustics: texture_3d<f32>;
@group(0) @binding(3) var periodic: sampler;
@group(0) @binding(4) var<uniform> camera: Camera;

struct WaterPlanes {
    planes: array<vec4<f32>, 4>,
    count: vec4<u32>,
};
@group(0) @binding(5) var<uniform> water_planes: WaterPlanes;

// Keep exact depth bits and two filtered material phases at the same receiver
// texel. Align caustics projection along the refracted sunlight ray from the
// lowest active water surface above the submerged bed pixel.
fn receiver(pos: vec4<f32>, depth: f32) -> vec2<u32> {
    var light = vec2<f32>(0.);
    if depth < 0.999999 && textureDimensions(caustics).z > 1u {
        let uv = pos.xy / camera.viewport.xy;
        let h = camera.inverse_view_proj * vec4<f32>(uv * vec2<f32>(2., -2.) + vec2<f32>(-1., 1.), depth, 1.);
        let bed_pos = h.xyz / h.w;
        var water_col = 0.0;
        let plane_count = min(water_planes.count.x, 4u);
        if plane_count > 0u {
            var min_above = 1e9;
            for (var k = 0u; k < plane_count; k++) {
                let p = water_planes.planes[k];
                if p.y > 0.0 {
                    let surface_y = -(p.x * bed_pos.x + p.z * bed_pos.z + p.w) / max(p.y, 1e-4);
                    let col = surface_y - bed_pos.y;
                    if col >= 0.0 && col < min_above {
                        min_above = col;
                    }
                }
            }
            if min_above < 1e8 {
                water_col = min_above;
            }
        } else if camera.water_plane.y > 0.0 {
            let p = camera.water_plane;
            let surface_y = -(p.x * bed_pos.x + p.z * bed_pos.z + p.w) / max(p.y, 1e-4);
            water_col = max(surface_y - bed_pos.y, 0.0);
        }
        let sun = normalize(select(camera.light_dir.xyz, -camera.light_dir.xyz, camera.light_dir.y < 0.0));
        let refr_shift = sun.xz / max(abs(sun.y), 0.25) * clamp(water_col, 0.0, 8.0) * 0.35;
        let bed = bed_pos.xz + refr_shift;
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
