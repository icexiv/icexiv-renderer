// Normalize per sample before resolving the HDR targets. Averaging the
// accumulators first would darken partially covered silhouettes.
@group(0) @binding(0) var accum: texture_2d<f32>;
@group(0) @binding(1) var reveal: texture_2d<f32>;
@group(0) @binding(2) var glare: texture_2d<f32>;
@group(0) @binding(3) var accum_ms: texture_multisampled_2d<f32>;
@group(0) @binding(4) var reveal_ms: texture_multisampled_2d<f32>;
@group(0) @binding(5) var glare_ms: texture_multisampled_2d<f32>;

struct Output {
    @location(0) scene: vec4f,
    @location(1) delta: vec4f,
}

@vertex fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(p[i],0,1);
}

fn composite(sum: vec4f, visibility: f32, delta: vec3f) -> Output {
    let inv = 1. / max(sum.a, 1e-6);
    let a = 1. - visibility;
    return Output(vec4f(sum.rgb * inv, a), vec4f(delta * inv, a));
}

@fragment fn fs_main(@builtin(position) pos: vec4f) -> Output {
    let p = vec2i(pos.xy);
    return composite(textureLoad(accum,p,0), textureLoad(reveal,p,0).r, textureLoad(glare,p,0).rgb);
}

@fragment fn fs_ms(@builtin(position) pos: vec4f, @builtin(sample_index) i: u32) -> Output {
    let p = vec2i(pos.xy);
    return composite(textureLoad(accum_ms,p,i), textureLoad(reveal_ms,p,i).r, textureLoad(glare_ms,p,i).rgb);
}
