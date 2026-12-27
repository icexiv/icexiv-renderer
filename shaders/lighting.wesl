// Model shader module, part of the `package` WESL package
// (compiled to OUT_DIR/model.wgsl by the build script).
import package::camera::camera;
import package::bindings::VertexOutput;
import package::shading::{resolve_view_direction};

// Stable preview-lighting contract. These values describe presentation only;
// they are not FFXIV material inputs and must not be tuned to hide texture,
// normal, ColorTable, or shader-family semantic errors. The key direction is
// camera-relative and is defined by the matching PREVIEW_KEY_* coefficients in
// model.rs. Scene values stay linear until the postprocess tone-map pass.
const PREVIEW_KEY_COLOR: vec3<f32> = vec3<f32>(1.0, 0.95, 0.88);
const PREVIEW_DIRECT_DIFFUSE_SCALE: f32 = 2.20;
const PREVIEW_DIRECT_SPECULAR_SCALE: f32 = 1.45;
const PREVIEW_AMBIENT_GROUND: vec3<f32> = vec3<f32>(0.12, 0.10, 0.085);
const PREVIEW_AMBIENT_SKY: vec3<f32> = vec3<f32>(0.30, 0.35, 0.42);
const PREVIEW_AMBIENT_VIEW_FILL: vec3<f32> = vec3<f32>(0.24, 0.215, 0.19);
const PREVIEW_AMBIENT_SCALE: f32 = 0.42;
const PREVIEW_ENV_GROUND: vec3<f32> = vec3<f32>(0.075, 0.065, 0.055);
const PREVIEW_ENV_SKY: vec3<f32> = vec3<f32>(0.34, 0.40, 0.48);
const PREVIEW_ENV_BASE_SCALE: f32 = 0.60;
const PREVIEW_ENV_HORIZON_COLOR: vec3<f32> = vec3<f32>(0.34, 0.27, 0.20);
const PREVIEW_ENV_HORIZON_SCALE: f32 = 0.55;
const PREVIEW_ENV_KEY_COLOR: vec3<f32> = vec3<f32>(1.0, 0.82, 0.64);
const PREVIEW_ENV_KEY_SCALE: f32 = 1.25;
const PREVIEW_ENV_FILL_COLOR: vec3<f32> = vec3<f32>(0.48, 0.62, 0.86);
const PREVIEW_ENV_FILL_SCALE: f32 = 0.55;
// Studio substitutes for the directional irradiance and characterlegacy
// cb4[2].y camera fill. Retail light intensities are frame uniforms.
const PREVIEW_LEGACY_KEY: f32 = PREVIEW_DIRECT_SPECULAR_SCALE / 3.14159265;
const PREVIEW_LEGACY_FILL: f32 = 0.12;

fn environment_fresnel_weight(nv: f32, f0: vec3<f32>, roughness: f32) -> vec3<f32> {
    let grazing = max(f0, vec3<f32>(1.0 - roughness));
    return mix(f0, grazing, pow(1.0 - saturate(abs(nv)), 5.0));
}

fn legacy_directional_gloss(g: f32, wetness: f32) -> f32 {
    return mix(-15.0 * log2(clamp(g, 0.002, 0.99)), 10.0, wetness * wetness);
}

fn legacy_reflection_lobe(normal: vec3<f32>, view: vec3<f32>, light: vec3<f32>, gloss_strength: f32) -> f32 {
    let normal_light = clamp(dot(normal, light), 0.0, 1.0);
    let one_minus_light = 1.0 - normal_light;
    let visibility = min(3.0 - 3.0 * one_minus_light * one_minus_light, 1.0);
    let reflected_view = reflect(-view, normal);
    let reflection_light = clamp(dot(reflected_view, light), 0.0, 1.0);
    return visibility * pow(reflection_light, max(gloss_strength, 0.0));
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    let weight = pow(1.0 - clamp(cos_theta, 0.0, 1.0), 5.0);
    return f0 + (vec3<f32>(1.0) - f0) * weight;
}

fn legacy_camera_reflection_lobe(
    normal: vec3<f32>,
    world_position: vec3<f32>,
    gloss_strength: f32,
    offset: vec3<f32>,
) -> f32 {
    // Installed characterlegacy DXBC proves the auxiliary lobe:
    // V = normalize(-camera-relative position), L = normalize(-position +
    // (0, 0.2, 0)), R = reflect(-V, N), then
    // min(3 - 3 * (1 - saturate(N.L))^2, 1) * saturate(R.L)^Gloss.
    let view = resolve_view_direction(world_position);
    let to_camera_light = camera.camera_position.xyz - world_position
        + offset;
    let has_light_direction = dot(to_camera_light, to_camera_light) > 0.000001;
    let safe_light_direction = to_camera_light
        + select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0), has_light_direction);
    let light = normalize(safe_light_direction);
    return legacy_reflection_lobe(normal, view, light, gloss_strength);
}

