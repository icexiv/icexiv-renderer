// Screen-space background refraction for characterglass.shpk and water/river.shpk.
// Uses read-only storage textures in group 0 (bindings 3 & 4) so the fragment stage
// stays strictly within WebGPU's 16 sampled-texture and 16 sampler limits.

import package::bindings::{FragmentOutput, VertexOutput, camera, material};
import package::world_environment::weather_fog;
import package::shading::SurfaceShadingResult;

@group(0) @binding(3) var refraction_color: texture_storage_2d<rgba16float, read>;
@group(0) @binding(4) var refraction_depth: texture_storage_2d<r32float, read>;

struct RefractionTap {
    color: vec4<f32>,
    depth: f32,
    valid: f32,
};

fn project_world_to_uv(world_pos: vec3<f32>) -> vec3<f32> {
    let clip = camera.view_proj * vec4<f32>(world_pos, 1.0);
    if clip.w <= 1e-5 {
        return vec3<f32>(-1.0, -1.0, 0.0);
    }
    let ndc = clip.xyz / clip.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    return vec3<f32>(uv, ndc.z);
}

fn reconstruct_world_position(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let h = camera.inverse_view_proj * vec4<f32>(ndc, depth, 1.0);
    let inv_w = select(1.0 / max(h.w, 1e-6), -1.0 / max(-h.w, 1e-6), h.w < 0.0);
    return h.xyz * inv_w;
}

// Depth-aware bilinear fetch: any texel closer than the refracting surface is rejected
// so foreground occluders (frames, rocks, shoreline, limbs) never bleed into glass or water.
fn sample_refraction_scene(
    target_uv: vec2<f32>,
    surface_z: f32,
    cur_pixel: vec2<i32>,
    dims: vec2<i32>,
) -> RefractionTap {
    let dims_f = vec2<f32>(dims);
    let max_coord = dims - vec2<i32>(1);
    let min_uv = vec2<f32>(0.5) / dims_f;
    let max_uv = vec2<f32>(1.0) - min_uv;
    let clamped_uv = clamp(target_uv, min_uv, max_uv);
    let texel = clamped_uv * dims_f - vec2<f32>(0.5);
    let p0 = clamp(vec2<i32>(floor(texel)), vec2<i32>(0), max_coord);
    let p1 = min(p0 + vec2<i32>(1), max_coord);
    let f = clamp(texel - vec2<f32>(p0), vec2<f32>(0.0), vec2<f32>(1.0));

    let p00 = vec2<i32>(p0.x, p0.y);
    let p10 = vec2<i32>(p1.x, p0.y);
    let p01 = vec2<i32>(p0.x, p1.y);
    let p11 = vec2<i32>(p1.x, p1.y);

    let d00 = textureLoad(refraction_depth, p00).r;
    let d10 = textureLoad(refraction_depth, p10).r;
    let d01 = textureLoad(refraction_depth, p01).r;
    let d11 = textureLoad(refraction_depth, p11).r;

    let z_floor = surface_z - 1e-4;
    let w00 = (1.0 - f.x) * (1.0 - f.y) * select(0.0, 1.0, d00 >= z_floor);
    let w10 = f.x * (1.0 - f.y) * select(0.0, 1.0, d10 >= z_floor);
    let w01 = (1.0 - f.x) * f.y * select(0.0, 1.0, d01 >= z_floor);
    let w11 = f.x * f.y * select(0.0, 1.0, d11 >= z_floor);
    let w_sum = w00 + w10 + w01 + w11;

    if w_sum > 0.001 {
        let c = textureLoad(refraction_color, p00) * w00
            + textureLoad(refraction_color, p10) * w10
            + textureLoad(refraction_color, p01) * w01
            + textureLoad(refraction_color, p11) * w11;
        let d = (d00 * w00 + d10 * w10 + d01 * w01 + d11 * w11) / w_sum;
        return RefractionTap(c / w_sum, d, 1.0);
    }
    return RefractionTap(
        textureLoad(refraction_color, cur_pixel),
        textureLoad(refraction_depth, cur_pixel).r,
        0.0,
    );
}

