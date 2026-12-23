import package::bindings::{camera, linear_clamp};

@group(0) @binding(11) var env_cube_array: texture_cube_array<f32>;

fn probe_direction(ray: vec3<f32>, q: vec4<f32>, yaw: f32) -> vec3<f32> {
    let d = ray + 2. * cross(q.xyz, cross(q.xyz, ray) + q.w * ray);
    let c = cos(yaw);
    let s = sin(yaw);
    return vec3<f32>(c*d.x + s*d.z, d.y, c*d.z - s*d.x);
}

fn probe_level(roughness: f32, bias: f32) -> f32 {
    let sharp = 1. - saturate(roughness);
    return clamp(6. * (1. - sharp*sharp) + bias, 0., 6.);
}

fn probe_sample(d: vec3<f32>, layer: i32, level: f32) -> vec4<f32> {
    let raw = textureSampleLevel(env_cube_array, linear_clamp, d, layer, level);
    return vec4<f32>(raw.rgb * raw.rgb / (raw.a + 0.0001), raw.a);
}

fn probe_compose(base: vec3<f32>, amb1: vec3<f32>, sample: vec4<f32>, gain: f32, b5_y: f32, b5_z: f32) -> vec3<f32> {
    let c = sample.rgb * gain + vec3<f32>(b5_y);
    let mul_branch = mix(base, amb1 * c, sample.a);
    let rep_branch = mix(base, c, sample.a);
    return mix(2.3561945 * mul_branch, rep_branch, b5_z);
}

fn probe_radiance(base: vec3<f32>, amb1: vec3<f32>, ray: vec3<f32>, roughness: f32) -> vec3<f32> {
    let params = camera.env_probe;
    if params.x <= 0. { return base; }
    let b5_y = bitcast<f32>(camera.local_counts.z);
    let b5_z = 1. - bitcast<f32>(camera.local_counts.w);
    let d = probe_direction(ray, camera.env_rotation, params.y);
    let level = probe_level(roughness, params.z);
    var p = probe_sample(d, 0, level);
    if params.w > 0. {
        let b = probe_sample(d, 1, level);
        // A transparent BC edge can carry residual RGB. Never give this
        // radiance the other layer's coverage during a transition.
        if min(p.a, b.a) < 1. / 255. {
            return mix(
                probe_compose(base, amb1, p, params.x, b5_y, b5_z),
                probe_compose(base, amb1, b, params.x, b5_y, b5_z),
                params.w,
            );
        }
        p = mix(p, b, params.w);
    }
    // Full AmbientParam[5] blend (character.3:478-522, characterreflection.3:410-417).
    return probe_compose(base, amb1, p, params.x, b5_y, b5_z);
}