fn ggx_distribution(normal_half: f32, roughness: f32) -> f32 {
    let alpha = max(roughness * roughness, 0.001);
    let alpha_squared = alpha * alpha;
    let denominator = normal_half * normal_half * (alpha_squared - 1.0) + 1.0;
    return alpha_squared / max(3.14159265 * denominator * denominator, 1e-12);
}

struct AnisotropyFrame {
    tangent: vec3<f32>,
    bitangent: vec3<f32>,
    available: bool,
};

fn resolve_anisotropy_frame(input: VertexOutput, normal: vec3<f32>) -> AnisotropyFrame {
    let source_bitangent = input.bitangent.xyz;
    let tangent_candidate = cross(source_bitangent, normal);
    let has_frame = dot(tangent_candidate, tangent_candidate) > 0.0001;
    let fallback_axis = select(
        vec3<f32>(0.0, 1.0, 0.0),
        vec3<f32>(1.0, 0.0, 0.0),
        abs(normal.x) < 0.9,
    );
    let fallback_tangent = normalize(cross(fallback_axis, normal));
    let tangent = normalize(select(fallback_tangent, tangent_candidate, has_frame));
    let bitangent = normalize(cross(normal, tangent));

    var out: AnisotropyFrame;
    out.tangent = tangent;
    out.bitangent = bitangent;
    out.available = has_frame;
    return out;
}

fn ggx_anisotropic_distribution(
    normal: vec3<f32>,
    half_dir: vec3<f32>,
    roughness: f32,
    anisotropy: f32,
    frame: AnisotropyFrame,
) -> f32 {
    let strength = clamp(anisotropy, 0.0, 1.0);
    if strength < 0.0001 || !frame.available {
        return ggx_distribution(max(dot(normal, half_dir), 0.0), roughness);
    }

    // MeddleTools proves that the ColorTable specular-ramp alpha feeds the
    // Principled anisotropy input. The preview keeps its existing GGX model and
    // uses the standard aspect-preserving anisotropic GGX NDF; the exact FFXIV
    // lobe and tangent rotation remain unknown.
    let alpha = max(roughness * roughness, 0.001);
    let aspect = sqrt(max(1.0 - 0.9 * strength, 0.1));
    let alpha_tangent = max(alpha / aspect, 0.001);
    let alpha_bitangent = max(alpha * aspect, 0.001);
    let tangent_half = dot(frame.tangent, half_dir) / alpha_tangent;
    let bitangent_half = dot(frame.bitangent, half_dir) / alpha_bitangent;
    let normal_half = max(dot(normal, half_dir), 0.0);
    let denominator = tangent_half * tangent_half
        + bitangent_half * bitangent_half
        + normal_half * normal_half;
    return 1.0 / max(
        3.14159265 * alpha_tangent * alpha_bitangent * denominator * denominator,
        0.0001,
    );
}

fn ggx_geometry_schlick(normal_dot: f32, roughness: f32) -> f32 {
    let radius = roughness + 1.0;
    let k = radius * radius * 0.125;
    return normal_dot / max(normal_dot * (1.0 - k) + k, 0.0001);
}

// Both lights select the second isotropic lobe with P8. P28 never enters DG.
fn ggx_dg(n: vec3<f32>, h: vec3<f32>, nv: f32, nl: f32, r: f32, dual: bool,
          anisotropy: f32, frame: AnisotropyFrame) -> f32 {
    let nh = saturate(dot(n, h));
    let g = ggx_geometry_schlick(nv, r) * ggx_geometry_schlick(nl, r);
    if !dual {
        return ggx_anisotropic_distribution(n, h, r, anisotropy, frame) * g;
    }
    let narrow = max(r * r, 0.001);
    let g2 = ggx_geometry_schlick(nv, narrow) * ggx_geometry_schlick(nl, narrow);
    return mix(ggx_distribution(nh, r) * g, ggx_distribution(nh, narrow) * g2, 0.15);
}

fn race_ambient_gain(race: u32) -> f32 {
    return select(0.75, 0.85, race == 3u);
}

fn coverage_visibility(coverage: f32, visibility: f32) -> f32 {
    return saturate(2. + coverage * (visibility - 1.));
}

fn wet_roughness(r: f32, m: f32, b: f32) -> f32 {
    let adjusted = select(max(0.1, r - 0.08), 0.4 - 0.1 * m, r > 0.48 - 0.1 * m);
    return mix(r, adjusted, b);
}

fn wet_reflectance(s: vec3<f32>, m: f32, b: f32, legacy: bool) -> vec3<f32> {
    let power = select(0.3, 0.2, legacy);
    let gain = select(1. - m, 0.3, legacy);
    let cap = max(1., max(s.r, max(s.g, s.b)));
    return min(vec3<f32>(cap), s + gain * b * pow(max(s, vec3<f32>(0.)), vec3<f32>(power)));
}

