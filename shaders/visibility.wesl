import package::bindings::camera;
@group(0) @binding(2) var directional_shadows: texture_depth_2d_array;
@group(0) @binding(6) var point_shadows: texture_depth_2d_array;
@group(0) @binding(7) var ssao_tex: texture_2d<f32>;
@group(0) @binding(8) var shadow_sampler: sampler_comparison;

const RECEIVER_DEPTH_BIAS_TEXELS = 0.65;

fn cascade_pcf(layer: u32, world: vec3<f32>, normal: vec3<f32>, dx: vec3<f32>, dy: vec3<f32>, half_bias: bool) -> f32 {
    let side = textureDimensions(directional_shadows).x;
    let texel = camera.cascade_texels[layer];
    let light = normalize(camera.light_dir.xyz);
    let n = normalize(normal);
    // Retail directionalshadow.1:53-71 (`g_ShadowBiasParameter`):
    // cb.y = 0.05 (halved to 0.025 on hair/fur), cb.z = 1 - angle/90 = 1.0,
    // ortho depth bias = 0.007.
    let cb_y = camera.directional_vector[1].w;
    let cb_z = max(camera.directional_color[0].w, 1e-4);
    let ortho_bias = camera.directional_color[1].w;
    let normal_bias = select(cb_y, cb_y * 0.5, half_bias);
    let grazing = 1.0 - saturate(abs(dot(n, light)) / cb_z);
    let offset = n * sign(dot(n, light)) * normal_bias * grazing
        + light * max(ortho_bias, texel * RECEIVER_DEPTH_BIAS_TEXELS);
    let clip = camera.cascade_projection[layer] * vec4<f32>(world + offset, 1.);
    let uv = clip.xy * vec2<f32>(0.5,-0.5) + 0.5;
    if any(uv < vec2<f32>(0.)) || any(uv > vec2<f32>(1.)) || clip.z < 0. || clip.z > 1. { return 1.; }
    // Compare each tap against the receiver plane at that texel center.
    // A constant reference depth makes a flat, obliquely lit floor shadow itself.
    let vp = camera.cascade_projection[layer];
    let plane = cross((vp * vec4<f32>(dx, 0.)).xyz, (vp * vec4<f32>(dy, 0.)).xyz);
    var gradient = vec2<f32>(0.);
    if abs(plane.z) > 1e-12 { gradient = clamp(-plane.xy / plane.z, vec2<f32>(-2.), vec2<f32>(2.)); }
    let center = vec2<i32>(uv * f32(side));
    var sum = 0.;
    if camera.cascade_params.z > 0. && (layer == 0u || (layer == 3u && camera.cascade_focus.w > 0.)) {
        // Rotate a Vogel disk in shadow texel space, stable under camera jitter.
        let angle = fract(dot(vec2<f32>(center), vec2<f32>(0.75487767,0.56984029))) * 6.2831853;
        let slope = gradient * vec2<f32>(2., -2.);
        var radius = 2.;
        if camera.cascade_params.z > 1. {
            var blockers = 0.;
            var total = 0.;
            for (var j = 0; j < 12; j++) {
                let a = angle + f32(j) * 2.399963;
                let delta = vec2<f32>(cos(a),sin(a)) * sqrt((f32(j)+0.5)/12.) * 6.;
                let p = clamp(center + vec2<i32>(round(delta)), vec2<i32>(0), vec2<i32>(i32(side)-1));
                let depth = textureLoad(directional_shadows, p, i32(layer), 0);
                let gap = clip.z + dot(slope, (vec2<f32>(p)+0.5)/f32(side)-uv) - depth;
                if gap > 0. { total += gap; blockers += 1.; }
            }
            // Orthographic light depth is linear. Approximate angular radius 0.03 rad.
            radius = clamp(0.03 * camera.cascade_params.w * total / (texel * max(blockers,1.)), 1., 6.);
        }
        for (var j = 0; j < 20; j++) {
            let a = angle + f32(j) * 2.399963;
            let delta = vec2<f32>(cos(a),sin(a)) * sqrt((f32(j)+0.5)/20.) * radius / f32(side);
            sum += textureSampleCompareLevel(directional_shadows, shadow_sampler, uv+delta, layer, clip.z+dot(slope,delta));
        }
        return sum * 0.05;
    }
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let p = vec2<u32>(clamp(center + vec2<i32>(x,y), vec2<i32>(0), vec2<i32>(i32(side)-1)));
            let tap_uv = (vec2<f32>(p) + 0.5) / f32(side);
            let delta_uv = tap_uv - uv;
            let reference = clip.z + dot(gradient, delta_uv * vec2<f32>(2., -2.));
            sum += textureSampleCompareLevel(directional_shadows, shadow_sampler, tap_uv, layer, reference);
        }
    }
    return sum / 9.;
}

fn directional_visibility(world: vec3<f32>, normal: vec3<f32>, half_bias: bool) -> f32 {
    if camera.cascade_params.x == 0. { return 1.; }
    let dx = dpdx(world);
    let dy = dpdy(world);
    let depth = dot(camera.camera_position.xyz - world, camera.view_dir.xyz);
    let half_width = camera.cascade_params.y;
    var focus = 0.;
    var focused = 1.;
    if camera.cascade_focus.w > 0. {
        focus = 1. - smoothstep(0.8, 1., distance(world,camera.cascade_focus.xyz)/camera.cascade_focus.w);
        if focus > 0. { focused = cascade_pcf(3u, world, normal, dx, dy, half_bias); }
        if focus >= 1. { return focused; }
    }
    var layer = 0u;
    let last = u32(camera.cascade_params.x)-1u;
    while layer < last && depth > camera.cascade_splits[layer]+half_width { layer++; }
    var result = cascade_pcf(layer, world, normal, dx, dy, half_bias);
    if layer < last && depth > camera.cascade_splits[layer]-half_width {
        let split = camera.cascade_splits[layer];
        result = mix(result, cascade_pcf(layer+1u, world, normal, dx, dy, half_bias),
            smoothstep(split-half_width, split+half_width, depth));
    }
    return mix(result, focused, focus);
}

fn screen_visibility(pixel: vec4<f32>) -> f32 {
    if camera.occlusion_params.x == 0. { return 1.; }
    if camera.occlusion_params.w > 0.5 {
        let coord = pixel.xy / camera.viewport.xy * camera.occlusion_params.xy - 0.5;
        let depth = 1. / max(pixel.w,1e-8);
        var sum = 0.;
        var weight = 0.;
        for (var i=0; i<4; i++) {
            let corner = vec2<i32>(i&1,i>>1);
            let q = clamp(vec2<i32>(floor(coord))+corner,vec2<i32>(0),vec2<i32>(camera.occlusion_params.xy)-1);
            let sample = textureLoad(ssao_tex,q,0).rg;
            let s = 1. - abs(fract(coord)-vec2<f32>(corner));
            let w = s.x*s.y*(1.-smoothstep(0.025,0.25,abs(sample.y-depth)/camera.occlusion_params.z));
            sum += w * sample.x;
            weight += w;
        }
        return (sum+0.01)/(weight+0.01);
    }
    let p = vec2<u32>(min(pixel.xy / camera.viewport.xy * camera.occlusion_params.xy, camera.occlusion_params.xy - 1.));
    let ao = textureLoad(ssao_tex, p, 0).rg;
    // Alpha-blended foreground layers should not inherit an opaque surface's AO.
    let view_depth = 1. / max(pixel.w, 1e-8);
    let delta = abs(ao.y - view_depth);
    return mix(ao.x, 1., smoothstep(0.05, 0.35, delta / camera.occlusion_params.z));
}
