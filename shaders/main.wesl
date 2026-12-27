import package::alpha::{game_dither_threshold, ordered_dither_threshold, resolve_material_alpha};
import package::arrays::{neutral_detail_array, resolve_detail_array, resolve_tile_array};

import package::camera::camera;
import package::bindings::{housing_crest, reflection_catchlight, FragmentOutput, VertexInput, VertexOutput, base_color_sampler, base_color_texture, emissive_texture, linear_repeat, mask_texture, material, normal_texture, secondary_base_texture};
import package::color_table::{sample_color_table_base};
import package::dissolve::dissolve_at;
import package::debug::{debug_fragment_output};
import package::refraction::apply_screen_refraction;
import package::shading::{SurfaceShadingResult, resolve_lightshaft_color, resolve_surface_output};
import package::skinning::{JointData, joint_data, plate_position, skin_vertex, scene_normal};
import package::surface::{ExtraProperties, SurfacePassFlags, shader_type_index, resolve_color_table_blend, resolve_extra_properties, resolve_surface_pass_flags, resolve_surface_samples, resolve_surface_state, resolve_texture_mip_bias, resolve_uv};

// Character VS48 uses COLOR1.r squared for the weight and COLOR1.g to the fifth
// power for the spatial frequency. Preview wind uses a smooth procedural noise phase.
fn wind_at(input: VertexInput, wind: vec3<f32>, bg: vec4<f32>, instance: vec4<f32>, time: f32) -> vec3<f32> {
    if material.bg_env_modes.y > 0.5 {
        if input.color1.a < 0. { return vec3<f32>(0.); }
        let phase = time * bg.w + instance.y + input.color1.g * 6.2831853;
        return instance.x * (wind * (input.color1.r * sin(phase))
            + bg.xyz * (0.05 * input.color1.b * instance.z));
    }
    let weight = input.color1.r * input.color1.r * material.movement_shaft.x;
    if input.color1.a < 0.0 || weight <= 0.0 || dot(wind, wind) <= 0.0 { return vec3<f32>(0.0); }
    let coord = input.position.xz * pow(abs(input.color1.g), 5.0) + vec2<f32>(0.5);
    let noise = 0.5 + 0.5 * sin(coord.x * 4.0) * cos(coord.y * 4.0);
    let phase = time * 6.2831853 / (noise + 0.1);
    let wave = sin(phase) + 0.9 * sin(2.0 * phase + noise);
    let offset = wind * wave * weight;
    return offset * min(1.0, material.movement_shaft.y / max(length(offset), 0.00001));
}

fn vertex_wind(input: VertexInput) -> vec3<f32> {
    return wind_at(input,camera.instance_env_parameter.yzw,camera.bg_wind,joint_data.bg_environment,camera.options.z);
}

@group(0) @binding(9) var bg_wave_field: texture_2d<f32>;
@group(0) @binding(10) var wave_sampler: sampler;

// bgprop VS14/18. The simulation supplies the time-varying RG vector;
// the vertex program samples mip 0 and bends about the instance origin.
fn prop_wave_with(
    world: mat4x4<f32>,
    position: vec3<f32>,
    weight: f32,
    field: texture_2d<f32>,
    area: vec4<f32>,
    params: vec2<f32>,
) -> vec3<f32> {
    if area.z == 0. || material.bg_env_modes.y < 1.5 || weight <= 0. { return vec3<f32>(0.); }
    let sample_pos = mix(world[3].xz, position.xz, params.x);
    let uv = (sample_pos - area.xy) * area.z * 0.5 + 0.5;
    let rg = textureSampleLevel(field, wave_sampler, uv, 0.).rg;
    let magnitude = length(rg);
    let t = 1. - saturate(magnitude / area.w);
    let angle = (1. - t*t) * 1.04719758;
    let xz = sin(angle) * rg / (magnitude + 0.00001);
    let scale = length(vec3<f32>(world[0].y, world[1].y, world[2].y));
    return vec3<f32>(xz.x, cos(angle) - 1., xz.y) * (weight * scale * params.y);
}

fn prop_wave(position: vec3<f32>, weight: f32) -> vec3<f32> {
    return prop_wave_with(joint_data.world, position, weight, bg_wave_field, camera.wave_area, camera.wave_params.xy);
}

