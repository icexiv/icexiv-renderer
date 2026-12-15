import package::world_environment::{weather_background, retail_background};
import package::bindings::{camera, base_color_texture, normal_texture, mask_texture, emissive_texture, linear_repeat};
@vertex
fn vs_weather_sky(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let positions = array<vec2<f32>, 3>(vec2<f32>(-1., -1.), vec2<f32>(3., -1.), vec2<f32>(-1., 3.));
    return vec4<f32>(positions[index], 1., 1.);
}
fn sky_ray(pos: vec4<f32>) -> vec3<f32> {
    let ndc = pos.xy / camera.viewport.xy * vec2<f32>(2., -2.) + vec2<f32>(-1., 1.);
    let far = camera.inverse_view_proj * vec4<f32>(ndc, 1., 1.);
    return normalize(far.xyz - camera.camera_position.xyz * far.w);
}

@fragment
fn fs_weather_sky(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(weather_background(camera, sky_ray(pos)), 1.);
}

@fragment
fn fs_retail_sky(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(retail_background(camera, sky_ray(pos), base_color_texture, normal_texture, mask_texture, emissive_texture, linear_repeat), 1.);
}
