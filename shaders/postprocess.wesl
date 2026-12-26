struct PostUniform {
    // blur: xy: texel offset, z: weighted sqrt bright-pass threshold, w: extract bright-pass flag
    // compose: x: bloom strength, y: exposure, z: encode sRGB in shader (non-sRGB target), w: custom background active (mask = linear rgb + alpha)
    params: vec4<f32>,
    mask: vec4<f32>,
    filter_params: vec4<f32>, // compose: LUT strength, game exponent (0 = Legacy), flags (1 straight, 2 stars), soft focus
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0)
var source_texture: texture_2d<f32>;

@group(0) @binding(1)
var source_sampler: sampler;

@group(0) @binding(2)
var<uniform> post: PostUniform;

@group(0) @binding(3)
var bloom_texture: texture_2d<f32>;

@group(0) @binding(4)
var parallel_mask_texture: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );

    let position = positions[vertex_index];
    var out: VertexOutput;
    out.clip_position = vec4<f32>(position, 0.0, 1.0);
    out.uv = vec2<f32>(position.x * 0.5 + 0.5, 0.5 - position.y * 0.5);
    return out;
}

// The forward renderer stores RGB * (weight - 1) alongside coverage in bloom_texture
// (glare_delta). Written geometry pixels have delta.a > 0 (or non-zero delta.rgb);
// unwritten pixels (synthetic HDR cards, additive AVFX over clear background) have
// delta == vec4(0) and keep the peak > 1.0 highlight gate so dim backdrops never fog.
fn bloom_tap(uv: vec2<f32>) -> vec3<f32> {
    let color = max(textureSampleLevel(source_texture, source_sampler, uv, 0.).rgb, vec3<f32>(0.));
    if post.params.w < 0.5 { return color; }
    let delta_sample = textureSampleLevel(bloom_texture, source_sampler, uv, 0.);
    let glare = max(color + delta_sample.rgb, vec3<f32>(0.));
    let peak = max(color.r, max(color.g, color.b));
    let weight = max(glare.r, max(glare.g, glare.b)) / max(0.001, peak);
    // BrightPassFilterUpdate, far unoccluded limit of its packed depth input.
    // mask.x = (1 - 1/(viewDepth+2)) * (1 - geometryAlpha²).
    // mask.y > 0.5 selects retail GameSqrtUnorm pipeline:
    //   1) brightpassfilterupdate.0:18 takes sqrt(Post4010.rgb) = L^0.25 * weight * mask,
    //      testing mean >= 2.5/255;
    //   2) glaresource.0:31 squares the result back into sqrt(L) space:
    //      sqrt(L) * (weight * mask)^2 (suppressing weak speculars quadratically while
    //      preserving sub-1.0 pure emissive surfaces at weight = 1).
    if post.mask.y > 0.5 {
        let weighted_surface = delta_sample.a > 0. || any(delta_sample.rgb != vec3<f32>(0.));
        let sqrt_color = sqrt(color);
        let scaled_weight = weight * post.mask.x;
        let bp = sqrt(sqrt_color) * scaled_weight;
        let mean = dot(bp, vec3<f32>(1. / 3.));
        let gate = select(smoothstep(0., 1., peak - 1.), 1., weighted_surface);
        let source = sqrt_color * scaled_weight * scaled_weight * gate;
        return select(vec3<f32>(0.), source, mean >= post.params.z);
    }
    // LegacySrgb preview path keeps the original highlight extraction for compatibility.
    let bright = sqrt(color) * weight * post.mask.x;
    let mean = dot(bright, vec3<f32>(1. / 3.));
    return select(vec3<f32>(0.), bright * smoothstep(0., 1., peak - 1.), mean >= post.params.z);
}

