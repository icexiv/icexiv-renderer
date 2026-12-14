import package::alpha::{game_dither_threshold, ordered_dither_threshold, resolve_material_alpha};
import package::arrays::{neutral_detail_array, resolve_detail_array, resolve_tile_array};
import package::world_environment::{weather_background, retail_background};
import package::visibility::visibility_words;
import package::bindings::{FragmentOutput, VertexInput, VertexOutput, base_color_sampler, base_color_texture, camera, emissive_texture, linear_repeat, mask_texture, material, normal_texture, secondary_base_texture};
import package::color_table::{sample_color_table_base};
import package::dissolve::dissolve_at;
import package::debug::{debug_fragment_output};
import package::refraction::apply_screen_refraction;
import package::shading::{resolve_lightshaft_color, resolve_surface_output};
import package::skinning::{joint_data, plate_position, skin_vertex, scene_normal};
import package::surface::{SurfacePassFlags, resolve_color_table_blend, resolve_extra_properties, resolve_surface_pass_flags, resolve_surface_samples, resolve_surface_state, resolve_texture_mip_bias, resolve_uv};

// Character VS48 uses COLOR1.r squared for the weight and COLOR1.g to the fifth
// power for the spatial frequency. Preview wind uses a smooth procedural noise phase.
fn vertex_wind(input: VertexInput) -> vec3<f32> {
    let wind = camera.instance_env_parameter.yzw;
    if material.bg_env_modes.y > 0.5 {
        if input.color1.a < 0. { return vec3<f32>(0.); }
        let instance = joint_data.bg_environment;
        let phase = camera.options.z * camera.bg_wind.w + instance.y + input.color1.g * 6.2831853;
        return instance.x * (wind * (input.color1.r * sin(phase))
            + camera.bg_wind.xyz * (0.05 * input.color1.b * instance.z));
    }
    let weight = input.color1.r * input.color1.r * material.movement_shaft.x;
    if input.color1.a < 0.0 || weight <= 0.0 || dot(wind, wind) <= 0.0 { return vec3<f32>(0.0); }
    let coord = input.position.xz * pow(abs(input.color1.g), 5.0) + vec2<f32>(0.5);
    let noise = 0.5 + 0.5 * sin(coord.x * 4.0) * cos(coord.y * 4.0);
    let phase = camera.options.z * 6.2831853 / (noise + 0.1);
    let wave = sin(phase) + 0.9 * sin(2.0 * phase + noise);
    let offset = wind * wave * weight;
    return offset * min(1.0, material.movement_shaft.y / max(length(offset), 0.00001));
}

fn wave_texel(base: u32, side: i32, coord: vec2<i32>) -> vec2<f32> {
    let p = clamp(coord, vec2<i32>(0), vec2<i32>(side - 1));
    let i = base + 7u + 2u * u32(p.y * side + p.x);
    return vec2<f32>(visibility_words[i], visibility_words[i + 1u]);
}