fn surface_vertex(input: VertexInput) -> VertexOutput {
    var position = vec4<f32>(plate_position(input.position, input.normal, input.texcoord5), 1.0);
    var normal = input.normal;
    var bitangent = input.bitangent.xyz;
    if joint_data.count > 0u {
        let skinned = skin_vertex(
            position,
            normal,
            bitangent,
            input.joints,
            input.weights0,
            input.weights1,
        );
        position = skinned.position;
        normal = skinned.normal;
        bitangent = skinned.bitangent;
    }
    @if(full) let model_y = position.y;
    var shaft_alignment = 1.;
    let sun_ray = select(camera.light_dir.xyz, -camera.light_dir.xyz, camera.light_dir.y >= 0.);
    @if(shaft) let ray = material.lightshaft_ray.xyz;
    @if(shaft) let type1 = material.bg_env_modes.z > 0.5 && dot(ray, ray) > 1e-10;
    @if(shaft) if type1 {
        position = vec4<f32>(position.xyz - input.color.r * ray, position.w);
    }
    position = joint_data.world * position;
    @if(shaft) if type1 {
        let scaled_ray = (joint_data.world * vec4<f32>(ray, 0.)).xyz;
        position += vec4<f32>(sun_ray * length(scaled_ray) * input.color.r, 0.);
        let rotation = mat3x3<f32>(normalize(joint_data.world[0].xyz),
            normalize(joint_data.world[1].xyz), normalize(joint_data.world[2].xyz));
        shaft_alignment = saturate(dot(normalize(rotation * ray), sun_ray));
    }
    @if(bg) if input.color1.a >= 0. {
        position = vec4<f32>(position.xyz + prop_wave(position.xyz, input.color1.r), position.w);
    }
    position = vec4<f32>(position.xyz + vertex_wind(input), position.w);
    normal = scene_normal(normal);
    let world_bitangent = (joint_data.world * vec4<f32>(bitangent, 0.0)).xyz;
    let bitangent_len_sq = dot(world_bitangent, world_bitangent);
    let safe_world_bitangent = world_bitangent
        * select(1.0, inverseSqrt(max(bitangent_len_sq, 1.0e-8)), bitangent_len_sq > 1.0e-8);
    var out: VertexOutput;
    out.clip_position = camera.view_proj * position;
    @if(full) out.normal = normalize(normal);
    out.uv0 = input.texcoord0.xy;
    @if(full) out.bitangent = vec4<f32>(safe_world_bitangent, input.bitangent.w);
    out.color = select(input.color, vec4<f32>(input.color.rgb * input.color.rgb, input.color.a),
        material.multi_specular_vertex_mode.w != 0.0 && camera.options.w != 12.0);
    @if(!full) out.uv1 = input.texcoord0.zw;
    @if(full) out.uv1_texcoord2 = vec4<f32>(input.texcoord0.zw, input.texcoord2);
    @if(full) out.uv23 = input.texcoord1;
    @if(bg) if material.detail_params.w > 4.5 {
        // 8-layer terrain splat reuses uv23 (unused by terrain.shpk) for COLOR1.rgba weights (layers 4..7).
        out.uv23 = input.color1;
    }
    @if(debug_view) {
        let mode = camera.options.w;
        out.debug_attribute = select(input.color1.rgb, normalize(scene_normal(input.normal1)), mode == 25.);
        if mode == 26. { out.debug_attribute = input.flow0.xyz; }
        if mode == 27. { out.debug_attribute = input.flow1.xyz; }
    }
    @if(organic) if material.organic_type[0].x == 1. {
        // Hair VS TANGENT0 is the packed MDL flow, distinct from BINORMAL0.
        var strand = input.flow0.xyz * 2. - 1.;
        if dot(input.flow0.xyz, input.flow0.xyz) == 0. { strand = vec3<f32>(0.); }
        if joint_data.count > 0u {
            strand = skin_vertex(vec4<f32>(input.position, 1.), input.normal, strand,
                input.joints, input.weights0, input.weights1).bitangent;
        }
        let world_strand = (joint_data.world * vec4<f32>(strand, 0.)).xyz;
        out.strand = world_strand / max(length(world_strand), 1e-6);
    }
    @if(bg || water || pbr) out.authored_tangent = input.flow0.xyz;
    @if(stockings) {
        // Stockings VS2 carries a second packed bitangent for the skin UVs.
        var frame = input.flow0.xyz * 2. - 1.;
        if joint_data.count > 0u {
            frame = skin_vertex(vec4<f32>(input.position, 1.), input.normal, frame,
                input.joints, input.weights0, input.weights1).bitangent;
        }
        let world_frame = (joint_data.world * vec4<f32>(frame, 0.)).xyz;
        out.underlay_frame = vec4<f32>(world_frame / max(length(world_frame), 1e-6), input.flow0.w * 2. - 1.);
        out.underlay_color = vec4<f32>(input.color.rgb * input.color.rgb, input.color.a);
    }
    @if(crystal) {
        out.crystal_emission = joint_data.crystal_emission;
        out.crystal_gain = joint_data.crystal_gain.x;
    }
    @if(organic) {
        let paint = joint_data.face_paint_uv;
        let u = input.texcoord0.z * material.character_decal_uv.x + material.character_decal_uv.y;
        out.face_paint_uv.x = u * paint.x + paint.z;
        out.face_paint_uv.y = input.texcoord0.w * paint.y + paint.w;
        let side = saturate(vec2<f32>(-input.bitangent.w, input.bitangent.w));
        let rates = joint_data.wrinkle_weights;
        out.wrinkle_weights = vec4<f32>(dot(rates[0].xy, side), dot(rates[0].zw, side), dot(rates[1].xy, side), dot(rates[1].zw, side));
        out.wrinkle_weights_extra.x = dot(rates[2].xy, side);
        out.wrinkle_weights_extra.y = dot(rates[2].zw, side);
    }
    @if(water) {
        // Unbounded standalone water uses one authored attenuation length.
        let column = input.flow1.w * length(joint_data.world[1].xyz);
        out.water_column = select(column, 1.0 / max(material.water_optics.y, 0.001), input.flow1.w < 0.0);
    }
    @if(bg) out.normal1 = normalize(scene_normal(input.normal1));
    @if(bg) out.bitangent1 = vec4<f32>((joint_data.world * vec4<f32>(input.bitangent1.xyz,0.0)).xyz,input.bitangent1.w);

    out.modulation = joint_data.modulation;
    // Stealth uses the same ordered coverage in all raster passes.
    if (joint_data.optics_flags.z >> 24u) == 4u {
        out.modulation.a *= 1. - f32((joint_data.optics_flags.z >> 16u) & 255u)/255.;
    }
    @if(shaft) {
        let rotation = mat3x3<f32>(normalize(joint_data.world[0].xyz),
            normalize(joint_data.world[1].xyz), normalize(joint_data.world[2].xyz));
        let axis_u = rotation * material.lightshaft_tex_u.xyz;
        let axis_v = rotation * material.lightshaft_tex_v.xyz;
        let coordinate = vec2<f32>(dot(axis_u, position.xyz), dot(axis_v, position.xyz));
        let uv1 = coordinate + round(material.lightshaft_tex_anim.xy) * camera.options.z / 2048.0;
        @if(full) out.uv1_texcoord2 = vec4<f32>(uv1, out.uv1_texcoord2.zw);
        @if(!full) out.uv1 = uv1;
        var face_normal = normalize(normal);
        @if(shaft) if type1 {
            // VS1 shortest-arc rotation of the local normal from ray to sun.
            let local_ray = normalize(ray);
            let axis = cross(local_ray, sun_ray);
            let d = dot(local_ray, sun_ray);
            if d > -0.99999 {
                face_normal = input.normal + cross(axis, input.normal)
                    + cross(axis, cross(axis, input.normal)) / (1. + d);
            }
            out.color.a *= shaft_alignment * shaft_alignment;
        }
        let facing = dot(face_normal, camera.view_dir.xyz);
        let angle = mix(facing * facing, 1.0, material.movement_shaft.z);
        let distance_to_instance = distance(camera.camera_position.xyz, joint_data.world[3].xyz);
        // Client RVA 2ae268..2ae326 and 2ae4b7. The low byte is red.
        var gain = joint_data.shaft_gain;
        if joint_data.shaft_far > 0. {
            gain *= 1. - pow(saturate(distance_to_instance / joint_data.shaft_far), 8.);
        }
        let rgb = unpack4x8unorm(joint_data.shaft_rgb).rgb;
        out.modulation = vec4<f32>(out.modulation.rgb * rgb * gain, out.modulation.a);
        out.color.a *= angle * clamp(distance_to_instance * material.movement_shaft.w - 1.0, 0.0, 1.0);
    }
    @if(full) out.world_position = position.xyz;
    @if(full) {
        let i = joint_data.waterline;
        let local = clamp((model_y * joint_data.camera_offset_scale.w + i.y) * i.x, i.z, i.w);
        let wetness = select(camera.material_optics.z, local, (joint_data.optics_flags.y & 1u) != 0u);
        out.model_position = vec4<f32>(input.position, wetness);
    }
    return out;
}

