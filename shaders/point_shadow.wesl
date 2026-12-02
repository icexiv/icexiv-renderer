// Projected depths for the two scene point-light slots. Apricot's document
// lighting constants do not carry an omni shadow map.
import package::camera::Camera;
@group(0) @binding(2) var<storage, read> point_shadow_depth: array<f32>;

// The 128-square faces of -omni_shadow_index_table.tex each contain two flat
// triangles. Four words reproduce its quantization on the diagonal. The index
// is the pointlighting.shpk decoder dot(GBA, (1, 2, 3)).
fn point_shadow_face(direction: vec3<f32>) -> u32 {
    let a = abs(direction);
    var face = 0u;
    var st = vec2<f32>(0.);
    if a.x >= a.y && a.x >= a.z {
        face = select(1u, 0u, direction.x >= 0.);
        st = vec2<f32>(select(direction.z, -direction.z, face == 0u), -direction.y) / max(a.x, 1e-10);
    } else if a.y >= a.z {
        face = select(3u, 2u, direction.y >= 0.);
        st = vec2<f32>(direction.x, select(-direction.z, direction.z, face == 2u)) / a.y;
    } else {
        face = select(5u, 4u, direction.z >= 0.);
        st = vec2<f32>(select(-direction.x, direction.x, face == 4u), -direction.y) / a.z;
    }
    let xy = vec2<u32>(clamp((st + 1.) * 64., vec2<f32>(0.), vec2<f32>(127.)));
    let y = select(xy.y, 127u - xy.y, face >= 4u);
    let first = array<u32,6>(2u,3u,0u,3u,0u,1u)[face];
    let second = array<u32,6>(1u,0u,1u,2u,2u,3u)[face];
    if xy.x != y { return select(first, second, xy.x > y); }
    if (face == 0u && y == 127u) || (face == 2u && y == 0u) || (face == 4u && xy.y == 127u) { return 3u; }
    if face == 2u && y == 127u { return 2u; }
    if face >= 4u { return second; }
    let row = select(y, 127u - y, face == 3u);
    let tie = array<u32,4>(0x00182152u,0x00100008u,0x040000c0u,0x05298284u)[row >> 5u];
    let bit = (tie >> (row & 31u)) & 1u;
    return select(first, second, (bit != 0u) != (face == 2u));
}

fn point_shadow_compare(slot: u32, pixel: vec2<u32>, depth: f32, width: u32) -> f32 {
    let index = (slot * width + pixel.y) * width + pixel.x;
    return select(0., 1., depth <= point_shadow_depth[index]);
}

fn model_point_visibility(camera: Camera, world: vec3<f32>, normal: vec3<f32>) -> vec2<f32> {
    var visibility = vec2<f32>(1.);
    for (var i = 0u; i < 2u; i++) {
        let face_size = camera.point_shadow_size[i];
        if face_size == 0u { continue; }
        let direction = world - camera.point_position[i].xyz;
        let face = point_shadow_face(direction);
        let clip = camera.point_shadow_projection[i * 4u + face] * vec4<f32>(world, 1.);
        if clip.w <= 0. { continue; }
        let ndc = clip.xyz / clip.w;
        let tile = vec2<u32>(face & 1u, face >> 1u) * face_size;
        let uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
        let position = vec2<f32>(tile) + clamp(uv * f32(face_size), vec2<f32>(1.), vec2<f32>(f32(face_size) - 1.)) - 0.5;
        let pixel = vec2<u32>(floor(position));
        let f = fract(position);
        let z = clamp(ndc.z, 0., 1.);
        let width = 2u * face_size;
        for (var caster_kind = 0u; caster_kind < 2u; caster_kind++) {
            if (camera.point_shadow_size[i + 2u] & (1u << caster_kind)) == 0u { continue; }
            let atlas = i * 2u + caster_kind;
            let fraction = mix(
                mix(point_shadow_compare(atlas, pixel, z, width), point_shadow_compare(atlas, pixel + vec2<u32>(1,0), z, width), f.x),
                mix(point_shadow_compare(atlas, pixel + vec2<u32>(0,1), z, width), point_shadow_compare(atlas, pixel + vec2<u32>(1,1), z, width), f.x), f.y);
            visibility[i] = min(visibility[i], fraction);
        }
    }
    return visibility;
}
