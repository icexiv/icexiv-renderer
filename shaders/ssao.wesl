// Horizon sampling in reconstructed world space. Independent of scene MSAA.
import package::camera::Camera;
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var scene_depth: texture_depth_2d;
@group(0) @binding(2) var source: texture_2d<f32>;

@vertex
fn vs_fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let xy = array<vec2<f32>,3>(vec2<f32>(-1.,-1.),vec2<f32>(3.,-1.),vec2<f32>(-1.,3.));
    return vec4<f32>(xy[index],0.,1.);
}

fn position_at(coord: vec2<i32>) -> vec3<f32> {
    let p = clamp(coord,vec2<i32>(0),vec2<i32>(textureDimensions(scene_depth))-1);
    let uv = (vec2<f32>(p)+0.5)/camera.occlusion_params.xy;
    let depth = textureLoad(scene_depth,p,0);
    let world = camera.inverse_view_proj * vec4<f32>(uv * vec2<f32>(2.,-2.) + vec2<f32>(-1.,1.),depth,1.);
    return world.xyz/world.w;
}

@fragment
fn fs_occlusion(@builtin(position) pixel: vec4<f32>) -> @location(0) vec2<f32> {
    let p = vec2<i32>(pixel.xy);
    if textureLoad(scene_depth,p,0) >= 1. { return vec2<f32>(1.,0.); }
    let center = position_at(p);
    let eye = camera.camera_position.xyz - center;
    let z = dot(eye, camera.view_dir.xyz);
    let left = center - position_at(p-vec2<i32>(1,0));
    let right = position_at(p+vec2<i32>(1,0)) - center;
    let up = center - position_at(p-vec2<i32>(0,1));
    let down = position_at(p+vec2<i32>(0,1)) - center;
    let dx = select(right,left,dot(left,left)<dot(right,right));
    let dy = select(down,up,dot(up,up)<dot(down,down));
    let n = cross(dx,dy);
    let normal = n * sign(dot(n,eye)) * inverseSqrt(max(dot(n,n),1e-18));
    let radius = camera.occlusion_params.z;
    let pixels = clamp(radius * camera.occlusion_params.y * 1.2071 / max(z,0.001),2.,64.);
    let phase = f32((p.x & 1) + 2 * (p.y & 1)) * 0.19635;
    var sum = 0.;
    for (var i = 0; i < 8; i++) {
        let angle = phase + f32(i) * 0.785398;
        let dir = vec2<f32>(cos(angle), sin(angle));
        var horizon = 0.;
        for (var j = 1; j <= 3; j++) {
            let q = p + vec2<i32>(round(dir * (pixels * f32(j) / 3.)));
            let v = position_at(q) - center;
            let d = max(length(v), 1e-6);
            horizon = max(horizon, (dot(v,normal)/d - 0.075) * (1.-smoothstep(0.35,1.,d/radius)));
        }
        sum += horizon;
    }
    return vec2<f32>(clamp(1.-1.6 * sum/8.,0.12,1.),z);
}

@fragment
fn fs_bilateral(@builtin(position) pixel: vec4<f32>) -> @location(0) vec2<f32> {
    let p = vec2<i32>(pixel.xy);
    let center = textureLoad(source,p,0).xy;
    var sum = 0.;
    var weight = 0.;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let q = clamp(p+vec2<i32>(x,y),vec2<i32>(0),vec2<i32>(textureDimensions(source))-1);
            let sample = textureLoad(source,q,0).xy;
            let w = exp(-0.45*f32(x*x+y*y)-12.*abs(sample.y-center.y)/camera.occlusion_params.z);
            sum += w * sample.x;
            weight += w;
        }
    }
    return vec2<f32>(sum/weight,center.y);
}