fn apply_actor_coverage(input: VertexOutput) {
    if input.modulation.a < 1.0 && input.modulation.a <= ordered_dither_threshold(input.clip_position.xy) { discard; }
}

@if(full)
@fragment
fn fs_point_shadow(input: VertexOutput) -> @builtin(frag_depth) f32 {
    // A bilinear comparison can read up to one shadow texel away on both axes.
    // Account for depth variation across that footprint on sloped casters.
    let z = input.clip_position.z;
    let stored = min(1., z + fwidth(z) + 0.000001);
    clip_depth(input);
    return stored;
}

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    return surface_vertex(input);
}

@if(full)
@vertex
fn vs_outline(input: VertexInput) -> VertexOutput {
    var out = surface_vertex(input);
    let width = clamp(material.outline_params.a, 0., 0.1);
    // Keep the expanded hull behind the source face on thin, two-sided sheets.
    let toward_eye = normalize(camera.camera_position.xyz - out.world_position);
    out.world_position += (out.normal - toward_eye) * width;
    out.clip_position = camera.view_proj * vec4<f32>(out.world_position, 1.);
    return out;
}

@if(full)
@fragment
fn fs_outline(input: VertexOutput) -> FragmentOutput {
    apply_actor_coverage(input);
    if resolve_surface_pass_flags().is_mask && depth_alpha(input) < material.render.w { discard; }
    _ = dissolve_at(input);
    var out: FragmentOutput;
    out.color = vec4<f32>(clamp(material.outline_params.rgb, vec3<f32>(0.0), vec3<f32>(1.0)) * input.modulation.rgb, 1.0);
    return out;
}