fn viewport_border_fade(uv: vec2<f32>) -> f32 {
    let margin = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    return smoothstep(0.0, 0.04, margin);
}

fn apply_screen_refraction(
    shaded: SurfaceShadingResult,
    input: VertexOutput,
) -> FragmentOutput {
    var out = shaded.output;
    let dims = vec2<i32>(textureDimensions(refraction_color));
    let dims_f = vec2<f32>(dims);
    let cur_pixel = clamp(vec2<i32>(input.clip_position.xy), vec2<i32>(0), dims - vec2<i32>(1));
    let screen_uv = input.clip_position.xy / dims_f;
    let border = viewport_border_fade(screen_uv);
    let scene_depth_here = textureLoad(refraction_depth, cur_pixel).r;
    let has_scene_behind = scene_depth_here < 0.999999 && scene_depth_here >= input.clip_position.z - 1e-4;
    let cur_bg = textureLoad(refraction_color, cur_pixel);

    if material.glass_optics.z > 0.5 {
        // characterglass.shpk: Snell refraction by 1/IOR displaced across authored thickness,
        // depth-rejected against foreground geometry, with Beer-Lambert tinting and Fresnel reflection.
        let ior = max(material.glass_optics.x, 0.001);
        let thickness = max(material.glass_optics.y, 0.0);
        let raw_ray = refract(-shaded.view, shaded.normal, 1.0 / ior);
        let ray = select(-shaded.view, raw_ray, dot(raw_ray, raw_ray) > 0.001);
        let coverage = clamp(mix(input.color.a, 1.0, material.alpha_composition_params.x), 0.0, 1.0);
        let edge = coverage * (0.04 + 0.96 * pow(1.0 - shaded.normal_view, 5.0));
        let path_length = thickness / max(abs(dot(ray, shaded.normal)), 0.05);
        var effective_step = min(path_length, thickness * 10.0);
        if has_scene_behind {
            let behind_world = reconstruct_world_position(screen_uv, scene_depth_here);
            let gap = max(length(behind_world - input.world_position), 0.0);
            effective_step = min(effective_step, gap);
        }
        let exit_pos = input.world_position + ray * effective_step;
        let proj = project_world_to_uv(exit_pos);
        let refracted_uv = mix(screen_uv, proj.xy, select(0.0, border, proj.z > 0.0));
        var tap = sample_refraction_scene(refracted_uv, input.clip_position.z, cur_pixel, dims);
        if tap.color.a < 0.01 && cur_bg.a > 0.01 {
            tap = RefractionTap(cur_bg, scene_depth_here, 0.0);
        }

        let transmittance = exp(-max(vec3<f32>(1.0) - shaded.surface_base, vec3<f32>(0.0)) * path_length);
        let absorption = coverage * (vec3<f32>(1.0) - transmittance);
        let transmission_tint = mix(vec3<f32>(1.0), transmittance, coverage);
        let absorbed_alpha = clamp(
            shaded.surface_alpha + (1.0 - shaded.surface_alpha) * max(absorption.r, max(absorption.g, absorption.b)),
            0.0,
            1.0,
        );
        let surface_alpha = clamp(edge + (1.0 - edge) * absorbed_alpha, 0.0, 1.0);
        let glass_body_rgb = max(shaded.pre_glass_rgb - shaded.direct_specular - shaded.emissive_layer, vec3<f32>(0.0));
        let surface_rgb = glass_body_rgb * (1.0 - edge) * absorbed_alpha
            + shaded.reflected * edge
            + shaded.direct_specular * coverage
            + shaded.emissive_layer;
        let transmitted_rgb = tap.color.rgb * transmission_tint * (1.0 - edge) * (1.0 - shaded.surface_alpha);
        let composed_rgb = surface_rgb + transmitted_rgb;

        let bg_cov = clamp(tap.color.a, 0.0, 1.0);
        let final_alpha = clamp(surface_alpha + (1.0 - surface_alpha) * bg_cov, 0.0, 1.0);
        var final_rgb = composed_rgb / max(final_alpha, 0.001);
        if shaded.world_active {
            final_rgb = weather_fog(camera, final_rgb, input.world_position);
        }
        out.color = vec4<f32>(final_rgb, final_alpha);
        out.glare_delta.a = final_alpha;
        return out;
    }

    if material.feature_params.y > 0.5 {
        // water.shpk / river.shpk: Snell refraction (eta = 0.75, IOR = 4/3) scaled by real
        // water depth from the scene depth snapshot (falling back to baked bathymetry when unbounded).
        let baked_column = max(input.flow1.w, 0.0);
        let baked_path = baked_column / max(abs(shaded.view.y), 0.12);
        var effective_path = baked_path;
        var effective_column = baked_column;
        if has_scene_behind {
            let bed_world = reconstruct_world_position(screen_uv, scene_depth_here);
            effective_path = max(length(bed_world - input.world_position), 0.0);
            effective_column = max(input.world_position.y - bed_world.y, 0.0);
        }

        let raw_ray = refract(-shaded.view, shaded.normal, 0.75);
        let ray = select(-shaded.view, raw_ray, dot(raw_ray, raw_ray) > 0.001);
        let offset_dist = min(effective_path, 0.35);
        let refracted_pos = input.world_position + ray * offset_dist;
        let proj = project_world_to_uv(refracted_pos);
        let refracted_uv = mix(screen_uv, proj.xy, select(0.0, border, proj.z > 0.0));
        var tap = sample_refraction_scene(refracted_uv, input.clip_position.z, cur_pixel, dims);
        if tap.color.a < 0.01 && cur_bg.a > 0.01 {
            tap = RefractionTap(cur_bg, scene_depth_here, 0.0);
        }

        // Depth-driven absorption and shoreline transparency (matching water/river PS modes).
        var optical_depth = max(distance(camera.camera_position.xyz, input.world_position) - material.water_optics.w, 0.0);
        if material.water_optics.x > 0.5 {
            optical_depth = effective_path;
            if material.water_optics.x > 1.5 {
                optical_depth += effective_column;
            }
        }
        let deep = max(material.water_deep_color.rgb, vec3<f32>(0.0));
        let peak = max(max(deep.r, deep.g), max(deep.b, 0.001));
        let extinction = vec3<f32>(1.5) - 0.5 * deep / peak;
        let water_absorption = 1.0 - exp(-material.water_optics.y * optical_depth * extinction);
        let water_coverage = 1.0 - exp(-effective_path * material.water_deep_color.a);

        // Underwater body: tint refracted scene by g_RefractionColor and absorb into lit deep water.
        let shallow_refracted = tap.color.rgb * clamp(material.water_refraction_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
        let absorbed_body = mix(shallow_refracted, shaded.water_deep_lit, water_absorption);
        let underwater_rgb = mix(tap.color.rgb, absorbed_body, water_coverage);

        // Layer foam, Fresnel sky/environment reflection, and direct water specular highlights.
        let foam = shaded.water_foam;
        let with_foam = mix(underwater_rgb, shaded.water_foam_lit, foam);
        let reflection_weight = clamp(material.water_optics.z, 0.0, 1.0)
            * (0.0204 + 0.9796 * pow(1.0 - shaded.normal_view, 5.0));
        let water_surface_rgb = mix(with_foam, shaded.reflected * camera.viewport.w, reflection_weight)
            + shaded.direct_specular;

        let opacity = clamp(shaded.water_surface_alpha, 0.0, 1.0);
        let composed_rgb = mix(tap.color.rgb, water_surface_rgb, opacity);

        let surface_alpha = clamp(opacity * max(max(water_coverage, foam), reflection_weight), 0.0, 1.0);
        let bg_cov = clamp(tap.color.a, 0.0, 1.0);
        let final_alpha = clamp(surface_alpha + (1.0 - surface_alpha) * bg_cov, 0.0, 1.0);
        var final_rgb = composed_rgb / max(final_alpha, 0.001);
        if shaded.world_active {
            final_rgb = weather_fog(camera, final_rgb, input.world_position);
        }
        out.color = vec4<f32>(final_rgb, final_alpha);
        out.glare_delta.a = final_alpha;
        return out;
    }

    return out;
}
