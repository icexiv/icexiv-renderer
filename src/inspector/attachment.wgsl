// Display the actual single-sample attachment; do not run the material shader again.
@group(0) @binding(0) var hdr: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_depth_2d;
@group(0) @binding(2) var<uniform> settings: vec4f;

@vertex fn vs(@builtin(vertex_index) id: u32) -> @builtin(position) vec4f {
    let xy = array(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(xy[id], 0, 1);
}

@fragment fn fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let xy = vec2i(pos.xy);
    if settings.y > 0.5 {
        // Expand the small differences near the far plane; clear depth is black.
        let d = textureLoad(depth, xy, 0);
        return vec4f(vec3f(pow(max(1.0 - d, 0.0), 0.2)), 1);
    }
    let c = max(textureLoad(hdr, xy, 0).rgb * exp2(settings.x), vec3f(0));
    let srgb = select(1.055 * pow(c, vec3f(1.0/2.4)) - 0.055, 12.92*c, c <= vec3f(0.0031308));
    return vec4f(srgb, 1);
}

// One-pixel floating-point readback before display exposure or gamma.
@fragment fn probe() -> @location(0) vec4f {
    let xy = vec2i(settings.zw);
    if settings.y > 0.5 {
        return vec4f(textureLoad(depth, xy, 0), 0, 0, 1);
    }
    return textureLoad(hdr, xy, 0);
}
