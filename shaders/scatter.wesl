// The two auxiliary MRTs are shared by the mutually exclusive Fur and SSS rows.
@group(0) @binding(0) var guide: texture_2d<f32>;
@group(0) @binding(1) var light_depth: texture_2d<f32>;
@group(0) @binding(2) var source: texture_2d<f32>;
@if(scatter_msaa) @group(0) @binding(3) var guide_ms: texture_multisampled_2d<f32>;
@if(scatter_msaa) @group(0) @binding(4) var light_ms: texture_multisampled_2d<f32>;

@vertex
fn vs_filter(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(index & 1u) * 4. - 1., f32(index & 2u) * 2. - 1., 0., 1.);
}

// Never infer discrete attributes from a resolve. Mixed coverage, different
// rows, projected directions or depths leave the original scene samples intact.
fn guide_at(p: vec2<i32>) -> vec4<f32> {
    @if(scatter_msaa) {
        let first = textureLoad(guide_ms, p, 0);
        let depth = textureLoad(light_ms, p, 0).a;
        for (var i = 1; i < 4; i++) {
            if any(textureLoad(guide_ms, p, i) != first) || textureLoad(light_ms, p, i).a != depth {
                return vec4<f32>(0.);
            }
        }
    }
    return textureLoad(guide, p, 0);
}
