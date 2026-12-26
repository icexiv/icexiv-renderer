import package::bindings::camera;
import package::visibility::{point_shadows, shadow_sampler};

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

fn local_visibility(index: u32, world: vec3<f32>, normal: vec3<f32>, light_dir: vec3<f32>, half_bias: bool, is_chara: bool) -> f32 {
    let light = camera.local_lights[index];
    let slot = light.shadow_slot;
    if slot >= 4u { return 1.; }
    let info = camera.shadow_info[slot];
    if info.x != index || info.z == 0u { return 1.; }
    // pointlighting.1:57-80 / spotlighting.1:52-75 (`g_ShadowBiasParameter`):
    // cb.x = local Chara bias (0.0), cb.y = BG bias (0.05), cb.z = 1 - angle/90 (1.0),
    // halved on hair/fur (0.025).
    let n_len = max(length(normal), 1e-6);
    let n_unit = normal / n_len;
    let cb_x = camera.directional_vector[0].w;
    let cb_y = camera.directional_vector[1].w;
    let cb_z = max(camera.directional_color[0].w, 1e-4);
    let raw_bias = select(cb_y, cb_x, is_chara);
    let base_bias = select(raw_bias, raw_bias * 0.5, half_bias);
    let slope = 1. - saturate(abs(dot(n_unit, light_dir)) / cb_z);
    let biased_world = world + n_unit * (base_bias * slope);
    var face = 0u;
    let width = textureDimensions(point_shadows).x;
    var side = width;
    if info.y == 0u {
        side = width/2u;
        face = point_shadow_face(biased_world-light.position.xyz);
    }
    let clip = camera.shadow_projection[slot*4u+face] * vec4<f32>(biased_world,1.);
    if clip.w <= 0. { return 1.; }
    let ndc = clip.xyz / clip.w;
    if info.y != 0u && (any(abs(ndc.xy)>vec2<f32>(1.)) || ndc.z<0. || ndc.z>1.) { return 1.; }
    let tile = vec2<u32>(face & 1u, face >> 1u) * side;
    let uv = ndc.xy * vec2<f32>(0.5, -0.5) + 0.5;
    let position = vec2<f32>(tile) + clamp(uv * f32(side), vec2<f32>(1.), vec2<f32>(f32(side)-1.));
    let persp_bias = bitcast<f32>(light.padding) / f32(side);
    let z_ref = clamp(ndc.z - persp_bias, 0., 1.);
    var visibility = 1.;
    for (var kind = 0u; kind < 2u; kind++) {
        if (info.z & (1u << kind)) == 0u { continue; }
        let fraction = textureSampleCompareLevel(point_shadows,shadow_sampler,position/f32(width),
            info.w+kind,z_ref);
        visibility = min(visibility, fraction);
    }
    return visibility;
}