fn preview_starblur(uv: vec2<f32>) -> vec3<f32> {
    let step = 3.230769 / vec2<f32>(textureDimensions(source_texture));
    let axes = array<vec2<f32>, 4>(vec2<f32>(1.,0.), vec2<f32>(0.,1.),
        vec2<f32>(1.,1.), vec2<f32>(1.,-1.));
    var sum = vec3<f32>(0.);
    for (var i = 0; i < 4; i++) {
        let offset = axes[i] * step;
        sum += bloom_tap(uv + offset) + bloom_tap(uv - offset);
    }
    return sum / 8.;
}

@fragment
fn blur_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let offset = post.params.xy;
    var color = bloom_tap(input.uv) * 0.227027;
    color += bloom_tap(input.uv + offset * 1.384615) * 0.316216;
    color += bloom_tap(input.uv - offset * 1.384615) * 0.316216;
    color += bloom_tap(input.uv + offset * 3.230769) * 0.070270;
    color += bloom_tap(input.uv - offset * 3.230769) * 0.070270;
    if post.params.w == 1. {
        color = mix(color, preview_starblur(input.uv), 2. * 0.070270);
    }
    return vec4<f32>(color, 1.0);
}

// Reuse the top-left region of the horizontal blur scratch. Sixteen
// bilinear BrightPass taps average a complete 8x8 footprint directly from
// scene + glare_delta (matching retail BrightPass -> 3x DownScale2x2).
@fragment
fn star_source_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    var sum = vec3<f32>(0.);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let offset = (vec2<f32>(f32(x), f32(y)) - 1.5) * 0.25 / post.params.xy;
            sum += bloom_tap(input.uv + offset);
        }
    }
    return vec4<f32>(sum / 16., 0.);
}

@fragment
fn star_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let palette = array<vec3<f32>, 8>(
        vec3<f32>(0.5), vec3<f32>(0.5,0.2,0.6), vec3<f32>(0.2,0.2,1.), vec3<f32>(0.2,0.3,0.7),
        vec3<f32>(0.2,0.6,0.2), vec3<f32>(0.6,0.6,0.2), vec3<f32>(0.7,0.5,0.2), vec3<f32>(1.,0.2,0.2));
    let size = post.mask.yz;
    let physical = vec2<f32>(textureDimensions(source_texture));
    var sum = vec3<f32>(0.);
    for (var i = 0; i < 8; i++) {
        let offset = f32(i) * post.params.xy;
        if any(abs(offset) >= 0.9 * size) { continue; }
        let pixel = input.clip_position.xy + offset;
        if any(pixel < vec2<f32>(0.)) || any(pixel >= size) { continue; }
        let uv = clamp(pixel, vec2<f32>(0.5), size - 0.5) / physical;
        // (G + mix(P, G, (3-p)/3)) / 2 = mix(G, P, p/6).
        let tint = mix(vec3<f32>(0.63), palette[i], post.mask.x);
        let weight = tint * post.params.w * pow(post.params.z, f32(i));
        sum += textureSampleLevel(source_texture, source_sampler, uv, 0.).rgb * weight;
    }
    return vec4<f32>(sum, 0.);
}

@group(1) @binding(0) var grade_lut: texture_3d<f32>;

struct ColorFilterUniform {
    c_filter: array<vec4<f32>, 3>,
    c_filter_dark: array<vec4<f32>, 3>,
    // x: 255/256, y: 0.5/256, z: color filter strength, w: 1 / tone_map_range
    lut_param: vec4<f32>,
    // x: dark_threshold, y: dark_width, z: dark_colorize_weight, w: dark_blend_active (>0.5)
    dark_param: vec4<f32>,
};

@group(1) @binding(1) var tonemap_lut_tex: texture_2d<f32>;
@group(1) @binding(2) var color_filter_lut: texture_2d<f32>;
@group(1) @binding(3) var<uniform> color_filter: ColorFilterUniform;

@fragment
fn compose_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let scene = tone_mapped(input);
    if post.filter_params.y > 0. { return game_output(scene, game_background()); }
    return composite_background(scene.rgb, scene.a);
}