fn studio_environment(direction: vec3<f32>, roughness: f32) -> vec3<f32> {
    let ray = normalize(direction);
    let vertical = clamp(ray.y * 0.5 + 0.5, 0.0, 1.0);
    var color = mix(PREVIEW_ENV_GROUND, PREVIEW_ENV_SKY, vertical)
        * PREVIEW_ENV_BASE_SCALE;

    let horizon_width = mix(5.0, 1.5, roughness);
    let horizon = pow(max(1.0 - abs(ray.y), 0.0), horizon_width);
    color += PREVIEW_ENV_HORIZON_COLOR * horizon * PREVIEW_ENV_HORIZON_SCALE;

    let key_direction = normalize(vec3<f32>(-0.55, 0.45, 0.70));
    let fill_direction = normalize(vec3<f32>(0.72, 0.18, 0.67));
    // A cosine-power lobe integrates to 2*pi/(n+1) over its hemisphere.
    let key_power = mix(44.0, 5.0, roughness);
    let fill_power = mix(72.0, 7.0, roughness);
    let key = pow(saturate(dot(ray, key_direction)), key_power) * (key_power + 1.0) / 45.0;
    let fill = pow(saturate(dot(ray, fill_direction)), fill_power) * (fill_power + 1.0) / 73.0;
    color += PREVIEW_ENV_KEY_COLOR * key * PREVIEW_ENV_KEY_SCALE;
    color += PREVIEW_ENV_FILL_COLOR * fill * PREVIEW_ENV_FILL_SCALE;
    return color;
}

fn hemisphere_irradiance(normal: vec3<f32>, view: vec3<f32>) -> vec3<f32> {
    let vertical = clamp(normal.y * 0.5 + 0.5, 0.0, 1.0);
    let view_fill = sqrt(max(dot(normal, view), 0.0));
    return mix(PREVIEW_AMBIENT_GROUND, PREVIEW_AMBIENT_SKY, vertical)
        + PREVIEW_AMBIENT_VIEW_FILL * view_fill;
}

// directionallighting.1:155-287, hair.3:124-355. All directions share
// the renderer's world frame. The angular shift table is already in radians.
fn strand_angle(x: f32) -> f32 {
    let u = saturate(abs(x));
    return sign(x) * (1.57079637 - (1.57079637 - 0.156583*u)*sqrt(1.-u));
}

fn longitudinal(x: f32, width: f32) -> f32 {
    let s = max(width, 1e-6);
    let u = x/s;
    return exp(-0.5*u*u)/(2.50662827*s);
}

fn strand_fresnel(x: f32) -> f32 {
    return 0.046521 + 0.953479 * pow(1.-saturate(x), 5.);
}

fn marschner(t: vec3<f32>, v: vec3<f32>, l: vec3<f32>, r: f32,
    base: vec3<f32>, absorption: f32, shifts: vec4<f32>, widths: vec2<f32>) -> vec3<f32> {
    let a = saturate(dot(t,v));
    let b = clamp(dot(t,l), -1., 1.);
    let q = dot(v,l);
    let d = max(cos(0.5*abs(strand_angle(a)-strand_angle(b))), 1e-5);
    let u = l-b*t;
    let w = v-a*t;
    let p = dot(u,w)*inverseSqrt(dot(u,u)*dot(w,w)+0.0001);
    let h = sqrt(saturate(0.5+0.5*p));
    let eta = 1.19/d+0.36*d;
    let s = sin(shifts.y);
    let offset = 2.*s*(h*cos(shifts.y)*sqrt(1.-a*a)+a*s);
    let primary = 0.25*h*longitudinal(a+b-offset,1.41421356*h*r*r)
        * strand_fresnel(sqrt(saturate(0.5+0.5*q))) * mix(1.,absorption,saturate(-q));
    let k = h*(1.+(0.6-0.8*p)/eta);
    let color = clamp(abs(shifts.x*base), vec3<f32>(1e-8), vec3<f32>(1.));
    let width = mix(vec2<f32>(r),vec2<f32>(1.),widths);
    let transmit = 1.-strand_fresnel(d*sqrt(max(0.,1.-k*k)));
    let tt = absorption*longitudinal(a+b-shifts.z,width.x*width.x)
        * exp(-3.65*p-3.98)*transmit*transmit
        * pow(color,vec3<f32>(0.5*sqrt(max(0.,1.-k*k/(eta*eta)))/d));
    let f = strand_fresnel(0.5*d);
    let trt = longitudinal(a+b-shifts.w,width.y*width.y)
        * exp(17.*p-16.78)*f*(1.-f)*(1.-f)*pow(color,vec3<f32>(0.8/d));
    return max(vec3<f32>(0.),vec3<f32>(primary)+tt+trt);
}

// -sss_kernel_ssst.tex, RGBA16F, columns 28..30. Profiles 5 and 6
// share the red channel of profile 0 across all three channels.
fn backscatter(profile: f32, m: f32) -> vec3<f32> {
    if m >= 1. { return vec3<f32>(0.); }
    let weight = exp2(-16.*m*m*vec3<f32>(40.0748634,10.304965,1.58537912));
    let rgb = weight.x*vec3<f32>(0.412353516,0.632324219,0.991699219)
        + weight.y*vec3<f32>(0.392578125,0.3671875,0.00791168213)
        + weight.z*vec3<f32>(0.18737793,0.00010293722,0.);
    return select(rgb,rgb.rrr,profile == 5. || profile == 6.);
}