// Water/river.shpk use the authored transparency as their alpha source.
@if(water)
@fragment
fn fs_water_receiver(input: VertexOutput) {
    apply_actor_coverage(input);
    let flags = resolve_surface_pass_flags();
    let alpha = resolve_material_alpha(input.color.a, 1.0, 1.0, 1.0, false, false);
    if (flags.uses_alpha && alpha < 0.01) || (flags.is_mask && alpha < material.render.w) {
        discard;
    }
}

fn depth_alpha(input: VertexOutput) -> f32 {
    let base_uv = resolve_uv(input, material.uv_sources0.x, material.uv_scroll_masks0.x);
    let secondary_base_uv = resolve_uv(input, material.uv_sources2.x, material.uv_scroll_masks2.x);
    let normal_uv = resolve_uv(input, material.uv_sources0.y, material.uv_scroll_masks0.y);
    let mip_bias = resolve_texture_mip_bias();
    @if(shaft) let sampled_normal = vec4<f32>(0.5, 0.5, 1., 1.);
    @if(!shaft) let sampled_normal = textureSampleBias(normal_texture, linear_repeat, normal_uv, mip_bias);
    let color_table_blend = resolve_color_table_blend(input, sampled_normal);
    let sampled_base = sample_color_table_base(base_uv, mip_bias, color_table_blend);
    @if(housing) let sampled_secondary_base = textureSample(housing_crest, linear_repeat, secondary_base_uv);
    @if((bg && !housing) || shaft) let sampled_secondary_base = textureSample(
        secondary_base_texture,
        linear_repeat,
        secondary_base_uv,
    );
    @if(!bg && !shaft) let sampled_secondary_base = vec4<f32>(1.);
    let primary_alpha = select(1.0, sampled_base.a, material.params.x > 0.5);
    let secondary_weight = clamp(input.color.a, 0.0, 1.0)
        * material.secondary_map_params.x
        * material.secondary_map_params.w;
    let base_texture_alpha = mix(primary_alpha, sampled_secondary_base.a, secondary_weight);
    let opacity_vertex_alpha = select(
        input.color.a,
        1.0,
        material.secondary_map_params.w > 0.5,
    );
    return resolve_material_alpha(
        opacity_vertex_alpha,
        base_texture_alpha,
        sampled_normal.b,
        sampled_normal.a,
        false,
        false,
    );
}

// Only translucent hair uses screen-door coverage. Skin keeps equality.
fn clip_mask(alpha: f32, pixel: vec2<f32>) {
    if alpha < material.render.w &&
        (material.family_params.w <= 0.5 || alpha <= ordered_dither_threshold(pixel)) { discard; }
}

@if(full)
fn clip_depth(input: VertexOutput) {
    apply_actor_coverage(input);
    _ = dissolve_at(input);
    let flags = resolve_surface_pass_flags();
    if flags.is_crest_fallback { discard; }
    if flags.is_mask { clip_mask(depth_alpha(input), input.clip_position.xy); }
}

@if(full)
@fragment
fn fs_visibility_depth(input: VertexOutput) -> @builtin(frag_depth) f32 {
    clip_depth(input);
    return input.clip_position.z;
}