@fragment
fn graded_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let scene = tone_mapped(input);
    let color = grade(scene.rgb);
    if post.filter_params.y > 0. {
        return game_output(vec4<f32>(color, scene.a), grade(game_background()));
    }
    return composite_background(color, scene.a);
}

fn grade(rgb: vec3<f32>) -> vec3<f32> {
    let n = vec3<f32>(textureDimensions(grade_lut));
    let uvw = (clamp(rgb, vec3<f32>(0.), vec3<f32>(1.)) * (n - 1.) + 0.5) / n;
    return mix(rgb, textureSampleLevel(grade_lut, source_sampler, uvw, 0.).rgb, post.filter_params.x);
}

// ToneAdjust receives the square-root signal, including when a cube is active
// at slider 50. With no cube and exponent one, bypass the whole adjustment.
fn game_signal(mapped: vec3<f32>) -> vec3<f32> {
    let signal = sqrt(max(mapped, vec3<f32>(0.)));
    let exponent = post.filter_params.y;
    if exponent == 1. && post.filter_params.x == 0. { return signal; }
    return pow(saturate(signal), vec3<f32>(exponent));
}

fn game_background() -> vec3<f32> {
    // The host supplies a display-linear swatch, outside scene exposure.
    return game_signal(post.mask.rgb);
}

fn srgb_to_linear(signal: vec3<f32>) -> vec3<f32> {
    return select(pow((signal + 0.055) / 1.055, vec3<f32>(2.4)),
        signal / 12.92, signal <= vec3<f32>(0.04045));
}

fn game_output(fg: vec4<f32>, bg: vec3<f32>) -> vec4<f32> {
    let back = (1. - fg.a) * saturate(post.mask.a);
    let alpha = fg.a + back;
    var signal = saturate(fg.rgb) * fg.a + bg * back;
    if (u32(post.filter_params.z) & 1u) != 0u && alpha > 0. { signal /= alpha; }
    if post.params.z < 0.5 { signal = srgb_to_linear(signal); }
    return vec4<f32>(signal, alpha);
}

// Fused GlareComposite. ONE / INV_SRC_ALPHA / ADD with RGB write mask.
// The original destination coverage remains available for PNG and canvas.
fn glare_composite(dst: vec4<f32>, glare: vec3<f32>, weight: f32) -> vec4<f32> {
    return vec4<f32>(glare + dst.rgb * (1. - weight), dst.a);
}

// glaremerge.0:15-22 highlight desaturation: mix(0.5 * sum(v), v, sat(sum(v) * z / 3)).
fn glare_merge(v: vec3<f32>, z: f32) -> vec3<f32> {
    let s = v.r + v.g + v.b;
    return mix(vec3<f32>(0.5 * s), v, saturate(s * (z / 3.0)));
}

