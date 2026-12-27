import package::world_environment::{weather_background, retail_background};
import package::camera::camera;
import package::bindings::{base_color_texture, normal_texture, mask_texture, emissive_texture, linear_repeat};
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

struct SkyOutput {
    @location(0) color: vec4<f32>,
    @location(1) glare_delta: vec4<f32>,
};

fn sky_output(rgb: vec3<f32>) -> SkyOutput {
    // Non-sun sky carries o0.w = 0 (no bloom); only HDR sun peaks (> 1.0) bloom.
    let peak = max(rgb.r, max(rgb.g, rgb.b));
    let ratio = smoothstep(0., 1., peak - 1.);
    return SkyOutput(vec4<f32>(rgb, 1.), vec4<f32>(rgb * (ratio - 1.), 1.));
}

@fragment
fn fs_weather_sky(@builtin(position) pos: vec4<f32>) -> SkyOutput {
    return sky_output(weather_background(sky_ray(pos)));
}

@fragment
fn fs_retail_sky(@builtin(position) pos: vec4<f32>) -> SkyOutput {
    return sky_output(retail_background(sky_ray(pos), base_color_texture, normal_texture, mask_texture, emissive_texture, linear_repeat));
}