// Reuse the full depth inputs, including the bitangent for anisotropic
// ColorTable blending. Motion does not need family-specific lighting varyings.
struct MotionVertex {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv0: vec2<f32>,
    @location(2) bitangent: vec4<f32>,
    @location(3) color: vec4<f32>,
    @location(4) uv1_texcoord2: vec4<f32>,
    @location(5) uv23: vec4<f32>,
    @location(6) @interpolate(flat) modulation: vec4<f32>,
    @location(7) world_position: vec3<f32>,
    @location(8) model_position: vec4<f32>,
    @location(9) previous_position: vec3<f32>,
}
struct MotionTransform {
    stable: mat4x4<f32>,
    previous: mat4x4<f32>,
    wind: vec4<f32>,
    bg_wind: vec4<f32>,
    time: vec4<f32>,
    prev_wave_area: vec4<f32>,
    prev_wave_params: vec4<f32>,
}
@group(0) @binding(12) var<uniform> motion: MotionTransform;
@group(0) @binding(13) var<storage,read> prior: JointData;
@group(0) @binding(15) var prev_bg_wave_field: texture_2d<f32>;

@if(full)
@vertex
fn vs_motion(input: VertexInput) -> MotionVertex {
    let v = surface_vertex(input);
    var out = MotionVertex(v.clip_position,v.normal,v.uv0,v.bitangent,v.color,v.uv1_texcoord2,
        v.uv23,v.modulation,v.world_position,v.model_position,v.world_position);
    if motion.wind.w == 0. { return out; }
    let vertex = vec4<f32>(plate_position(input.position,input.normal,input.texcoord5),1.);
    var local = vertex;
    if prior.count > 0u {
        local = vec4<f32>(0.);
        let a = input.weights0;
        let b = input.weights1;
        let inv = 1. / max(a.x+a.y+a.z+a.w+b.x+b.y+b.z+b.w,0.000001);
        let weights = array(a,b);
        for (var i=0u; i<8u; i++) {
            let j = (input.joints[i/4u] >> ((i%4u)*8u)) & 255u;
            if j < prior.count {
                local += weights[i/4u][i%4u] * inv * (prior.matrices[j]*vertex);
            }
        }
    }
    var world = (prior.world * local).xyz;
    @if(bg) if input.color1.a >= 0. {
        world += prop_wave_with(
            prior.world,
            world,
            input.color1.r,
            prev_bg_wave_field,
            motion.prev_wave_area,
            motion.prev_wave_params.xy,
        );
    }
    world += wind_at(input,motion.wind.xyz,motion.bg_wind,prior.bg_environment,motion.time.x);
    out.previous_position = world;
    return out;
}

struct MotionOutput {
    @location(0) velocity: vec2<f32>,
    @location(1) expected: f32,
}

@if(full)
@fragment
fn fs_motion(v: MotionVertex) -> MotionOutput {
    var input: VertexOutput;
    input.clip_position = v.clip_position;
    input.normal = v.normal;
    input.uv0 = v.uv0;
    input.bitangent = v.bitangent;
    input.color = v.color;
    input.uv1_texcoord2 = v.uv1_texcoord2;
    input.uv23 = v.uv23;
    input.modulation = v.modulation;
    input.world_position = v.world_position;
    input.model_position = v.model_position;
    clip_depth(input);
    if motion.wind.w == 0. { return MotionOutput(vec2<f32>(0.),0.); }
    let now = motion.stable * vec4<f32>(input.world_position,1.);
    let old = motion.previous * vec4<f32>(v.previous_position,1.);
    if min(old.w,now.w) <= 0. { return MotionOutput(vec2<f32>(0.),0.); }
    let delta = (old.xy/old.w-now.xy/now.w)*vec2<f32>(0.5,-0.5);
    let velocity = select(delta,vec2<f32>(0.),abs(delta)<vec2<f32>(0.000001));
    return MotionOutput(clamp(velocity,vec2<f32>(-2.),vec2<f32>(2.)),min(old.w,65504.));
}

@if(full)
@fragment
fn fs_dither_depth(input: VertexOutput) -> FragmentOutput {
    apply_actor_coverage(input);
    _ = dissolve_at(input);
    let alpha = depth_alpha(input);
    if material.alpha_policy_params.z < 0.5 || alpha < game_dither_threshold(input.clip_position.xy) {
        discard;
    }

    var out: FragmentOutput;
    out.color = vec4<f32>(0.0);
    return out;
}