fn tone_mapped(input: VertexOutput) -> vec4<f32> {
    let sampled = textureSample(source_texture, source_sampler, input.uv);
    var bloom = vec3<f32>(0.);
    if post.params.x > 0. && (post.params.w < 0.5 || sampled.a > 0.) {
        bloom = textureSampleLevel(bloom_texture, source_sampler, input.uv, 0.).rgb;
        if (u32(post.filter_params.z) & 2u) != 0u {
            bloom += textureSampleLevel(parallel_mask_texture, source_sampler, input.uv, 0.).rgb;
        }
    }
    let exposure = post.params.y;
    if post.filter_params.y > 0. {
        // Retail GameSqrtUnorm pipeline (glaremerge.0 + glarecomposite.0 + tonemapping.0):
        // bloom/star live in sqrt space; retail cMergeWeight.z = 10.0 (ffxiv_dx11.exe
        // 0x1428aa298). Composite sqrt glare onto sqrt scene, then square back to linear
        // HDR before ToneMapLut and final sqrt / ToneAdjust.
        let glare_sqrt = glare_merge(bloom * post.params.x, 10.0);
        let a = select(1., saturate(sampled.a), post.params.w > 0.5);
        if a > 0. {
            let scene_sqrt = sqrt(max(sampled.rgb / a, vec3<f32>(0.)));
            let merged_sqrt = glare_composite(
                vec4<f32>(scene_sqrt, a),
                glare_sqrt,
                post.filter_params.w,
            ).rgb;
            let linear = merged_sqrt * merged_sqrt * exposure;
            return vec4<f32>(game_signal(tonemap_lut(linear)), a);
        }
        // Additive particles can carry radiance without geometry coverage.
        let scene_sqrt = sqrt(max(sampled.rgb, vec3<f32>(0.)));
        let merged_sqrt = glare_composite(
            vec4<f32>(scene_sqrt, 0.),
            glare_sqrt,
            post.filter_params.w,
        ).rgb;
        let linear = merged_sqrt * merged_sqrt * exposure;
        let energy = saturate(game_signal(tonemap_lut(linear)));
        let peak = max(energy.r, max(energy.g, energy.b));
        return vec4<f32>(energy / max(peak, 1e-8), peak);
    }
    let merged = glare_composite(sampled, bloom * post.params.x, post.filter_params.w);
    let color = merged.rgb * exposure;
    return vec4<f32>(tonemap_lut(color), sampled.a);
}

