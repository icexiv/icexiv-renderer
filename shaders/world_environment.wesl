// Linear sky radiance reconstructed from the nine AMB projection coefficients.
// Their exporter accumulates four times the normalized real basis over a
// sphere average. Multiplication by pi restores the conventional SH integral.
import package::camera::camera;

fn weather_sh(d: vec3<f32>, band1: f32, band2: f32) -> vec3<f32> {
    let l0 = camera.weather_sh[0].rgb * 0.282095;
    let l1 = 0.488603 * (camera.weather_sh[1].rgb * d.y + camera.weather_sh[2].rgb * d.z + camera.weather_sh[3].rgb * d.x);
    let l2 = 1.092548 * (camera.weather_sh[4].rgb * d.x * d.y + camera.weather_sh[5].rgb * d.y * d.z + camera.weather_sh[7].rgb * d.x * d.z)
        + 0.315392 * camera.weather_sh[6].rgb * (3. * d.z * d.z - 1.) + 0.546274 * camera.weather_sh[8].rgb * (d.x * d.x - d.y * d.y);
    return max(vec3<f32>(0.), 3.141593 * (l0 + l1 * band1 + l2 * band2));
}

fn weather_sky(ray: vec3<f32>, roughness: f32) -> vec3<f32> {
    let sharp = 1. - roughness;
    let sky = weather_sh(ray, mix(0.666667, 1., sharp), mix(0.25, 1., sharp));
    let solar_lobe = pow(max(0., dot(ray, camera.light_dir.xyz)), mix(4., 512., sharp * sharp));
    return sky + camera.weather_key.rgb * solar_lobe * mix(0.12, 1., sharp);
}

fn weather_fog(color: vec3<f32>, position: vec3<f32>) -> vec3<f32> {
    let fog = camera.weather_fog;
    if fog.x <= 0. { return color; }
    let eye = camera.camera_position.xyz;
    let range = distance(eye, position);
    let length_in_fog = max(0., range - fog.w);
    // Both layers share the cutoff and base inscattering color.
    let y = position.y + (eye.y - position.y) * 0.5 * length_in_fog / max(range, 0.0001);
    let density = 0.01 * fog.x * exp2(clamp((fog.y - y) * fog.z * 0.01, -32., 32.));
    let second = camera.weather_fog_second;
    let extinction = density + 0.01 * second.x * exp2(clamp((second.y - y) * second.z * 0.01, -32., 32.));
    let transmittance = exp(-extinction * length_in_fog);
    let ray = (position - eye) / max(range, 0.0001);
    let scatter = camera.weather_fog_scatter;
    let cosine = clamp(dot(ray, camera.light_dir.xyz), 0., 1.);
    let phase = pow(cosine, max(scatter.w, 0.0001));
    let directional_length = max(range - max(fog.w, second.w), 0.);
    return mix(camera.weather_fog_color.rgb, color, transmittance)
        + scatter.rgb * camera.weather_key.rgb * phase * exp(-extinction * (length_in_fog - directional_length))
            * (1. - exp(-extinction * directional_length));
}

// SH projection carries low frequencies. Evaluate the small-scale sky only
// for the background, so glossy reflections remain band-limited.
fn sky_hash(p: vec3<f32>) -> f32 {
    let q = fract(p * vec3<f32>(0.1031, 0.11369, 0.13787));
    let r = q + dot(q, q.yzx + 19.19);
    return fract((r.x + r.y) * r.z);
}

fn sky_noise(p: vec2<f32>) -> f32 {
    let cell = floor(p);
    let f = fract(p);
    let w = f * f * (3. - 2. * f);
    return mix(mix(sky_hash(vec3<f32>(cell, 0.)), sky_hash(vec3<f32>(cell + vec2<f32>(1., 0.), 0.)), w.x),
               mix(sky_hash(vec3<f32>(cell + vec2<f32>(0., 1.), 0.)), sky_hash(vec3<f32>(cell + 1., 0.)), w.x), w.y);
}