fn clip_final_alpha(alpha: f32, pass_flags: SurfacePassFlags) {
    if pass_flags.is_crest_fallback {
        discard;
    }
    // A clear pane can still reflect at grazing angles. Evaluate its optical alpha in Final.
    let subshader = u32(round(material.character_subshader.x));
    let alpha_floor = select(0.01, 0.001, subshader == 5u || subshader == 6u);
    @if(!shaft && !glass && !water) if material.alpha_composition_params.z < 0.5 && pass_flags.uses_alpha && alpha < alpha_floor {
        discard;
    }
}

// Scene and glare are the real HDR attachments. Only the last two layers
// are temporary, and their payloads are disjoint by the selected SPM row.
struct ScatterBuffers {
    @location(0) color: vec4<f32>,
    @location(1) glare_delta: vec4<f32>,
    @location(2) light_depth: vec4<f32>,
    @location(3) guide: vec4<f32>,
};

@if(organic || pbr)
fn write_scatter_guide(input: VertexOutput, extra: ExtraProperties, layers: SurfaceShadingResult,
                       transmission_mask: f32, split: ptr<function, ScatterBuffers>) -> f32 {
    @if(organic) let params = material.organic_type[2];
    @if(organic) let controls = material.organic_type[0];
    @if(organic) let row = params.z;
    @if(organic) let amount = camera.material_optics.x;
    @if(pbr) let offset = shader_type_index(extra.tile_a.z, extra.tile_b.z, extra.tile_blend);
    @if(pbr) let params = material.shader_types[offset + 2u];
    @if(pbr) let controls = material.shader_types[offset];
    @if(pbr) let row = f32(offset / 3u);
    @if(pbr) let amount = camera.wave_params.w;
    let depth = min(1. / max(input.clip_position.w, 1e-6), 65504.);
    if params.x > 0. {
        let q = saturate(1. - transmission_mask);
        // Positive q is a legal neighbor. The center requires q >= 0.1.
        if q > 0. {
            // G4.xyz is the geometric normal before perturbation. Project
            // the displaced point, including the perspective divide.
            let distance = 0.01 * params.x * (joint_data.camera_offset_scale.w + 0.05);
            let n = input.normal / max(length(input.normal), 1e-6);
            let tip = camera.view_proj * vec4<f32>(input.world_position - distance * n, 1.);
            if tip.w > 1e-5 {
                let uv = tip.xy / tip.w * vec2<f32>(0.5, -0.5) + 0.5;
                let shift = uv * camera.viewport.xy - input.clip_position.xy;
                let g2_alpha = saturate(input.modulation.a * (f32((joint_data.optics_flags.z >> 8u) & 255u) / 255.));
                // Store the tap limit as an exact half. A small positive q
                // permits neighbor reads only, even if q rounds up to 0.1.
                let steps = max(0.5, floor(q * 10.));
                (*split).light_depth = vec4<f32>(steps, g2_alpha, 0., depth);
                (*split).guide = vec4<f32>(clamp(shift, vec2<f32>(-65504.), vec2<f32>(65504.)), distance, -1. - row);
            }
        }
    } else if params.w > 0. && params.y > 0. && amount > 0. && controls.x != 1. {
        let rate = select(1., transmission_mask, controls.w > 0.);
        if rate > 0. {
            // The RGB glare delta is untouched. Its unused alpha carries the
            // per-pixel SSS blend weight (P60 * rate * amount) so fs_x and fs_y
            // can blend back at both passes (subsurfaceblur.0:355 / .2:351),
            // while guide.rgb carries unweighted albedo.
            (*split).light_depth = vec4<f32>(layers.light_diffuse * input.modulation.rgb, depth);
            let tag = 1. + (row + clamp(controls.y, 0., 6.) * 32.) / 1024.;
            (*split).guide = vec4<f32>(layers.surface_base, tag);
            return params.y * rate * amount;
        }
    }
    return layers.output.glare_delta.a;
}

@if(organic || pbr)
fn scatter_surface(input: VertexOutput, projected: vec4<f32>) -> ScatterBuffers {
    var split: ScatterBuffers;
    let lit = shade_layers(input, PASS_SOLID, projected, &split, true);
    split.color = lit.color;
    split.glare_delta = lit.glare_delta;
    return split;
}

@if(organic || pbr)
@fragment
fn fs_scatter(input: VertexOutput) -> ScatterBuffers {
    return scatter_surface(input, vec4<f32>(0., 0., 0., -1.));
}

@if(organic || pbr)
@fragment
fn fs_scatter_decal(input: VertexOutput, @builtin(sample_index) sample: u32) -> ScatterBuffers {
    return scatter_surface(input, textureLoad(projected_material, vec2<i32>(input.clip_position.xy), i32(sample)));
}