fn composite_background(rgb: vec3<f32>, coverage: f32) -> vec4<f32> {
    var color = rgb;
    var out_alpha = 1.0;
    if post.params.w > 0.5 {
        let cov = clamp(coverage, 0.0, 1.0);
        let peak_srgb = linear_to_srgb_channel(max(color.r, max(color.g, color.b)));
        let fg_alpha = clamp(max(cov, peak_srgb), 0.0, 1.0);
        let bg_linear = post.mask.rgb;
        let bg_alpha = clamp(post.mask.w, 0.0, 1.0);
        out_alpha = fg_alpha + (1.0 - fg_alpha) * bg_alpha;
        color = clamp(color + (1.0 - fg_alpha) * bg_linear * bg_alpha, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if post.params.z > 0.5 {
        color = vec3<f32>(
            linear_to_srgb_channel(color.r),
            linear_to_srgb_channel(color.g),
            linear_to_srgb_channel(color.b),
        );
    }
    return vec4<f32>(color, out_alpha);
}

// ToneMapLut + ToneMapping. The scene is already linear (the square of
// retail's encoded RGB). Keep the preview black-level correction upstream
// and return H * LUT for linear grading and one final sRGB conversion.
fn tonemap_lut(input_color: vec3<f32>) -> vec3<f32> {
    let floor_rgb = max(0., min(input_color.r, min(input_color.g, input_color.b)));
    let toe = select(0.04, floor_rgb - 6.25 * floor_rgb * floor_rgb, floor_rgb < 0.08);
    let h = max(input_color - select(toe, 0., post.filter_params.y > 0.), vec3<f32>(0.));
    // Studio uses the constructor's full blend and range 4, neutral adaptation.
    let x = min(dot(h, vec3<f32>(0.29891, 0.58661, 0.11448)), 4.);
    let q = max(1. - pow(max(0., 1. - 0.25 * x), 4.), 0.001) / max(0.001, x);
    return h * q;
}

fn linear_to_srgb_channel(value: f32) -> f32 {
    let clamped = clamp(value, 0.0, 1.0);
    let low = clamped * 12.92;
    let high = 1.055 * pow(clamped, 1.0 / 2.4) - 0.055;
    return select(high, low, clamped <= 0.0031308);
}

// Apricot screen effects sample the resolved HDR color before bloom. params
// carries kernel, strength and projected center. mask carries radii, edge
// gradation and viewport aspect.
fn scene_tap(uv: vec2<f32>) -> vec4<f32> {
    return textureSampleLevel(source_texture, source_sampler, uv, 0.);
}

fn donut_strength(delta: vec2<f32>, outer2: f32) -> f32 {
    let inner_uv = delta / max(post.mask.x, 1e-12);
    let inner = select(1., 1. + post.mask.z * (dot(inner_uv, inner_uv) - 1.), post.mask.x > 0.);
    return post.params.y * clamp(min(inner, 0.5 + post.mask.z * (1. - outer2)), 0., 1.);
}

@fragment
fn scene_effect_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let uv = input.uv;
    let base = scene_tap(uv);
    let center = post.params.zw;
    let from_center = uv - center;
    let outer_uv = from_center / post.mask.y;
    let outer2 = dot(outer_uv, outer_uv);
    var gain = post.params.y;
    let f = post.filter_params;
    var filtered = base;
    if post.params.x == 1. {
        // GaussianBlur.shcd interpolates eight UV pairs from VSSampling16.
        // The posteffect manager installs these offsets in cSamplingOffset.
        let offsets = array<vec2<f32>, 16>(
            vec2<f32>(-1.5, -1.5), vec2<f32>(1.5, -1.5),
            vec2<f32>(-1.5, 1.5), vec2<f32>(1.5, 1.5),
            vec2<f32>(-1., -2.), vec2<f32>(0., -2.), vec2<f32>(1., -2.),
            vec2<f32>(-2., -1.), vec2<f32>(-2., 0.), vec2<f32>(-2., 1.),
            vec2<f32>(2., -1.), vec2<f32>(2., 0.), vec2<f32>(2., 1.),
            vec2<f32>(-1., 2.), vec2<f32>(0., 2.), vec2<f32>(1., 2.),
        );
        let weights = array<f32, 16>(
            0.0570505, 0.0570505, 0.0570505, 0.0570505,
            0.053594, 0.0607299, 0.053594, 0.053594, 0.0607299, 0.053594,
            0.053594, 0.0607299, 0.053594, 0.053594, 0.0607299, 0.053594,
        );
        let footprint = f.x * 16. / vec2<f32>(textureDimensions(source_texture));
        var sum = vec4<f32>(0.);
        for (var i = 0u; i < 16u; i++) {
            sum += scene_tap(uv + offsets[i] * footprint) * weights[i];
        }
        return base * 0.100127 + sum;
    }
    if post.params.x == 4. {
        // Full-resolution ChromaticAberration.shcd. Each channel samples an
        // affine transform about the effect center. Translation rotates by 120
        // degrees and scale interpolates by 0, 1/2 and 1 of the authored change.
        let bend = mix(clamp(f.x, 0., 1.), 1., min(outer2, 1.));
        let directions = array<vec2<f32>, 3>(
            vec2<f32>(0., 1.), vec2<f32>(-0.8660254, -0.50000006),
            vec2<f32>(0.86602545, -0.49999991),
        );
        filtered = vec4<f32>(0.);
        for (var c = 0u; c < 3u; c++) {
            let scale = 1. + f32(c) * 0.5 * f.y;
            let transformed = (from_center + directions[c] * f.zw) * scale + center;
            filtered[c] = scene_tap(mix(uv, transformed, bend))[c];
        }
        gain = donut_strength(from_center, outer2);
    } else if post.params.x == 3. {
        // ParallelBlur.shcd normalizes the original and two symmetric tap
        // pairs. bOS disables the negative taps independently of AStr.
        let direction = f.yz / vec2<f32>(post.mask.w, 1.);
        let negative = 1. - f.w;
        var sum = base;
        var weights = 1.;
        for (var i = 1; i <= 2; i++) {
            let delta = direction * (f.x * f32(i) / 8.);
            let weight = 1. - f32(i) / 3.;
            sum += (scene_tap(uv + delta) + negative * scene_tap(uv - delta)) * weight / (1. + negative);
            weights += weight;
        }
        return sum / weights;
    } else if post.params.x == 6. {
        let mask_alpha = clamp(textureSampleLevel(parallel_mask_texture, source_sampler, uv, 0.).a, 0., 1.);
        let weight = post.params.y * mix(mask_alpha, 1., clamp(post.mask.x, 0., 1.));
        let blurred = textureSampleLevel(bloom_texture, source_sampler, uv, 0.).rgb;
        return vec4<f32>(mix(base.rgb, blurred, weight), base.a);
    } else {
        // DonutMerge.shcd applies the smaller of the inner and outer ramps.
        gain = donut_strength(from_center, outer2);
        if post.params.x == 2. {
            // RadialBlur.shcd takes four taps toward the projected center.
            var sum = base;
            var weights = 1.;
            for (var i = 1; i < 4; i++) {
                let weight = 1. - f32(i) * 0.25;
                sum += weight * scene_tap(uv - from_center * f.x * f32(i) / 3.);
                weights += weight;
            }
            return sum / weights;
        } else if post.params.x == 5. {
            filtered = textureSampleLevel(bloom_texture, source_sampler, uv, 0.);
        }
    }
    return mix(base, filtered, gain);
}

// Retail ENVB Track 9 (1024x1 ToneMapLut) + Track 10 (256x1 ColorFilter +
// dual 3x4 ColorFilter_DarkBlend), optionally followed by ToneAdjust 3D LUT.
fn tonemap_lut_1d(input_color: vec3<f32>) -> vec3<f32> {
    let floor_rgb = max(0., min(input_color.r, min(input_color.g, input_color.b)));
    let toe = select(0.04, floor_rgb - 6.25 * floor_rgb * floor_rgb, floor_rgb < 0.08);
    let h = max(input_color - select(toe, 0., post.filter_params.y > 0.), vec3<f32>(0.));
    let luma = dot(h, vec3<f32>(0.29891, 0.58661, 0.11448));
    let u = mix(0.5 / 1024.0, 1.0 - 0.5 / 1024.0, saturate(luma * color_filter.lut_param.w));
    let gain = textureSampleLevel(tonemap_lut_tex, source_sampler, vec2<f32>(u, 0.5), 0.).r;
    return h * gain;
}

fn apply_color_filter(sig: vec3<f32>) -> vec3<f32> {
    let strength = color_filter.lut_param.z;
    if strength <= 0.0 {
        return sig;
    }
    let u = saturate(sig) * color_filter.lut_param.x + color_filter.lut_param.y;
    let curved = vec4<f32>(
        textureSampleLevel(color_filter_lut, source_sampler, vec2<f32>(u.r, 0.5), 0.).r,
        textureSampleLevel(color_filter_lut, source_sampler, vec2<f32>(u.g, 0.5), 0.).r,
        textureSampleLevel(color_filter_lut, source_sampler, vec2<f32>(u.b, 0.5), 0.).r,
        1.0,
    );
    let main_rgb = vec3<f32>(
        dot(color_filter.c_filter[0], curved),
        dot(color_filter.c_filter[1], curved),
        dot(color_filter.c_filter[2], curved),
    );
    var filtered = main_rgb;
    if color_filter.dark_param.w > 0.5 {
        let half_w = max(color_filter.dark_param.y * 0.5, 0.0);
        let y_luma = saturate(dot(main_rgb, vec3<f32>(0.29891, 0.58661, 0.11448)));
        let y_mapped = y_luma * 0.9 + 0.05;
        let lo_edge = max(y_mapped - half_w, 0.05);
        let hi_edge = min(y_mapped + half_w, 0.95);
        let t = saturate((max(color_filter.dark_param.x, 0.0) - lo_edge) / max(hi_edge - lo_edge, 1e-6));
        let w_dark = min(t * t * (3.0 - 2.0 * t), 1.0);
        let dark_in = vec4<f32>(main_rgb * color_filter.lut_param.x + color_filter.lut_param.y, 1.0);
        let dark_rgb = vec3<f32>(
            dot(color_filter.c_filter_dark[0], dark_in),
            dot(color_filter.c_filter_dark[1], dark_in),
            dot(color_filter.c_filter_dark[2], dark_in),
        );
        filtered = mix(main_rgb, dark_rgb, w_dark);
    }
    return mix(sig, filtered, strength);
}

fn game_signal_from_sqrt(signal: vec3<f32>) -> vec3<f32> {
    let exponent = post.filter_params.y;
    if exponent == 1. && post.filter_params.x == 0. { return signal; }
    return pow(saturate(signal), vec3<f32>(exponent));
}

fn tone_mapped_with_color_filter(input: VertexOutput) -> vec4<f32> {
    let sampled = textureSample(source_texture, source_sampler, input.uv);
    var bloom = vec3<f32>(0.);
    if post.params.x > 0. && (post.params.w < 0.5 || sampled.a > 0.) {
        bloom = textureSampleLevel(bloom_texture, source_sampler, input.uv, 0.).rgb;
        if (u32(post.filter_params.z) & 2u) != 0u {
            bloom += textureSampleLevel(parallel_mask_texture, source_sampler, input.uv, 0.).rgb;
        }
    }
    let exposure = post.params.y;
    if post.filter_params.y > 0. {
        let glare_sqrt = glare_merge(bloom * post.params.x, 10.0);
        let a = select(1., saturate(sampled.a), post.params.w > 0.5);
        if a > 0. {
            let scene_sqrt = sqrt(max(sampled.rgb / a, vec3<f32>(0.)));
            let merged_sqrt = glare_composite(
                vec4<f32>(scene_sqrt, a),
                glare_sqrt,
                post.filter_params.w,
            ).rgb;
            let linear = merged_sqrt * merged_sqrt * exposure;
            let sig = apply_color_filter(sqrt(max(tonemap_lut_1d(linear), vec3<f32>(0.))));
            return vec4<f32>(game_signal_from_sqrt(sig), a);
        }
        let scene_sqrt = sqrt(max(sampled.rgb, vec3<f32>(0.)));
        let merged_sqrt = glare_composite(
            vec4<f32>(scene_sqrt, 0.),
            glare_sqrt,
            post.filter_params.w,
        ).rgb;
        let linear = merged_sqrt * merged_sqrt * exposure;
        let sig = apply_color_filter(sqrt(max(tonemap_lut_1d(linear), vec3<f32>(0.))));
        let energy = saturate(game_signal_from_sqrt(sig));
        let peak = max(energy.r, max(energy.g, energy.b));
        return vec4<f32>(energy / max(peak, 1e-8), peak);
    }
    let merged = glare_composite(sampled, bloom * post.params.x, post.filter_params.w);
    let mapped = tonemap_lut_1d(merged.rgb * exposure);
    if color_filter.lut_param.z > 0.0 {
        let sig = apply_color_filter(sqrt(max(mapped, vec3<f32>(0.))));
        let graded_linear = max(sig, vec3<f32>(0.)) * max(sig, vec3<f32>(0.));
        return vec4<f32>(graded_linear, sampled.a);
    }
    return vec4<f32>(mapped, sampled.a);
}

@fragment
fn color_filter_fs(input: VertexOutput) -> @location(0) vec4<f32> {
    let scene = tone_mapped_with_color_filter(input);
    let color = select(scene.rgb, grade(scene.rgb), post.filter_params.x > 0.0);
    if post.filter_params.y > 0. {
        let bg_raw = apply_color_filter(sqrt(max(post.mask.rgb, vec3<f32>(0.))));
        let bg_sig = game_signal_from_sqrt(bg_raw);
        let bg = select(bg_sig, grade(bg_sig), post.filter_params.x > 0.0);
        return game_output(vec4<f32>(color, scene.a), bg);
    }
    return composite_background(color, scene.a);
}
