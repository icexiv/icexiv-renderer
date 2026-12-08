struct Lens {
    inv_vp: mat4x4<f32>,
    previous_vp: mat4x4<f32>,
    focus: vec4<f32>, // near intercept/slope, far intercept/slope (in 1/z)
    history_weight: vec4<f32>,
}
@group(0) @binding(0) var scene: texture_2d<f32>;
@if(msaa_depth)
@group(0) @binding(1) var depth_ms: texture_depth_multisampled_2d;
@if(!msaa_depth)
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var history: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;
@group(0) @binding(4) var<uniform> lens: Lens;

@vertex fn vs_main(@builtin(vertex_index) i:u32) -> @builtin(position) vec4<f32> {
    let p = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(p[i],0,1);
}
fn bounded(p: vec2i) -> vec2i {
    return clamp(p, vec2i(0), vec2i(textureDimensions(scene)) - 1);
}
fn world_h(p: vec2i) -> vec4f {
    let uv = (vec2f(p)+0.5)/vec2f(textureDimensions(scene));
    @if(msaa_depth)
    let z = min(min(textureLoad(depth_ms,p,0),textureLoad(depth_ms,p,1)),
                min(textureLoad(depth_ms,p,2),textureLoad(depth_ms,p,3)));
    @if(!msaa_depth)
    let z = textureLoad(depth,p,0);
    return lens.inv_vp * vec4f(uv * vec2f(2,-2) + vec2f(-1,1), z, 1);
}
// Catmull-Rom reconstruction prevents repeated bilinear history reads from
// progressively blurring static edges. Combine the two positive middle taps.
fn history_at(uv: vec2f) -> vec4f {
    let size = vec2f(textureDimensions(history));
    let pos = uv * size - 0.5;
    let cell = floor(pos);
    let f = pos - cell;
    let w0 = f * (-0.5 + f * (1.0 - 0.5*f));
    let w1 = 1.0 + f*f*(-2.5 + 1.5*f);
    let w2 = f*(0.5 + f*(2.0 - 1.5*f));
    let w3 = f*f*(-0.5 + 0.5*f);
    let middle = w1 + w2;
    let coords = array((cell - 0.5)/size, (cell + 0.5 + w2/middle)/size, (cell + 2.5)/size);
    let weights = array(w0, middle, w3);
    var color = vec4f(0.);
    for (var y=0; y<3; y++) {
        for (var x=0; x<3; x++) {
            color += weights[x].x * weights[y].y * textureSampleLevel(history, linear_sampler, vec2f(coords[x].x,coords[y].y),0.);
        }
    }
    return color;
}

@fragment fn temporal_fs(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy);
    let current = textureLoad(scene,p,0);
    if lens.history_weight.x <= 0 { return current; }
    let previous = lens.previous_vp * world_h(p);
    if previous.w <= 0 { return current; }
    let ndc = previous.xyz / previous.w;
    let uv = ndc.xy * vec2f(0.5,-0.5)+0.5;
    if any(uv < vec2f(0)) || any(uv > vec2f(1)) || ndc.z < 0 || ndc.z > 1.00001 { return current; }
    var lo = current;
    var hi = current;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = textureLoad(scene,bounded(p+vec2i(x,y)),0);
            lo = min(lo,c);
            hi = max(hi,c);
        }
    }
    let old = history_at(uv);
    return mix(current,clamp(old,lo,hi),lens.history_weight.x);
}

fn coc(inverse_z: f32) -> f32 {
    let near = min(lens.focus.x + lens.focus.y * inverse_z, 0.);
    let far = max(lens.focus.z + lens.focus.w * inverse_z, 0.);
    return clamp(near + far, -24., 24.);
}

@fragment fn dof_fs(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy);
    let center = textureLoad(scene,p,0);
    // Perspective clip.w is camera-axis distance; inverse VP returns 1/clip.w.
    let radius = coc(world_h(p).w);
    if abs(radius) < 0.5 { return center; }
    var total = center;
    var weight = 1.;
    // Vogel disk; gate each tap by its own signed CoC to keep sharp silhouettes.
    for(var i=0; i<32; i++) {
        let r = sqrt((f32(i)+0.5)/32.) * abs(radius);
        let angle = f32(i)*2.399963;
        let q = bounded(vec2i(floor(pos.xy + r*vec2f(cos(angle),sin(angle)))));
        let other = coc(world_h(q).w);
        let w = smoothstep(0.,1., sign(radius)*other-r+1.);
        total += textureLoad(scene,q,0)*w;
        weight += w;
    }
    return total/weight;
}