@if(full)
@fragment
fn fs_mirror(input: VertexOutput) -> @location(0) vec4<f32> {
    let shaded = shade_material(input, PASS_SOLID, vec4<f32>(0., 0., 0., -1.));
    if dot(camera.water_plane, vec4<f32>(input.world_position, 1.)) < 0. { discard; }
    return vec4<f32>(shaded.color.rgb, 1.);
}

@if(full)
@fragment
fn fs_mirror_alpha(input: VertexOutput) -> @location(0) vec4<f32> {
    let shaded = shade_material(input, PASS_BLEND, vec4<f32>(0., 0., 0., -1.));
    if dot(camera.water_plane, vec4<f32>(input.world_position, 1.)) < 0. { discard; }
    return shaded.color;
}

@if(full)
@fragment
fn fs_opaque(input: VertexOutput) -> FragmentOutput {
    return shade_material(input, PASS_SOLID, vec4<f32>(0., 0., 0., -1.));
}

@if(full)
@fragment
fn fs_main(input: VertexOutput) -> FragmentOutput {
    return shade_material(input, PASS_BLEND, vec4<f32>(0., 0., 0., -1.));
}

@if(full)
@fragment
fn fs_decal_material_seed(input: VertexOutput) -> FragmentOutput {
    return shade_material(input, PASS_DECAL_SEED, vec4<f32>(0., 0., 0., -1.));
}

@group(0) @binding(1) var projected_material: texture_storage_2d_array<rgba16float, read>;

@if(full)
@fragment
fn fs_decal_material_lighting(input: VertexOutput, @builtin(sample_index) sample: u32) -> FragmentOutput {
    let projected = textureLoad(projected_material, vec2<i32>(input.clip_position.xy), i32(sample));
    return shade_material(input, PASS_SOLID, projected);
}

@if(glass || water)
@fragment
fn fs_refract(input: VertexOutput) -> FragmentOutput {
    apply_actor_coverage(input);
    let dissolve_state = dissolve_at(input);
    let pass_flags = resolve_surface_pass_flags();
    let blend_normal_uv = resolve_uv(input, material.uv_sources0.y, material.uv_scroll_masks0.y);
    @if(shaft) let blend_normal = vec4<f32>(0.5, 0.5, 1., 1.);
    @if(!shaft) let blend_normal = textureSampleBias(
        normal_texture,
        linear_repeat,
        blend_normal_uv,
        resolve_texture_mip_bias(),
    );
    let color_table_blend = resolve_color_table_blend(input, blend_normal);
    let extra = resolve_extra_properties(input, color_table_blend);
    let tile_array = resolve_tile_array(input, extra);
    let samples = resolve_surface_samples(input, color_table_blend);
    let surface = resolve_surface_state(
        input,
        pass_flags,
        samples,
        tile_array,
        neutral_detail_array(),
        extra,
    );
    if pass_flags.is_crest_fallback {
        discard;
    }
    if pass_flags.is_mask { clip_mask(surface.alpha, input.clip_position.xy); }
    var shaded = resolve_surface_output(surface, input, dissolve_state, extra);
    let mod_rgb = input.modulation.rgb;
    shaded.pre_glass_rgb *= mod_rgb;
    shaded.direct_specular *= mod_rgb;
    shaded.emissive_layer *= mod_rgb;
    shaded.reflected *= mod_rgb;
    shaded.water_deep_lit *= mod_rgb;
    shaded.water_foam_lit *= mod_rgb;
    shaded.output.color = vec4<f32>(shaded.output.color.rgb * mod_rgb, shaded.output.color.a);
    shaded.output.glare_delta = vec4<f32>(shaded.output.glare_delta.rgb * mod_rgb, shaded.output.glare_delta.a);
    return apply_screen_refraction(shaded, input);
}

const PASS_SOLID = 0u;
const PASS_BLEND = 1u;
const PASS_DECAL_SEED = 2u;

fn shade_material(input: VertexOutput, pass_kind: u32, projected: vec4<f32>) -> FragmentOutput {
    var unused: ScatterBuffers;
    return shade_layers(input, pass_kind, projected, &unused, false);
}

