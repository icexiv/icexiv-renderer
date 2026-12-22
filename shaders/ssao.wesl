// Horizon sampling in reconstructed world space. Independent of scene MSAA.
import package::camera::Camera;
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var scene_depth: texture_depth_2d;
@group(0) @binding(2) var source: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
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

// Integral of the projected cosine over one visible arc in a view-aligned slice.
fn arc(h: f32, n: f32) -> f32 {
    return 0.25 * (-cos(2.*h-n) + cos(n) + 2.*h*sin(n));
}

// Two azimuth slices, two samples on each side. No temporal or velocity inputs.
fn gtao(p: vec2<i32>, center: vec3<f32>, view: vec3<f32>, normal: vec3<f32>, pixels: f32, radius: f32) -> f32 {
    let phase = f32((p.x & 1) + 2 * (p.y & 1)) * 0.39269908;
    var visible = 0.;
    var total = 0.;
    for (var i = 0; i < 2; i++) {
        let a = phase + f32(i)*1.57079633;
        let dir = vec2<f32>(cos(a),sin(a));
        let axis = camera.view_right.xyz*dir.x - camera.view_up.xyz*dir.y;
        let tangent = normalize(axis-view*dot(axis,view));
        let projected = vec2<f32>(dot(normal,view),dot(normal,tangent));
        let weight = length(projected);
        if weight < 1e-5 { continue; }
        let angle = atan2(projected.y, max(projected.x,1e-6));
        for (var side = -1; side <= 1; side += 2) {
            let n = f32(side)*angle;
            let limit = 1.57079633 + n;
            var horizon = limit;
            for (var j = 0; j < 2; j++) {
                let step_px = max(1.,pixels * select(0.16,0.66,j==1));
                let q = p + vec2<i32>(round(dir * f32(side)*step_px));
                if any(q<vec2<i32>(0)) || any(q>=vec2<i32>(textureDimensions(scene_depth))) { continue; }
                let delta = position_at(q)-center;
                let d = length(delta);
                if d < 1e-6 || d >= radius { continue; }
                let h = acos(clamp(dot(view,delta)/d,-1.,1.)) + 0.045;
                horizon = min(horizon,mix(h,limit,smoothstep(0.25,1.,d/radius)));
            }
            visible += weight * arc(horizon,n);
            total += weight * arc(limit,n);
        }
    }
    return clamp((visible+1e-5)/(total+1e-5),0.12,1.);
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
    if camera.occlusion_params.w > 0.5 {
        return vec2<f32>(gtao(p,center,normalize(eye),normal,pixels,radius),min(z,65504.));
    }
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

@group(0) @binding(3) var ao_history: texture_2d<f32>;
@group(0) @binding(4) var velocity: texture_2d<f32>;
@group(0) @binding(5) var expected_z: texture_2d<f32>;

// Here binding 1 is the independent full-resolution motion depth. Pick the
// closest match to the AO receiver, never average foreground and background.
@fragment
fn fs_temporal_ao(@builtin(position) pixel: vec4<f32>) -> @location(0) vec2<f32> {
    let p = vec2<i32>(pixel.xy);
    let center = textureLoad(source,p,0).rg;
    if center.y <= 0. { return center; }
    let size = camera.occlusion_params.xy;
    let full = camera.viewport.xy;
    let footprint = vec2<i32>(ceil(full/size));
    let origin = vec2<i32>(floor(vec2<f32>(p)*full/size));
    var closest = vec2<i32>(0);
    var best = 1e20;
    for (var y=0; y<footprint.y; y++) {
        for (var x=0; x<footprint.x; x++) {
            let q = min(origin+vec2<i32>(x,y),vec2<i32>(full)-1);
            let depth = textureLoad(scene_depth,q,0);
            if depth >= 1. { continue; }
            let uv = (vec2<f32>(q)+0.5)/full;
            let world = camera.inverse_view_proj * vec4<f32>(uv*vec2<f32>(2.,-2.)+vec2<f32>(-1.,1.),depth,1.);
            let diff = abs(1./world.w-center.y);
            if diff < best { best = diff; closest = q; }
        }
    }
    if best > max(0.002*center.y,0.08*camera.occlusion_params.z) { return center; }
    let expected = textureLoad(expected_z,closest,0).r;
    if expected <= 0. { return center; }
    let delta = textureLoad(velocity,closest,0).rg;
    let old_pixel = pixel.xy + delta*size;
    if any(old_pixel<vec2<f32>(0.)) || any(old_pixel>=size) { return center; }
    let pos = old_pixel - 0.5;
    let tolerance = max(0.002*expected,0.12*camera.occlusion_params.z);
    var sum = 0.;
    var weight = 0.;
    for (var i=0; i<4; i++) {
        let d = vec2<i32>(i&1,i>>1);
        let q = clamp(vec2<i32>(floor(pos))+d,vec2<i32>(0),vec2<i32>(size)-1);
        let old = textureLoad(ao_history,q,0).rg;
        let t = 1.-abs(fract(pos)-vec2<f32>(d));
        let w = t.x*t.y * (1.-smoothstep(0.25,1.,abs(old.y-expected)/tolerance));
        if old.y>0. { sum += w*old.x; weight += w; }
    }
    if weight<0.05 { return center; }
    var moments=vec2<f32>(0.);
    var count=0.;
    for (var y=-1; y<=1; y++) {
        for (var x=-1; x<=1; x++) {
            let q=clamp(p+vec2<i32>(x,y),vec2<i32>(0),vec2<i32>(size)-1);
            let s=textureLoad(source,q,0).rg;
            if abs(s.y-center.y)<=tolerance {
                moments += vec2<f32>(s.x,s.x*s.x);
                count += 1.;
            }
        }
    }
    let mean=moments/max(count,1.);
    let extent=1.5*sqrt(max(0.,mean.y-mean.x*mean.x))+0.015;
    let old=clamp(sum/weight,mean.x-extent,mean.x+extent);
    let confidence=0.85*weight*(1.-smoothstep(0.,24.,length(delta*full)));
    return vec2<f32>(mix(center.x,old,confidence),center.y);
}