fn weather_background(ray: vec3<f32>) -> vec3<f32> {
    let angle = camera.weather_sh[0].w * 6.2831853;
    let orbit = vec2<f32>(cos(angle), sin(angle));
    let sky = weather_sky(ray, 0.);
    let horizon = smoothstep(-0.06, 0.12, ray.y);
    let uv = ray.xz / (0.30 + max(ray.y, 0.)) * 3.5 + orbit * 1.6;
    let noise = 0.58 * sky_noise(uv) + 0.29 * sky_noise(uv * 2.1) + 0.13 * sky_noise(uv * 4.3);
    let cover = camera.weather_sh[1].w;
    let cloud = cover * horizon * smoothstep(0.72 - 0.48 * cover, 0.88 - 0.35 * cover, noise);
    let night_ray = vec3<f32>(dot(ray.xy, orbit), dot(ray.xy, vec2<f32>(-orbit.y, orbit.x)), ray.z);
    let grid = night_ray * 128.;
    let dist = length(fract(grid) - 0.5);
    let star = 1. - smoothstep(0.06, 0.34, dist);
    let stars = select(0., star, sky_hash(floor(grid)) > 0.84) * horizon * camera.weather_sh[2].w;
    let cloud_color = (sky * 0.55 + camera.weather_key.rgb * 0.24) * (0.6 + noise);
    return mix(sky + vec3<f32>(stars), cloud_color, cloud);
}

fn retail_background(ray: vec3<f32>, cloud_a: texture_2d<f32>,
    cloud_b: texture_2d<f32>, star_map: texture_2d<f32>, moon_map: texture_2d<f32>, sky_sampler: sampler) -> vec3<f32> {
    let angle = camera.weather_sh[0].w * 6.2831853;
    let horizon = smoothstep(-0.06, 0.12, ray.y);
    let cloud_uv = ray.xz / (0.3 + max(0., ray.y)) + vec2<f32>(cos(angle), sin(angle));
    let a = textureSampleLevel(cloud_a, sky_sampler, cloud_uv, 0.);
    let side_uv = vec2<f32>(atan2(ray.z, ray.x) / 6.2831853 + camera.weather_sh[0].w,
        clamp(1. - ray.y, 0.001, 0.999));
    let b = textureSampleLevel(cloud_b, sky_sampler, side_uv, 0.);
    let cloud = mix(a, b, camera.weather_sh[4].w);
    let star_uv = vec2<f32>(atan2(ray.z, ray.x) / 6.2831853 + camera.weather_sh[0].w,
        0.5 - asin(clamp(ray.y, -1., 1.)) / 3.14159265);
    let stars = textureSampleLevel(star_map, sky_sampler, star_uv, 0.).rgb * camera.weather_sh[2].w;
    let sky = weather_sky(ray, 0.);
    var light = sky + stars * horizon;
    let axis = camera.light_dir.xyz;
    if camera.weather_sh[5].w > 0. && dot(axis, ray) > 0.99 {
        let right = normalize(cross(axis, vec3<f32>(1., 0., 0.)));
        let xy = vec2<f32>(dot(right, ray), dot(cross(right, axis), ray)) / 0.04;
        let phase = camera.weather_sh[3].w;
        let lit = xy.x * sin(phase) + sqrt(max(0., 1. - dot(xy, xy))) * cos(phase);
        let moon = textureSampleLevel(moon_map, sky_sampler, xy * 0.5 + 0.5, 0.).rgb;
        light += moon * smoothstep(0., 0.05, lit) * (1. - smoothstep(0.95, 1., length(xy))) * horizon;
    }
    let cloud_light = sky * 0.55 + camera.weather_key.rgb * cloud.b;
    return mix(light, cloud_light, cloud.a * camera.weather_sh[1].w * horizon);
}