fn shade_layers(input: VertexOutput, pass_kind: u32, projected: vec4<f32>,
                split: ptr<function, ScatterBuffers>, scatter: bool) -> FragmentOutput {
    let seed_decal = pass_kind == PASS_DECAL_SEED;
    apply_actor_coverage(input);
    let dissolve_state = dissolve_at(input);
    let pass_flags = resolve_surface_pass_flags();
    let blend_normal_uv = resolve_uv(input, material.uv_sources0.y, material.uv_scroll_masks0.y);
    @if(shaft) let blend_normal = vec4<f32>(0.5, 0.5, 1., 1.);
    @if(!shaft) let blend_normal = textureSampleBias(
        normal_texture,
        linear_repeat,
        blend_normal_uv,
        resolve_texture_mip_bias(),
    );
    let color_table_blend = resolve_color_table_blend(input, blend_normal);
    let extra = resolve_extra_properties(input, color_table_blend);
    let tile_array = resolve_tile_array(input, extra);
    let detail_array = resolve_detail_array(input);
    let samples = resolve_surface_samples(input, color_table_blend);
    var surface = resolve_surface_state(
        input,
        pass_flags,
        samples,
        tile_array,
        detail_array,
        extra,
    );
    if projected.a >= 0.0 {
        surface.base = projected.rgb * projected.rgb;
        // Bg packages copy their specular map blue channel to GBuffer1.z.
        if material.feature_params.w > 0.5 { surface.properties.x *= projected.a; }
    }
    // character.shpk PS181 writes A >= T to the opaque G-buffer.
    // PS144 composites 1/255 <= A < T with saturate(A / T).
    if material.alpha_composition_params.z > 0.5 {
        let threshold = material.render.w;
        if pass_kind == PASS_BLEND {
            if surface.alpha >= threshold || surface.alpha < 1.0 / 255.0 { discard; }
            surface.alpha /= threshold;
        } else {
            if surface.alpha < threshold { discard; }
            surface.alpha = 1.0;
        }
    }
    if pass_flags.is_mask { clip_mask(surface.alpha, input.clip_position.xy); }
    @if(debug_view) if !seed_decal && camera.options.w > 0.5 && camera.options.w < 29.5 {
        return debug_fragment_output(
            input,
            camera.options.w,
            surface.base,
            surface.normal,
            surface.mask,
            surface.properties,
            surface.material_specular,
            surface.emissive,
            surface.alpha,
            tile_array,
            detail_array,
            extra,
        );
    }
    clip_final_alpha(surface.alpha, pass_flags);
    if seed_decal {
        return FragmentOutput(vec4<f32>(sqrt(max(surface.base, vec3<f32>(0.0))), 1.0), vec4<f32>(0.0));
    }
    if pass_flags.is_lightshaft {
        var out: FragmentOutput;
        out.color = surface.lightshaft * vec4<f32>(input.modulation.rgb, 1.0);
        return out;
    }
    let layers = resolve_surface_output(surface, input, dissolve_state, extra);
    let lit = layers.output;
    var result = FragmentOutput(
        vec4<f32>(lit.color.rgb * input.modulation.rgb, lit.color.a),
        vec4<f32>(lit.glare_delta.rgb * input.modulation.rgb, lit.glare_delta.a),
    );
    @if(organic || pbr) if scatter {
        result.glare_delta.a = write_scatter_guide(input, extra, layers, surface.transmission_mask, split);
    }
    return result;
}

@if(shaft)
@fragment
fn fs_lightshaft(input: VertexOutput) -> FragmentOutput {
    apply_actor_coverage(input);
    let base_uv = resolve_uv(input, material.uv_sources0.x, material.uv_scroll_masks0.x);
    @if(full) let secondary_base_uv = input.uv1_texcoord2.xy;
    @if(!full) let secondary_base_uv = input.uv1;
    let primary = textureSample(base_color_texture, base_color_sampler, base_uv).rgb;
    let secondary = textureSample(secondary_base_texture, linear_repeat, secondary_base_uv).rgb;
    let lightshaft = resolve_lightshaft_color(primary, secondary, input.color);
    var out: FragmentOutput;
    out.color = lightshaft * vec4<f32>(input.modulation.rgb, 1.0);
    return out;
}

struct WeightedOutput {
    @location(0) accum: vec4<f32>,
    @location(1) opacity: f32,
    @location(2) glare: vec4<f32>,
};

@if(full)
@fragment
fn fs_oit(input: VertexOutput) -> WeightedOutput {
    let shaded = shade_material(input, PASS_BLEND, vec4<f32>(0., 0., 0., -1.));
    let a = saturate(shaded.color.a);
    // Bounded McGuire/Bavoil weight. Use linear distance to avoid compressing
    // the entire garment into the last few percent of perspective Z.
    let range = distance(camera.camera_position.xyz, input.world_position.xyz);
    let w = clamp(pow(a + 0.01, 3.) / (0.01 + pow(range * 0.25, 4.)), 0.001, 32.);
    return WeightedOutput(vec4<f32>(shaded.color.rgb, 1.) * (a * w), a,
        vec4<f32>(shaded.glare_delta.rgb * (a * w), 0.));
}
