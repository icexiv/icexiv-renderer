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
    return clamp(7. * (1. - sharp*sharp) + bias, 0., 7.);
}

fn probe_sample(d: vec3<f32>, layer: i32, level: f32) -> vec4<f32> {
    let raw = textureSampleLevel(env_cube_array, linear_clamp, d, layer, level);
    return vec4<f32>(raw.rgb * raw.rgb / (raw.a + 0.0001), raw.a);
}

fn probe_radiance(base: vec3<f32>, ray: vec3<f32>, roughness: f32) -> vec3<f32> {
    let params = camera.env_probe;
    if params.x <= 0. { return base; }
    let d = probe_direction(ray, camera.env_rotation, params.y);
    let level = probe_level(roughness, params.z);
    var p = probe_sample(d, 0, level);
    if params.w > 0. {
        let b = probe_sample(d, 1, level);
        // A transparent BC edge can carry residual RGB. Never give this
        // radiance the other layer's coverage during a transition.
        if min(p.a, b.a) < 1. / 255. {
            return mix(mix(base, p.rgb * params.x, p.a), mix(base, b.rgb * params.x, b.a), params.w);
        }
        p = mix(p, b, params.w);
    }
    // Specular endpoint of AmbientParam[5].z, using the current sky as the base.
    return mix(base, p.rgb * params.x, p.a);
}
