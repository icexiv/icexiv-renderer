import package::camera::camera;
import package::bindings::{VertexOutput, environment_cube, linear_repeat, material};

// The crystal pass reconstructs its own world normal from the signed MDL bitangent.
// Its normal-map Y follows the bitangent, independently of the studio lighting convention.
fn crystal_normal(input: VertexOutput, rg: vec2<f32>) -> vec3<f32> {
    let n = normalize(input.normal);
    let tangent = cross(input.bitangent.xyz, n);
    if camera.options.x < 0.5 || material.params.z < 0.5 || dot(tangent, tangent) < 1e-8 {
        return n;
    }
    let xy = rg - vec2<f32>(0.5);
    let z = sqrt(max(0.25 - dot(xy, xy), 1e-6));
    let t = normalize(tangent) * sign(input.bitangent.w);
    let b = normalize(input.bitangent.xyz);
    return normalize((t * xy.x + b * xy.y) * material.shader_params.x + n * z);
}

// crystal.shpk samples explicit LOD zero and squares the RGB before the material blend.
// PS3 projects the reflection on the world-to-environment axes (cb2[55..57]).
fn crystal_base_color(base: vec3<f32>, view: vec3<f32>, normal: vec3<f32>, blend: f32, rotation: vec4<f32>) -> vec3<f32> {
    let r = reflect(-view, normal);
    let direction = r + 2. * cross(rotation.xyz, cross(rotation.xyz, r) + rotation.w * r);
    let env = textureSampleLevel(environment_cube, linear_repeat, direction, 0.0).rgb;
    return mix(base, env * env, blend);
}
