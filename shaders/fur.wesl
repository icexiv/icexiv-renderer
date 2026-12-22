import package::scatter::{vs_filter, guide_at, guide, light_depth, source};

fn valid(p: vec2<i32>, z: f32, distance: f32) -> bool {
    if any(p < vec2<i32>(0)) || any(p >= vec2<i32>(textureDimensions(guide))) { return false; }
    if guide_at(p).a >= 0. { return false; }
    let sample = textureLoad(light_depth, p, 0);
    return sample.r > 0. && abs(sample.a - z) <= distance;
}

// G3 already stores linear energy. The client's RMS in sqrt space is its
// arithmetic mean here. k=1 samples the center again, k=10 reaches 0.9 D.
@fragment
fn fs_directional(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let g = guide_at(p);
    if g.a >= 0. { discard; }
    let data = textureLoad(light_depth, p, 0);
    if data.r < 1. { discard; }
    var sum = textureLoad(source, p, 0).rgb;
    var count = 1.;
    for (var k = 1; k <= 10; k++) {
        if f32(k) > data.r { break; }
        let coord = vec2<f32>(p) + g.xy * (0.1 * f32(k - 1));
        let lo = vec2<i32>(floor(coord));
        let hi = vec2<i32>(ceil(coord));
        if !valid(lo,data.a,g.z) || !valid(hi,data.a,g.z)
            || !valid(vec2<i32>(lo.x,hi.y),data.a,g.z) || !valid(vec2<i32>(hi.x,lo.y),data.a,g.z) { break; }
        let f = fract(coord);
        let a = mix(textureLoad(source, lo, 0), textureLoad(source, vec2<i32>(hi.x,lo.y), 0), f.x);
        let b = mix(textureLoad(source, vec2<i32>(lo.x,hi.y), 0), textureLoad(source, hi, 0), f.x);
        sum += mix(a,b,f.y).rgb;
        count += 1.;
    }
    return vec4<f32>(sum / count, 1.);
}

// Four half-texel bilinear taps. Their combined weights are [1,2,1]^2/16.
// Replace unsafe contributions with the center, never a foreign surface.
@fragment
fn fs_finish(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(pos.xy);
    let g = guide_at(p);
    if g.a >= 0. { discard; }
    let data = textureLoad(light_depth, p, 0);
    if data.r < 1. { discard; }
    let center = textureLoad(source, p, 0);
    var sum = vec4<f32>(0.);
    var alpha = 0.;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = p + vec2<i32>(x,y);
            let weight = f32((2-abs(x))*(2-abs(y))) / 16.;
            if valid(q,data.a,g.z) {
                sum += weight * textureLoad(source,q,0);
                alpha += weight * textureLoad(light_depth,q,0).g;
            } else {
                sum += weight * center;
                alpha += weight;
            }
        }
    }
    if alpha > 0.999 { discard; }
    return sum;
}
