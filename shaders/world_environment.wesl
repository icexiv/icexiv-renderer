// Linear sky radiance reconstructed from the nine AMB projection coefficients.
// Their exporter accumulates four times the normalized real basis over a
// sphere average. Multiplication by pi restores the conventional SH integral.
import package::camera::Camera;

fn weather_sh(frame: Camera, d: vec3<f32>, band1: f32, band2: f32) -> vec3<f32> {
    let sh = frame.weather_sh;
    let l0 = sh[0].rgb * 0.282095;
    let l1 = 0.488603 * (sh[1].rgb * d.y + sh[2].rgb * d.z + sh[3].rgb * d.x);
    let l2 = 1.092548 * (sh[4].rgb * d.x * d.y + sh[5].rgb * d.y * d.z + sh[7].rgb * d.x * d.z)
        + 0.315392 * sh[6].rgb * (3. * d.z * d.z - 1.) + 0.546274 * sh[8].rgb * (d.x * d.x - d.y * d.y);
    return max(vec3<f32>(0.), 3.141593 * (l0 + l1 * band1 + l2 * band2));
}

fn weather_sky(frame: Camera, ray: vec3<f32>, roughness: f32) -> vec3<f32> {
    let sharp = 1. - roughness;
    let sky = weather_sh(frame, ray, mix(0.666667, 1., sharp), mix(0.25, 1., sharp));
    let solar_lobe = pow(max(0., dot(ray, frame.light_dir.xyz)), mix(4., 512., sharp * sharp));
    return sky + frame.weather_key.rgb * solar_lobe * mix(0.12, 1., sharp);
}

fn weather_fog(frame: Camera, color: vec3<f32>, position: vec3<f32>) -> vec3<f32> {
    let fog = frame.weather_fog;
    if fog.x <= 0. { return color; }
    let eye = frame.camera_position.xyz;
    let range = distance(eye, position);
    let length_in_fog = max(0., range - fog.w);
    // Both layers share the cutoff and base inscattering color.
    let y = position.y + (eye.y - position.y) * 0.5 * length_in_fog / max(range, 0.0001);
    let density = 0.01 * fog.x * exp2(clamp((fog.y - y) * fog.z * 0.01, -32., 32.));
    let second = frame.weather_fog_second;
    let extinction = density + 0.01 * second.x * exp2(clamp((second.y - y) * second.z * 0.01, -32., 32.));
    let transmittance = exp(-extinction * length_in_fog);
    let ray = (position - eye) / max(range, 0.0001);
    let scatter = frame.weather_fog_scatter;
    let cosine = clamp(dot(ray, frame.light_dir.xyz), 0., 1.);
    let phase = pow(cosine, max(scatter.w, 0.0001));
    let directional_length = max(range - max(fog.w, second.w), 0.);
    return mix(frame.weather_fog_color.rgb, color, transmittance)
        + scatter.rgb * phase * exp(-extinction * (length_in_fog - directional_length))
            * (1. - exp(-extinction * directional_length));
}
