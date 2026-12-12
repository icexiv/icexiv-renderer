// Unit normals encode skin coverage after MSAA resolve. Alpha is linear view depth.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var guide: texture_2d<f32>;

@vertex
fn vs_sss(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(index & 1u) * 4. - 1., f32(index & 2u) * 2. - 1., 0., 1.);
}

fn diffusion(p: vec2<i32>, axis: vec2<i32>) -> vec4<f32> {
    let center = textureLoad(source, p, 0);
    let g = textureLoad(guide, p, 0);
    if dot(g.xyz,g.xyz) < 0.98 { discard; }
    var sum = center.rgb;
    var weight = vec3<f32>(1.);
    for (var side = -1; side <= 1; side += 2) {
        for (var i = 1; i <= 6; i++) {
            let q = p + axis * (side * i);
            if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(textureDimensions(guide))) { break; }
            let h = textureLoad(guide, q, 0);
            let dz = abs(h.w - g.w) / max(g.w, 0.001);
            let cosine = dot(h.xyz,g.xyz);
            // Stop at the first silhouette, even for a one-pixel occluder.
            if dot(h.xyz,h.xyz) < 0.98 || cosine < 0.72 || dz > 0.04 { break; }
            let bilateral = smoothstep(0.72, 1., cosine) * (1. - smoothstep(0.006,0.04,dz));
            let w = bilateral * exp(vec3<f32>(-0.07,-0.32,-0.68) * f32(i*i));
            sum += textureLoad(source, q, 0).rgb * w;
            weight += w;
        }
    }
    return vec4<f32>(mix(center.rgb, sum / weight, vec3<f32>(0.58,0.38,0.29)),center.a);
}
@fragment
fn fs_x(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return diffusion(vec2<i32>(p.xy), vec2<i32>(1,0));
}
@fragment
fn fs_y(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return diffusion(vec2<i32>(p.xy), vec2<i32>(0,1));
}