// bgprop VS14/18. The simulation supplies the time-varying RG vector;
// the vertex program samples mip 0 and bends about the instance origin.
fn prop_wave(position: vec3<f32>, weight: f32) -> vec3<f32> {
    let base = u32(camera.material_optics.z);
    if base == 0u || material.bg_env_modes.y < 1.5 || weight <= 0. { return vec3<f32>(0.); }
    let side = i32(visibility_words[base]);
    let center = vec2<f32>(visibility_words[base+1u], visibility_words[base+2u]);
    let world = joint_data.world;
    let sample_pos = mix(world[3].xz, position.xz, visibility_words[base+5u]);
    let uv = (sample_pos - center) * visibility_words[base+3u] * 0.5 + 0.5;
    let p = saturate(uv) * f32(side) - 0.5;
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let rg = mix(mix(wave_texel(base, side, i), wave_texel(base, side, i + vec2<i32>(1, 0)), f.x),
                 mix(wave_texel(base, side, i + vec2<i32>(0, 1)), wave_texel(base, side, i + 1), f.x), f.y);
    let magnitude = length(rg);
    let t = 1. - saturate(magnitude / visibility_words[base+4u]);
    let angle = (1. - t*t) * 1.04719758;
    let xz = sin(angle) * rg / (magnitude + 0.00001);
    let scale = length(vec3<f32>(world[0].y, world[1].y, world[2].y));
    return vec3<f32>(xz.x, cos(angle) - 1., xz.y) * (weight * scale * visibility_words[base+6u]);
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
    var shaft_alignment = 1.;
    let sun_ray = select(camera.light_dir.xyz, -camera.light_dir.xyz, camera.light_dir.y >= 0.);
    let ray = material.lightshaft_ray.xyz;
    let type1 = material.bg_env_modes.z > 0.5 && dot(ray, ray) > 1e-10;
    if type1 {
        position = vec4<f32>(position.xyz - input.color.r * ray, position.w);
    }
    position = joint_data.world * position;
    if type1 {
        let scaled_ray = (joint_data.world * vec4<f32>(ray, 0.)).xyz;
        position += vec4<f32>(sun_ray * length(scaled_ray) * input.color.r, 0.);
        let rotation = mat3x3<f32>(normalize(joint_data.world[0].xyz),
            normalize(joint_data.world[1].xyz), normalize(joint_data.world[2].xyz));
        shaft_alignment = saturate(dot(normalize(rotation * ray), sun_ray));
    }
    if input.color1.a >= 0. {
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
    out.normal = normalize(normal);
    out.uv0 = input.texcoord0.xy;
    out.bitangent = vec4<f32>(safe_world_bitangent, input.bitangent.w);
    out.color = select(input.color, vec4<f32>(input.color.rgb * input.color.rgb, input.color.a),
        material.multi_specular_vertex_mode.w != 0.0 && camera.options.w != 12.0);
    out.uv1_texcoord2 = vec4<f32>(input.texcoord0.zw, input.texcoord2);
    out.uv23 = input.texcoord1;
    out.flow0 = input.flow0;
    out.flow1 = input.flow1;
    let debug_flow = camera.options.w == 26. || camera.options.w == 27.;
    if material.character_subshader.x == 2. && !debug_flow {
        // Stockings VS2 carries a second packed bitangent for the skin UVs.
        var frame = input.flow0.xyz * 2. - 1.;
        if joint_data.count > 0u {
            frame = skin_vertex(vec4<f32>(input.position, 1.), input.normal, frame,
                input.joints, input.weights0, input.weights1).bitangent;
        }
        let world_frame = (joint_data.world * vec4<f32>(frame, 0.)).xyz;
        out.flow0 = vec4<f32>(world_frame / max(length(world_frame), 1e-6), input.flow0.w * 2. - 1.);
        out.flow1 = vec4<f32>(input.color.rgb * input.color.rgb, input.color.a);
    }
    if material.crystal_params.y > 0.5 && !debug_flow {
        out.flow0 = joint_data.crystal_emission;
        out.flow1.x = joint_data.crystal_gain.x;
    }
    if material.skin_optics.x > 0.5 && !debug_flow {
        let paint = joint_data.face_paint_uv;
        let u = input.texcoord0.z * material.character_decal_uv.x + material.character_decal_uv.y;
        out.flow1.z = u * paint.x + paint.z;
        out.flow1.w = input.texcoord0.w * paint.y + paint.w;
        let side = saturate(vec2<f32>(-input.bitangent.w, input.bitangent.w));
        let rates = joint_data.wrinkle_weights;
        out.flow0 = vec4<f32>(dot(rates[0].xy, side), dot(rates[0].zw, side), dot(rates[1].xy, side), dot(rates[1].zw, side));
        out.flow1.x = dot(rates[2].xy, side);
        out.flow1.y = dot(rates[2].zw, side);
    }
    if material.feature_params.y > 0.5 {
        // Unbounded standalone water uses one authored attenuation length.
        let column = input.flow1.w * length(joint_data.world[1].xyz);
        out.flow1.w = select(column, 1.0 / max(material.water_optics.y, 0.001), input.flow1.w < 0.0);
    }
    out.normal1 = normalize(scene_normal(input.normal1));
    out.bitangent1 = vec4<f32>((joint_data.world * vec4<f32>(input.bitangent1.xyz,0.0)).xyz,input.bitangent1.w);
    out.color1 = vec4<f32>(input.color1.rgb, abs(input.color1.a));
    out.modulation = joint_data.modulation;
    if material.movement_shaft.w >= 0.0 {
        let rotation = mat3x3<f32>(normalize(joint_data.world[0].xyz),
            normalize(joint_data.world[1].xyz), normalize(joint_data.world[2].xyz));
        let axis_u = rotation * material.lightshaft_tex_u.xyz;
        let axis_v = rotation * material.lightshaft_tex_v.xyz;
        let coordinate = vec2<f32>(dot(axis_u, position.xyz), dot(axis_v, position.xyz));
        out.uv1_texcoord2 = vec4<f32>(coordinate + round(material.lightshaft_tex_anim.xy) * camera.options.z / 2048.0, out.uv1_texcoord2.zw);
        var face_normal = normalize(normal);
        if type1 {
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
    out.world_position = position.xyz;
    out.model_position = input.position;
    return out;
}

fn apply_actor_coverage(input: VertexOutput) {
    if input.modulation.a < 1.0 && input.modulation.a <= ordered_dither_threshold(input.clip_position.xy) { discard; }
}

@fragment
fn fs_point_shadow(input: VertexOutput) -> @location(0) f32 {
    // A bilinear comparison can read up to one shadow texel away on both axes.
    // Account for depth variation across that footprint on sloped casters.
    let z = input.clip_position.z;
    let stored = min(1., z + fwidth(z) + 0.000001);
    apply_actor_coverage(input);
    if material.skin_optics.x > 0.5 && resolve_surface_pass_flags().is_mask {
        clip_skin_shadow(input);
    }
    return stored;
}

@vertex
fn vs_main(input: VertexInput) -> VertexOutput {
    return surface_vertex(input);
}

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
    let sampled_normal = textureSampleBias(normal_texture, linear_repeat, normal_uv, mip_bias);
    let color_table_blend = resolve_color_table_blend(input, sampled_normal);
    let sampled_base = sample_color_table_base(base_uv, mip_bias, color_table_blend);
    let sampled_secondary_base = textureSample(
        secondary_base_texture,
        linear_repeat,
        secondary_base_uv,
    );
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

// skin PS34 uses the shadow threshold and vertex alpha, unlike PS44.
fn clip_skin_shadow(input: VertexOutput) {
    let uv = resolve_uv(input, material.uv_sources0.x, material.uv_scroll_masks0.x);
    let alpha = textureSampleBias(base_color_texture, base_color_sampler, uv, resolve_texture_mip_bias()).a;
    if alpha * input.color.a < material.alpha_params.z { discard; }
}

// Only translucent hair uses screen-door coverage. Skin keeps equality.
fn clip_mask(alpha: f32, pixel: vec2<f32>) {
    if alpha < material.render.w &&
        (material.family_params.w <= 0.5 || alpha <= ordered_dither_threshold(pixel)) { discard; }
}

@fragment
fn fs_visibility_depth(input: VertexOutput) -> @location(0) f32 {
    apply_actor_coverage(input);
    _ = dissolve_at(input);
    if resolve_surface_pass_flags().is_crest_fallback { discard; }
    if material.render.z > 0.5 && material.render.z < 1.5 {
        if camera.occlusion_params.w > 0.5 && material.skin_optics.x > 0.5 {
            clip_skin_shadow(input);
            return input.clip_position.z;
        }
        clip_mask(depth_alpha(input), input.clip_position.xy);
    }
    return input.clip_position.z;
}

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
    if pass_flags.uses_alpha && alpha < alpha_floor && material.movement_shaft.w < 0.0 && material.glass_optics.z < 0.5 && material.feature_params.y < 0.5 {
        discard;
    }
}

// The guide is only scheduled for opaque/cutout skin in Final mode.
// Use the same opacity samples as the depth pass, including hair dither.
fn discard_surface_if_clipped(input: VertexOutput) {
    apply_actor_coverage(input);
    _ = dissolve_at(input);
    let flags = resolve_surface_pass_flags();
    let alpha = depth_alpha(input);
    if flags.is_mask { clip_mask(alpha, input.clip_position.xy); }
    clip_final_alpha(alpha, flags);
}

@fragment
fn fs_skin_guide(input: VertexOutput) -> @location(0) vec4<f32> {
    discard_surface_if_clipped(input);
    // Row lengths remove the view rotation from the perspective projection.
    let rows = transpose(camera.view_proj);
    return vec4<f32>(1., length(rows[0].xyz), length(rows[1].xyz), 1. / input.clip_position.w);
}

@fragment
fn fs_mirror(input: VertexOutput) -> @location(0) vec4<f32> {
    let shaded = shade_material(input, false, vec4<f32>(0., 0., 0., -1.));
    if dot(camera.water_plane, vec4<f32>(input.world_position, 1.)) < 0. { discard; }
    return vec4<f32>(shaded.color.rgb, 1.);
}

@fragment
fn fs_mirror_alpha(input: VertexOutput) -> @location(0) vec4<f32> {
    let shaded = shade_material(input, false, vec4<f32>(0., 0., 0., -1.));
    if dot(camera.water_plane, vec4<f32>(input.world_position, 1.)) < 0. { discard; }
    return shaded.color;
}

@fragment
fn fs_main(input: VertexOutput) -> FragmentOutput {
    return shade_material(input, false, vec4<f32>(0., 0., 0., -1.));
}

@fragment
fn fs_decal_material_seed(input: VertexOutput) -> FragmentOutput {
    return shade_material(input, true, vec4<f32>(0., 0., 0., -1.));
}

@group(0) @binding(1) var projected_material: texture_storage_2d_array<rgba16float, read>;

@fragment
fn fs_decal_material_lighting(input: VertexOutput, @builtin(sample_index) sample: u32) -> FragmentOutput {
    let projected = textureLoad(projected_material, vec2<i32>(input.clip_position.xy), i32(sample));
    return shade_material(input, false, projected);
}

@fragment
fn fs_refract(input: VertexOutput) -> FragmentOutput {
    apply_actor_coverage(input);
    let dissolve_state = dissolve_at(input);
    let pass_flags = resolve_surface_pass_flags();
    let blend_normal_uv = resolve_uv(input, material.uv_sources0.y, material.uv_scroll_masks0.y);
    let blend_normal = textureSampleBias(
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
    if pass_flags.uses_alpha && surface.alpha < 0.01 && material.movement_shaft.w < 0.0 && material.glass_optics.z < 0.5 && material.feature_params.y < 0.5 {
        discard;
    }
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

fn shade_material(input: VertexOutput, seed_decal: bool, projected: vec4<f32>) -> FragmentOutput {
    apply_actor_coverage(input);
    let dissolve_state = dissolve_at(input);
    let pass_flags = resolve_surface_pass_flags();
    let blend_normal_uv = resolve_uv(input, material.uv_sources0.y, material.uv_scroll_masks0.y);
    let blend_normal = textureSampleBias(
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
    if pass_flags.is_mask { clip_mask(surface.alpha, input.clip_position.xy); }
    if !seed_decal && camera.options.w > 0.5 {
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
    let lit = resolve_surface_output(surface, input, dissolve_state, extra).output;
    return FragmentOutput(
        vec4<f32>(lit.color.rgb * input.modulation.rgb, lit.color.a),
        vec4<f32>(lit.glare_delta.rgb * input.modulation.rgb, lit.glare_delta.a),
    );
}

@fragment
fn fs_lightshaft(input: VertexOutput) -> FragmentOutput {
    apply_actor_coverage(input);
    let base_uv = resolve_uv(input, material.uv_sources0.x, material.uv_scroll_masks0.x);
    let secondary_base_uv = select(resolve_uv(input, material.uv_sources2.x, material.uv_scroll_masks2.x), input.uv1_texcoord2.xy, material.movement_shaft.w >= 0.0);
    let primary = textureSample(base_color_texture, base_color_sampler, base_uv).rgb;
    let secondary = textureSample(secondary_base_texture, linear_repeat, secondary_base_uv).rgb;
    let lightshaft = resolve_lightshaft_color(primary, secondary, input.color);
    let is_mask = material.render.z > 0.5 && material.render.z < 1.5;
    if material.movement_shaft.w < 0.0 && (lightshaft.a < 0.01 || (is_mask && lightshaft.a < material.render.w)) {
        discard;
    }

    var out: FragmentOutput;
    out.color = lightshaft * vec4<f32>(input.modulation.rgb, 1.0);
    return out;
}

@vertex
fn vs_weather_sky(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let positions = array<vec2<f32>, 3>(vec2<f32>(-1., -1.), vec2<f32>(3., -1.), vec2<f32>(-1., 3.));
    return vec4<f32>(positions[index], 1., 1.);
}
fn sky_ray(pos: vec4<f32>) -> vec3<f32> {
    let ndc = pos.xy / camera.viewport.xy * vec2<f32>(2., -2.) + vec2<f32>(-1., 1.);
    let far = camera.inverse_view_proj * vec4<f32>(ndc, 1., 1.);
    return normalize(far.xyz - camera.camera_position.xyz * far.w);
}

@fragment
fn fs_weather_sky(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(weather_background(camera, sky_ray(pos)), 1.);
}

@fragment
fn fs_retail_sky(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(retail_background(camera, sky_ray(pos), base_color_texture, normal_texture, mask_texture, emissive_texture, linear_repeat), 1.);
}

struct WeightedOutput {
    @location(0) accum: vec4<f32>,
    @location(1) opacity: f32,
    @location(2) glare: vec4<f32>,
};

@fragment
fn fs_oit(input: VertexOutput) -> WeightedOutput {
    let shaded = shade_material(input, false, vec4<f32>(0., 0., 0., -1.));
    let a = saturate(shaded.color.a);
    // Bounded McGuire/Bavoil weight. Use linear distance to avoid compressing
    // the entire garment into the last few percent of perspective Z.
    let range = distance(camera.camera_position.xyz, input.world_position.xyz);
    let w = clamp(pow(a + 0.01, 3.) / (0.01 + pow(range * 0.25, 4.)), 0.001, 32.);
    return WeightedOutput(vec4<f32>(shaded.color.rgb, 1.) * (a * w), a,
        vec4<f32>(shaded.glare_delta.rgb * (a * w), 0.));
}
