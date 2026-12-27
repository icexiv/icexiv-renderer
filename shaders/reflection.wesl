import package::camera::camera;
import package::bindings::linear_clamp;

@group(0) @binding(11) var env_cube_array: texture_cube_array<f32>;

struct ProbeVolume {
    inv_row0: vec4<f32>,
    inv_row1: vec4<f32>,
    inv_row2: vec4<f32>,
    // x: shape (0=Box, 1=Ellipsoid, 2=Cylinder), y: inv_fade, z: cube layer, w: weight_scale
    shape_fade_layer: vec4<f32>,
};

struct ProbeVolumeTable {
    // x: active volume count (0..=64), y: fallback layer, z: cube count, w: flags
    header: vec4<u32>,
    volumes: array<ProbeVolume, 64>,
};

@group(0) @binding(14) var<uniform> probe_volumes: ProbeVolumeTable;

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

fn probe_volume_weight(v: ProbeVolume, world_pos: vec3<f32>) -> f32 {
    let p4 = vec4<f32>(world_pos, 1.0);
    let local = abs(vec3<f32>(
        dot(v.inv_row0, p4),
        dot(v.inv_row1, p4),
        dot(v.inv_row2, p4),
    ));
    var dist = min(min(1.0 - local.x, 1.0 - local.y), 1.0 - local.z);
    if v.shape_fade_layer.x > 1.5 {
        // Cylinder: radius in XZ and height in Y.
        dist = 1.0 - max(length(local.xz), local.y);
    } else if v.shape_fade_layer.x > 0.5 {
        // Ellipsoid / sphere in normalized local space.
        dist = 1.0 - length(local);
    }
    if dist <= 0.0 {
        return 0.0;
    }
    let t = saturate(dist * v.shape_fade_layer.y);
    return t * t * (3.0 - 2.0 * t) * v.shape_fade_layer.w;
}

fn probe_radiance_pair(
    base: vec3<f32>,
    amb1: vec3<f32>,
    d: vec3<f32>,
    level: f32,
    gain: f32,
    blend: f32,
    b5_y: f32,
    b5_z: f32,
) -> vec3<f32> {
    var p = probe_sample(d, 0, level);
    if blend > 0. {
        let b = probe_sample(d, 1, level);
        // A transparent BC edge can carry residual RGB. Never give this
        // radiance the other layer's coverage during a transition.
        if min(p.a, b.a) < 1. / 255. {
            return mix(
                probe_compose(base, amb1, p, gain, b5_y, b5_z),
                probe_compose(base, amb1, b, gain, b5_y, b5_z),
                blend,
            );
        }
        p = mix(p, b, blend);
    }
    // Full AmbientParam[5] blend (character.3:478-522, characterreflection.3:410-417).
    return probe_compose(base, amb1, p, gain, b5_y, b5_z);
}

// Evaluate environment reflection probes. When local EnvLocation volumes are
// uploaded (bg_composite.0:209-483), evaluate per-pixel Box/Ellipsoid/Cylinder
// weights without box projection and blend the top-3 distinct probe layers.
fn probe_radiance(
    base: vec3<f32>,
    amb1: vec3<f32>,
    ray: vec3<f32>,
    roughness: f32,
    world_pos: vec3<f32>,
) -> vec3<f32> {
    let params = camera.env_probe;
    if params.x <= 0. { return base; }
    let b5_y = bitcast<f32>(camera.local_counts.z);
    let b5_z = 1. - bitcast<f32>(camera.local_counts.w);
    let d = probe_direction(ray, camera.env_rotation, params.y);
    let level = probe_level(roughness, params.z);

    let volume_count = min(probe_volumes.header.x, 64u);
    if volume_count == 0u {
        return probe_radiance_pair(base, amb1, d, level, params.x, params.w, b5_y, b5_z);
    }

    var w0 = 0.0;
    var w1 = 0.0;
    var w2 = 0.0;
    var l0 = -1;
    var l1 = -1;
    var l2 = -1;

    for (var i = 0u; i < volume_count; i++) {
        let v = probe_volumes.volumes[i];
        let w = probe_volume_weight(v, world_pos);
        if w <= 0.0 {
            continue;
        }
        let layer = i32(round(v.shape_fade_layer.z));
        // Deduplicate multiple volumes referencing the same EnvLocation cube (keep max weight).
        if layer == l0 {
            w0 = max(w0, w);
        } else if layer == l1 {
            w1 = max(w1, w);
            if w1 > w0 {
                let tw = w0; w0 = w1; w1 = tw;
                let tl = l0; l0 = l1; l1 = tl;
            }
        } else if layer == l2 {
            w2 = max(w2, w);
            if w2 > w1 {
                let tw = w1; w1 = w2; w2 = tw;
                let tl = l1; l1 = l2; l2 = tl;
                if w1 > w0 {
                    let tw2 = w0; w0 = w1; w1 = tw2;
                    let tl2 = l0; l0 = l1; l1 = tl2;
                }
            }
        } else if w > w0 {
            w2 = w1; l2 = l1;
            w1 = w0; l1 = l0;
            w0 = w;  l0 = layer;
        } else if w > w1 {
            w2 = w1; l2 = l1;
            w1 = w;  l1 = layer;
        } else if w > w2 {
            w2 = w;  l2 = layer;
        }
    }

    if w0 <= 0.0 {
        return probe_radiance_pair(base, amb1, d, level, params.x, params.w, b5_y, b5_z);
    }

    // Compose each sampled cube with AmbientParam[5] before blending so BC7
    // transparent edges never bleed residual RGB across overlapping volumes.
    let c0 = probe_compose(base, amb1, probe_sample(d, l0, level), params.x, b5_y, b5_z);
    var acc = c0 * w0;
    var w_sum = w0;
    if w1 > 0.0 {
        let c1 = probe_compose(base, amb1, probe_sample(d, l1, level), params.x, b5_y, b5_z);
        acc += c1 * w1;
        w_sum += w1;
    }
    if w2 > 0.0 {
        let c2 = probe_compose(base, amb1, probe_sample(d, l2, level), params.x, b5_y, b5_z);
        acc += c2 * w2;
        w_sum += w2;
    }
    if w_sum < 1.0 {
        let fallback = probe_radiance_pair(base, amb1, d, level, params.x, params.w, b5_y, b5_z);
        return acc + fallback * (1.0 - w_sum);
    }
    return acc / w_sum;
}
