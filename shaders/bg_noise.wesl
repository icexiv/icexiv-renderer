@group(0) @binding(5) var<uniform> bg_noise_table: array<vec4<u32>, 128>;

// cNoiseTables0.x contains integer indices, .y contains float noise values.
fn noise_row(i: u32) -> vec2<u32> {
    let row = bg_noise_table[(i & 255u) >> 1u];
    return select(row.xy, row.zw, (i & 1u) != 0u);
}

fn corner(cell: vec2<i32>) -> f32 {
    let p = noise_row(u32(cell.x) + noise_row(u32(cell.y)).x).x;
    return bitcast<f32>(noise_row(p).y);
}

struct NoiseUv {
    a: vec2<f32>,
    b: vec2<f32>,
    dx: vec2<f32>,
    dy: vec2<f32>,
    fraction: f32,
    fade: f32,
};

fn bg_noise_uv(uv: vec2<f32>, depth: f32, bounds: vec2<f32>) -> NoiseUv {
    let cell = vec2<i32>(floor(uv));
    let t = smoothstep(vec2<f32>(0.), vec2<f32>(1.), fract(uv));
    let lower = mix(corner(cell), corner(cell + vec2<i32>(1, 0)), t.x);
    let upper = mix(corner(cell + vec2<i32>(0, 1)), corner(cell + vec2<i32>(1)), t.x);
    let index = 8. * mix(lower, upper, t.y);
    let s = floor(index);
    let freq = vec2<f32>(3., 7.);
    let span = bounds.y - bounds.x;
    var f = select(0., 1., depth > bounds.x);
    if span != 0. { f = saturate((depth - bounds.x) / span); }
    return NoiseUv(uv * 0.5 + sin(freq * s), uv * 0.5 + sin(freq * (s + 1.)),
        dpdxCoarse(uv), dpdyCoarse(uv), fract(index), f * f * (3. - 2. * f));
}

fn bg_noise_weight(delta: vec3<f32>, fraction: f32) -> f32 {
    return smoothstep(0.2, 0.8, fraction - 0.1 * dot(delta, vec3<f32>(1.)));
}

fn bg_noise_color(tex: texture_2d<f32>, smp: sampler, uv: NoiseUv, orig: vec4<f32>) -> vec4<f32> {
    let a = textureSampleGrad(tex, smp, uv.a, uv.dx, uv.dy);
    let b = textureSampleGrad(tex, smp, uv.b, uv.dx, uv.dy);
    return mix(orig, mix(a, b, bg_noise_weight(a.rgb - b.rgb, uv.fraction)), uv.fade);
}

fn bg_decode_normal(rg: vec2<f32>, scale: f32) -> vec3<f32> {
    let xy = rg - 0.5;
    return normalize(vec3<f32>(xy * scale, sqrt(max(0.25 - dot(xy, xy), 1e-6))));
}

fn bg_noise_normal(tex: texture_2d<f32>, smp: sampler, uv: NoiseUv, orig: vec2<f32>, scale: f32) -> vec3<f32> {
    let a = bg_decode_normal(textureSampleGrad(tex, smp, uv.a, uv.dx, uv.dy).rg, scale);
    let b = bg_decode_normal(textureSampleGrad(tex, smp, uv.b, uv.dx, uv.dy).rg, scale);
    let n = normalize(mix(a, b, bg_noise_weight(a - b, uv.fraction)));
    return normalize(mix(bg_decode_normal(orig, scale), n, uv.fade));
}
