import package::bindings::VertexOutput;
import package::aura::AuraSurfaceColor;
import package::dissolve_texture::{dissolve, sample_dissolve};

fn dissolve_projection(index: u32, plane: vec2<f32>, row: u32, offset: vec2<f32>) -> vec2<f32> {
    let p = vec3<f32>(plane, 1.);
    let uv = vec2<f32>(dot(dissolve.rows[row].xyz, p), dot(dissolve.rows[row + 1u].xyz, p)) + offset;
    return sample_dissolve(index, uv);
}

fn dissolve_triplanar(index: u32, p: vec3<f32>, n: vec3<f32>, row: u32, offset: vec2<f32>) -> vec2<f32> {
    // The original shader uses the Euclidean unit normal. The three
    // projection weights need not sum to one.
    return dissolve_projection(index, p.zy, row, offset) * n.x
        + dissolve_projection(index, p.xz, row, offset) * n.y
        + dissolve_projection(index, p.xy, row, offset) * n.z;
}

fn dissolve_shape_distance(shape: u32, p: vec3<f32>, margin: vec3<f32>, sign: f32) -> f32 {
    if shape == 1u {
        let d = (abs(p) - vec3<f32>(1.)) / margin;
        return sign * max(d.x, max(d.y, d.z));
    }
    if shape == 2u {
        let radius = length(p);
        let d = sign * (radius - 1.);
        if d < 0. { discard; }
        return d / dot(margin, abs(p / radius));
    }
    if shape == 3u {
        let radius = length(p.xz);
        let sides = (radius - 1.) / dot(margin.xz, abs(p.xz / radius));
        let caps = (abs(p.y) - 1.) / margin.y;
        return sign * max(caps, sides);
    }
    return 0.;
}

// A negative progress indicates that this fragment retains its host shading.
fn dissolve_at(input: VertexOutput) -> vec2<f32> {
    let shape = bitcast<u32>(dissolve.rows[5].x);
    var progress = dissolve.rows[3].x;
    if shape == 0u && !(progress > 0.) { return vec2<f32>(0., -1.); }
    let n = normalize(input.normal);
    let weights = normalize(abs(vec3<f32>(
        dot(dissolve.rows[13].xyz, n),
        dot(dissolve.rows[14].xyz, n),
        dot(dissolve.rows[15].xyz, n),
    )));
    var offset = vec2<f32>(0.);
    if bitcast<i32>(dissolve.rows[5].y) > 0 {
        offset = dissolve_triplanar(1u, input.model_position.xyz, weights, 19u, vec2<f32>(0.)) * dissolve.rows[4].w;
    }
    let noise = clamp(dissolve_triplanar(0u, input.model_position.xyz, weights, 17u, offset).x, 0., 1.);
    if shape != 0u {
        let point = vec4<f32>(input.world_position, 1.);
        let local = vec3<f32>(
            dot(dissolve.rows[13], point),
            dot(dissolve.rows[14], point),
            dot(dissolve.rows[15], point),
        );
        let p = dissolve.rows[9].xyz * local.x + dissolve.rows[10].xyz * local.y
            + dissolve.rows[11].xyz * local.z + dissolve.rows[12].xyz;
        let sign = f32(1 - 2 * bitcast<i32>(dissolve.rows[5].w));
        let distance = dissolve_shape_distance(shape, p, dissolve.rows[22].xyz, sign);
        if distance < 0. { discard; }
        let margin = clamp(distance, 0., 1.);
        if margin >= 1. { return vec2<f32>(0., -1.); }
        progress = 1. - margin;
    }
    let edge = (noise - progress) * 1.001 - 0.001;
    if !(edge >= 0.) { discard; }
    return vec2<f32>(edge, progress);
}

fn dissolve_gradient(base: vec3<f32>, fraction: f32, low: bool) -> vec3<f32> {
    let stop = select(1u, 0u, low);
    let a = dissolve.rows[stop];
    let b = dissolve.rows[stop + 1u];
    return mix(mix(base, a.rgb, a.a), mix(base, b.rgb, b.a), fraction);
}

fn dissolve_color(state: vec2<f32>, main: vec3<f32>, emissive: vec3<f32>) -> AuraSurfaceColor {
    if state.y < 0. { return AuraSurfaceColor(main, emissive); }
    let width = dissolve.rows[3].w;
    let position = clamp(state.x / width, 0., 1.);
    let edge_alpha = 1. - position;
    let gradient_position = clamp(position / width, 0., 1.);
    let midpoint = clamp(dissolve.rows[3].z, 0.001, 0.999);
    let low = gradient_position < midpoint;
    let fraction = select((gradient_position - midpoint) / (1. - midpoint), gradient_position / midpoint, low);
    let debug = bitcast<u32>(dissolve.rows[21].x);
    switch debug {
        case 1u: { return AuraSurfaceColor(vec3<f32>(state.x), vec3<f32>(0.)); }
        case 2u: { return AuraSurfaceColor(vec3<f32>(edge_alpha), vec3<f32>(0.)); }
        case 3u: {
            let gradient = select(vec3<f32>(0., fraction, 0.), vec3<f32>(fraction, 0., 0.), low);
            return AuraSurfaceColor(gradient, vec3<f32>(0.));
        }
        default: {}
    }
    let alpha = min(smoothstep(0., 0.2, state.y) * edge_alpha, 1.);
    return AuraSurfaceColor(
        mix(main, dissolve_gradient(main, fraction, low), alpha),
        mix(emissive, dissolve_gradient(emissive, fraction, low) * dissolve.rows[4].y, alpha),
    );
}
