import package::visibility::{directional_visibility, screen_visibility};
import package::camera::{directional_effects, local_attenuation};
import package::point_shadow::local_visibility;
import package::reflection::probe_radiance;
// Model shader module, part of the `package` WESL package
// Compiled for each selected material profile by build.rs.
import package::dissolve::dissolve_color;
import package::aura::resolve_aura_surface_color;
import package::bindings::{FragmentOutput, VertexOutput, camera, face_decal_texture, linear_clamp, material, toon_ramp, sphere_array, iris_reflection};
import package::world_environment::{weather_fog, weather_sh, weather_sky};
import package::skinning::joint_data;
import package::lighting::{ggx_dg, coverage_visibility, race_ambient_gain, wet_roughness, wet_reflectance, marschner, backscatter, PREVIEW_AMBIENT_SCALE, PREVIEW_DIRECT_DIFFUSE_SCALE, PREVIEW_DIRECT_SPECULAR_SCALE, PREVIEW_KEY_COLOR, PREVIEW_LEGACY_KEY, PREVIEW_LEGACY_FILL, environment_fresnel_weight, legacy_directional_gloss, legacy_reflection_lobe, fresnel_schlick, ggx_distribution, ggx_geometry_schlick, hemisphere_irradiance, legacy_camera_reflection_lobe, resolve_anisotropy_frame, studio_environment};
import package::surface::{shader_type_index, ExtraProperties, SurfaceSamples, SurfaceState, resolve_specular_mask_factor};

// characterinc PS3 samples the centre of the authored ramp row at LOD 0.
@if(!toon) fn sample_toon_ramp(x: f32, row: f32) -> vec3<f32> { return vec3<f32>(0.); }
@if(toon) fn sample_toon_ramp(x: f32, row: f32) -> vec3<f32> {
    let size = vec2<i32>(textureDimensions(toon_ramp));
    let y = clamp(i32(row), 0, size.y - 1);
    let u = clamp(x * f32(size.x) - 0.5, 0., f32(size.x - 1));
    let a = textureLoad(toon_ramp, vec2<i32>(i32(u), y), 0).rgb;
    let b = textureLoad(toon_ramp, vec2<i32>(min(i32(u)+1, size.x-1), y), 0).rgb;
    return mix(a, b, fract(u));
}

fn resolve_character_family_base(
    input: VertexOutput,
    base: vec3<f32>,
    samples: SurfaceSamples,
    ring_emission: ptr<function, vec3<f32>>,
) -> vec3<f32> {
    // Character customization colors are supplied per material.
    var color = base;
    let subshader = u32(round(material.character_subshader.x));
    // skin family（Face/Body/BodyJJM 同路径）：diffuse × SkinColor。
    // characterstockings.shpk 在 surface.wesl 中以双层透肤公式消费 character_skin，
    // 不能在这里直接相乘。
    @if(organic) {
        if material.character_skin.a > 0.5 && subshader != 2u {
            let skin_mask = select(1., samples.normal.b, material.params.z > 0.5);
            color *= mix(vec3<f32>(1.), material.character_skin.rgb, skin_mask);
            // Face PS191 uses normal B for the skin tint and A for lipstick.
            if material.character_lip.a > 0.0 && material.params.z > 0.5 {
                let lip_weight = clamp(material.character_lip.a * samples.normal.a, 0.0, 1.0);
                color = mix(color, material.character_lip.rgb, lip_weight);
            }
            // Skin PS14 takes the transformed second UV pair.
            @if(paint) if material.character_decal.a > 0.0 && material.character_decal_uv.w > 0.5 {
                let decal_uv = input.face_paint_uv;
                let decal_sample = textureSample(face_decal_texture, linear_clamp, decal_uv);
                let rgba = material.skin_optics.w > 0.5;
                let tint = select(material.character_decal.rgb, decal_sample.rgb * material.character_decal.rgb, rgba);
                let mask = select(decal_sample.r, decal_sample.a, rgba);
                color = mix(color, tint, saturate(mask * material.character_decal.a));
            }
        }
        // hair.1:67-81. Normal B uses TEXCOORD.zw independently of mask G.
        if material.character_main.a > 0.5 {
            let h = saturate((samples.normal.b - 0.015) / 0.985) * material.character_mesh.a;
            let tint = mix(material.character_main.rgb, material.character_mesh.rgb, h);
            let diffuse = samples.mask_alpha * material.shader_diffuse_color.rgb;
            color = tint * diffuse * diffuse;
            if material.multi_specular_vertex_mode.w == 0. { color *= input.color.rgb; }
        }
        // iris family（iris.shpk PS6 / PS3 DXBC）：单眼材质双眼共享，顶点色
        // G>0.5 选右眼色；diffuse × mix(眼白 g_WhiteEyeColor, 虹膜色, mask.B)。
        // 角膜环：d = |uv0 - (0.5,0.5)|，中心-半宽软边衰减（敖龙 band^4，材质覆写
        // band^2），同时写入 albedo 混合与 emissive（emissive=0 时仅混暗边不发光）。
        let is_right = input.color.g > 0.5;
        if material.character_left_iris.a > 0.5 {
            var iris_color = select(
                material.character_left_iris.rgb,
                material.character_right_iris.rgb,
                is_right,
            );
            iris_color = mix(
                iris_color,
                material.character_option.rgb,
                clamp(samples.mask.r, 0.0, 1.0) * saturate(material.iris_white_eye.a),
            );
            let skin_luma = dot(material.character_skin.rgb, vec3<f32>(0.29891, 0.58661, 0.11448));
            let skin_blend = mix(material.character_params.z, material.character_params.w, skin_luma);
            let white_eye = material.iris_white_eye.rgb
                * mix(vec3<f32>(1.0), material.character_skin.rgb, skin_blend);
            let eye_tint = mix(
                white_eye,
                iris_color,
                clamp(samples.mask.b, 0.0, 1.0),
            );
            color = color * eye_tint;
        }
        if material.iris_ring_color.a > 0.5 {
            let d = length(input.uv0 - vec2<f32>(0.5, 0.5));
            let radius = material.iris_ring_a.yz;
            let fade = material.iris_ring_b.xy;
            let mid = 0.5 * (radius.x + radius.y);
            let half_w = 0.5 * (radius.y - radius.x);
            let sd = d - mid;
            let t_in = clamp((sd + half_w + fade.x) / (fade.x + 1e-6), 0.0, 1.0);
            let t_out = clamp((-sd + half_w + fade.y) / (fade.y + 1e-6), 0.0, 1.0);
            let band = select(t_out, t_in, sd < 0.0);
            let band2 = band * band;
            let has_override = material.iris_ring_b.w > 0.5;
            let limbal = select(material.iris_ring_a.w, material.iris_ring_b.z, is_right);
            let ring_enable = max(limbal, select(0.0, 1.0, has_override));
            let ring_weight = band2 * select(band2, 1.0, has_override) * ring_enable;
            color = mix(color, material.iris_ring_color.rgb, ring_weight);
            *ring_emission += material.iris_ring_color.rgb
                * (ring_weight * max(material.iris_ring_a.x, 0.0));
        }
    }
    // 非 charactertattoo 子着色器路径保留 OptionColor 回退（charactertattoo.shpk
    // 已在 surface.wesl 中按 DXBC VS0/PS0/PS1 做 normal.b + DecalColorMode 混合）。
    if material.character_option.a > 0.5 && subshader != 5u {
        color = material.character_option.rgb;
    }
    return color;
}

fn sample_sphere(uv: vec2<f32>, layer: f32) -> vec3<f32> {
    let index = i32(clamp(round(layer), 0., material.cloth_params.x - 1.));
    @if(table) return textureSample(sphere_array, linear_clamp, uv, index).rgb;
    @if(iris) return textureSampleLevel(iris_reflection, linear_clamp, uv, index, 0.).rgb;
    @if(!table && !iris) return vec3<f32>(1.);
}

struct ClothLighting {
    sheen: vec3<f32>,
    added: vec3<f32>,
    tint: vec3<f32>,
};

fn character_cloth_lighting(base: vec3<f32>, normal: vec3<f32>, normal_view: f32, extra: ExtraProperties, input_vertex_blue: f32) -> ClothLighting {
    var added = vec3<f32>(0.0);
    var cloth = vec3<f32>(0.0);
    var sphere_tint = vec3<f32>(1.0);
    @if(table) if material.cloth_params.y > 0.5 {
        let sheen = select(vec3<f32>(material.toon_sheen_params.zw, material.sheen_sphere_params.x),
            extra.sheen.rgb, extra.flags.y > 0.5);
        let tint = base / (dot(base, vec3<f32>(0.29891, 0.58661, 0.11448)) + 0.001);
        let vertex_sheen = select(1.0, input_vertex_blue, material.multi_specular_vertex_mode.w > 0.5);
        cloth = vertex_sheen * sheen.x * mix(vec3<f32>(1.0), tint, sheen.y)
            * pow(1.0 - normal_view, max(sheen.z, 0.01));
        let subshader = u32(round(material.character_subshader.x));
        let sphere = extra.sphere.rg * vec2<f32>(255.0, 1.0);
        // Both weights vanish at zero mask. Keep the implicit mip derivatives uniform.
        if material.cloth_params.x > 0.0 && subshader != 2u && subshader != 3u {
            let view_normal = vec2<f32>(dot(normal, camera.view_right.xyz), -dot(normal, camera.view_up.xyz));
            let sample_rgb = sample_sphere(view_normal * 0.5 + 0.5, sphere.x);
            let map = select(sample_rgb * sample_rgb, vec3<f32>(1.0), sphere.x < 0.0);
            added += 0.8 * max(sphere.y, 0.0) * map;
            sphere_tint = mix(vec3<f32>(1.0), map, max(-sphere.y, 0.0));
        }
    }
    return ClothLighting(cloth, added, sphere_tint);
}

struct SurfaceShadingResult {
    light_diffuse: vec3<f32>,
    output: FragmentOutput,
    pre_glass_rgb: vec3<f32>,
    direct_specular: vec3<f32>,
    emissive_layer: vec3<f32>,
    reflected: vec3<f32>,
    normal: vec3<f32>,
    view: vec3<f32>,
    normal_view: f32,
    surface_base: vec3<f32>,
    surface_alpha: f32,
    water_deep_lit: vec3<f32>,
    water_foam_lit: vec3<f32>,
    water_foam: f32,
    water_surface_alpha: f32,
    world_active: bool,
};

fn resolve_surface_output(
    dry: SurfaceState,
    input: VertexOutput,
    dissolve_state: vec2<f32>,
    extra: ExtraProperties,
) -> SurfaceShadingResult {
    var surface = dry;
    let subshader = u32(round(material.character_subshader.x));
    if subshader == 6u {
        // characterocclusion.shpk: multiplicative albedo/AO darkening pass.
        // Glare delta uses the same Multiply blend state, so 1.0 is identity.
        let occ_out = FragmentOutput(
            vec4<f32>(surface.occlusion_mult, 1.0),
            vec4<f32>(1.0),
        );
        return SurfaceShadingResult(
            vec3<f32>(0.), occ_out,
            surface.occlusion_mult,
            vec3<f32>(0.0),
            vec3<f32>(0.0),
            vec3<f32>(0.0),
            vec3<f32>(0.0, 1.0, 0.0),
            vec3<f32>(0.0, 0.0, 1.0),
            1.0,
            surface.base,
            surface.alpha,
            vec3<f32>(0.0),
            vec3<f32>(0.0),
            0.0,
            1.0,
            false,
        );
    }
    let normal = normalize(surface.normal);
    let light = normalize(camera.light_dir.xyz);
    let view = resolve_view_direction(input.world_position);
    let half_dir = (light + view) / max(length(light + view), 1e-6);
    let normal_light = max(dot(normal, light), 0.0);
    let normal_view = saturate(abs(dot(normal, view)));
    let view_half = max(dot(view, half_dir), 0.0);
    let skin = material.skin_optics.x > 0.5;
    let is_skin_or_tattoo = skin || subshader == 5u;
    let modern = material.family_params.y > 0.5 && material.family_params.x < 0.5;
    // Three packed vectors per type: P0/4/12/28, P32/36/40/44, P48/(52 or 60)/56/8.
    var controls = vec4<f32>(0.);
    var shifts = vec4<f32>(0.);
    var fur = vec4<f32>(0.);
    var strand = normal;
    @if(pbr) if modern {
        let id = shader_type_index(extra.tile_a.z, extra.tile_b.z, extra.tile_blend);
        controls = material.shader_types[id];
        shifts = material.shader_types[id+1u];
        fur = material.shader_types[id+2u];
    }
    @if(organic) {
        controls = material.organic_type[0];
        shifts = material.organic_type[1];
        fur = material.organic_type[2];
        let projected = cross(cross(normal, input.strand),normal);
        let len2 = dot(projected,projected);
        if len2 > 1e-8 { strand = projected * inverseSqrt(len2); }
    }
    let hair = controls.x == 1.;
    let transmission = controls.z > 0. || fur.x > 0.;
    let m = select(1., saturate(surface.transmission_mask), transmission);
    let absorption = controls.z*(1.-m);
    let status = joint_data.optics_flags.z >> 24u;
    let amount = f32((joint_data.optics_flags.z >> 16u) & 255u)/255.;
    var metallic_surface = modern || material.family_params.x > 0.5
        || hair || skin || material.cloth_params.z > 0.5
        || subshader == 1u || subshader == 2u || subshader == 3u || subshader == 4u;
    @if(glass) { metallic_surface = true; }
    @if(crystal) { metallic_surface = true; }
    let metallic_preview = status == 5u && metallic_surface;
    var metalness = select(clamp(surface.properties.x, 0.0, 1.0), 0., transmission || controls.w > 0.);
    if metallic_preview { metalness = mix(metalness,1.,amount); }
    let specular_strength = max(surface.properties.w, 0.0);
    // Modern Roughness is independent from GlossStrength. Installed Legacy
    // DXBC writes exp2(-GlossStrength / 15) into the same MRT component for
    // its material-parameter path. Keep the transform here, after the float
    // ramp has incorporated staining, and retain raw GlossStrength in Z for
    // debug and the still-unsupported pass-specific consumers.
    var legacy_gloss_roughness = exp2(-max(surface.properties.z, 0.0) / 15.0);
    if status == 2u || status == 3u || metallic_preview {
        let goal = select(0.12,0.94,status == 3u);
        legacy_gloss_roughness = mix(legacy_gloss_roughness,goal,amount);
        surface.properties.y = mix(surface.properties.y,goal,amount);
    }
    let roughness_source = select(
        surface.properties.y,
        legacy_gloss_roughness,
        material.properties.x > 0.5 && material.family_params.x > 0.5,
    );
    let dry_roughness = clamp(roughness_source, 0.06, 1.0);
    let uses_legacy_colortable = material.properties.x > 0.5
        && material.family_params.x > 0.5;
    let half_type = controls.x == 3.;
    let iris = material.cloth_params.z > 0.5;
    let dual = fur.w > 0. && !hair && controls.x != 2.;
    let typed = modern || hair || is_skin_or_tattoo || half_type;
    let wet = input.model_position.w * select(1., 0.4, skin);
    let b = saturate((wet - 0.2) * 1.25);
    var roughness = dry_roughness;
    var direct_roughness = dry_roughness;
    let gloss = max(surface.properties.z, 0.);
    if wet > 0. {
        let a = min(wet / 0.35, 1.);
        if uses_legacy_colortable {
            let k = 0.7 * 8. / (gloss + 9.);
            surface.base = mix(surface.base, surface.base * surface.base, k * a);
            roughness = 8. / (mix(gloss, 10., wet * wet) + 9.);
        } else if typed {
            // Directional and point lighting see G1.b before transmission clears metal.
            let raw_b = select(saturate(surface.properties.x), saturate(surface.transmission_mask),
                transmission || controls.w > 0. || hair || skin || iris);
            direct_roughness = wet_roughness(dry_roughness, raw_b, b);
            roughness = wet_roughness(dry_roughness, metalness, b);
            if !iris {
                let k = select(select(0.7 * dry_roughness, 0.35, hair), 0.1, skin);
                surface.base = mix(surface.base, surface.base * surface.base, k * a);
            }
        } else {
            direct_roughness = mix(dry_roughness, 0.2, b);
        }
    }
    let legacy_specular_mode = material.properties.w;
    let uses_colortable_specular_mask = material.properties.x > 0.5
        && legacy_specular_mode < 0.5;
    let colortable_specular_mask = select(
        1.0,
        clamp(surface.mask.r, 0.0, 1.0),
        uses_colortable_specular_mask,
    ) * surface.tile_specular_scale;
    let specular_weight = specular_strength * colortable_specular_mask;
    // characterlegacy Final PS139/160: the Compatibility Default sampler
    // carries RGB specular in the mask slot. Square after filtering, then
    // multiply the ColorTable tint. Mask mode has a separate scalar path.
    var preview_f0_specular_weight = vec3<f32>(0.08 * specular_weight);
    if uses_legacy_colortable {
        if uses_colortable_specular_mask {
            preview_f0_specular_weight = vec3<f32>(colortable_specular_mask);
        } else if legacy_specular_mode < 1.5 && material.params.w > 0.5 {
            preview_f0_specular_weight = surface.mask * surface.mask * surface.tile_specular_scale;
        } else {
            preview_f0_specular_weight = vec3<f32>(0.08 * surface.tile_specular_scale);
        }
    }
    let dielectric_f0 = clamp(
        surface.material_specular * preview_f0_specular_weight,
        vec3<f32>(0.0),
        vec3<f32>(1.0),
    );
    let f0 = mix(select(dielectric_f0, vec3<f32>(0.04), typed), clamp(dry.base, vec3<f32>(0.0), vec3<f32>(1.0)), metalness);
    let fresnel = fresnel_schlick(view_half, f0);
    let anisotropy_frame = resolve_anisotropy_frame(input, normal);
    // HALF replaces only the directional specular incident vector. Evaluate
    // both lobes and Fresnel *after* the substitution. Diffuse still uses L.
    let spec_light = select(light, half_dir, half_type);
    let spec_nl = saturate(dot(normal, spec_light));
    let spec_half = (view + spec_light) / max(length(view + spec_light), 1e-6);
    let dg = ggx_dg(normal, spec_half, normal_view, spec_nl, direct_roughness, dual,
        surface.anisotropy, anisotropy_frame);
    let specular_brdf = dg * fresnel_schlick(dot(view, spec_half), f0)
        / (4.0 * normal_view * spec_nl + 1e-8);
    let diffuse_weight = (vec3<f32>(1.0) - fresnel) * (1.0 - metalness);
    let specular_mask = clamp(resolve_specular_mask_factor(surface.mask.r), 0.0, 1.35);
    let y601 = vec3<f32>(0.29891,0.58661,0.11448);
    let mask_squared = surface.mask.r * surface.mask.r;
    var dry_strength = specular_mask;
    if modern {
        dry_strength = mix(dot(surface.material_specular,y601)*mask_squared*surface.tile_specular_scale,1.,metalness);
    }
    if is_skin_or_tattoo { dry_strength = specular_strength; }
    if hair { dry_strength = mask_squared*(1.+2.*dot(dry.base,y601)); }
    // Preserve the dry preview normalization. Apply the increase in the
    // composite coefficient to both specular lights and the environment.
    var strength = vec3<f32>(dry_strength);
    if b > 0. && !hair && (modern || skin || uses_legacy_colortable) {
        var s = strength;
        if modern { s = mix(surface.material_specular * mask_squared * surface.tile_specular_scale, vec3<f32>(1.), metalness); }
        if uses_legacy_colortable { s = vec3<f32>(specular_weight); }
        strength += wet_reflectance(s, metalness, b, uses_legacy_colortable) - s;
    }
    let transmission_rgb = controls.z * backscatter(controls.y,m);
    let diffuse_term = vec3<f32>(normal_light) + transmission_rgb*saturate(0.3-dot(normal,light));
    let world_active = camera.weather_key.w > 0.;
    let key_color = select(PREVIEW_KEY_COLOR, camera.weather_key.rgb, world_active);
    let key_irradiance = (diffuse_term * PREVIEW_DIRECT_DIFFUSE_SCALE / 3.14159265) * key_color;
    let direct_diffuse = diffuse_weight * surface.base * key_irradiance;
    let ggx_direct_specular = specular_brdf
        * spec_nl
        * PREVIEW_DIRECT_SPECULAR_SCALE
        * key_color
        * surface.bg_specular_weight
        * strength;
    // directionallighting.1:133-153 uses the encoded gloss for the direct lobe.
    let legacy_direct_lobe = legacy_reflection_lobe(
        normal, view, light, legacy_directional_gloss(legacy_gloss_roughness, wet),
    );
    let legacy_direct_specular = f0 * legacy_direct_lobe * PREVIEW_LEGACY_KEY * key_color * strength;
    var direct_specular = select(
        ggx_direct_specular,
        legacy_direct_specular,
        uses_legacy_colortable,
    );

    if hair {
        let lobes = marschner(strand,view,light,direct_roughness,dry.base,absorption,shifts,fur.yz);
        direct_specular = min(vec3<f32>(100.),3.14159265*normal_light*lobes)
            * PREVIEW_LEGACY_KEY * key_color * strength;
    }

    var local_diffuse = vec3<f32>(0.);
    var point_specular = vec3<f32>(0.);
    for (var i=0u; i<camera.local_counts.x; i++) {
        let lamp = camera.local_lights[i];
        let delta = lamp.position.xyz-input.world_position;
        let distance_to_light = max(length(delta),1e-3);
        let l = delta/distance_to_light;
        let nl = saturate(dot(normal,l));
        if nl <= 0. { continue; }
        let attenuation = local_attenuation(lamp,distance_to_light,l);
        if attenuation <= 0. { continue; }
        let visibility = local_visibility(i, input.world_position, input.normal, l, hair || fur.x > 0., material.feature_params.w <= 0.5);
        local_diffuse += lamp.color.rgb * nl * attenuation * visibility;
        var response = vec3<f32>(0.);
        if hair {
            response = nl*marschner(strand,view,l,direct_roughness,dry.base,absorption,shifts,fur.yz);
        } else if uses_legacy_colortable {
            response = f0*legacy_reflection_lobe(normal,view,l,legacy_directional_gloss(legacy_gloss_roughness,wet))/3.14159265;
        } else {
            let half_vector = (view+l)/max(length(view+l),1e-6);
            let point_dg = ggx_dg(normal, half_vector, normal_view, nl, direct_roughness, dual,
                surface.anisotropy, anisotropy_frame);
            response = fresnel_schlick(dot(view,half_vector),f0)*point_dg*nl/(4.*normal_view*nl+1e-8);
        }
        point_specular += lamp.color.rgb*attenuation*visibility*strength*min(response,vec3<f32>(100./3.14159265));
    }

    let reflection = reflect(-view, normal);
    var ambient = hemisphere_irradiance(normal, view);
    var ambient_scale = PREVIEW_AMBIENT_SCALE;
    var reflected = studio_environment(reflection, roughness);
    var refl_ambient = hemisphere_irradiance(reflection, view) * PREVIEW_AMBIENT_SCALE;
    if world_active {
        ambient_scale = 1.;
        ambient = weather_sh(camera, normal, 0.666667, 0.25) * camera.weather_fill.w + camera.weather_fill.rgb;
        reflected = weather_sky(camera, reflection, roughness);
        refl_ambient = weather_sh(camera, reflection, 0.666667, 0.25) * camera.weather_fill.w + camera.weather_fill.rgb;
    }
    reflected = probe_radiance(reflected, refl_ambient, reflection, roughness, input.world_position);
    let ambient_diffuse = diffuse_weight
        * surface.base
        * ambient
        * ambient_scale;
    let effector_irrad = (local_diffuse + directional_effects(camera, normal)) / 3.14159265;
    let key_visibility = directional_visibility(input.world_position, input.normal, hair || fur.x > 0.);
    let direct_light = key_irradiance * camera.viewport.z * key_visibility + effector_irrad;
    let screen_ao = screen_visibility(input.clip_position);
    let ao = camera.particle_tone.w * screen_ao;
    let pbr_ao = camera.wave_params.z;
    let positive_width = fur.w > 0.;
    let ao_weight = 0.85 * saturate(material.surface_params.x);
    let ao_limit = select(ao_weight, min(ao_weight, pbr_ao), positive_width);
    let w = ao_limit * saturate(2. * input.modulation.a - 1.);
    let visibility = w * (ao * ao - 1.);
    let ambient_visibility = select(saturate(1. + visibility),
        coverage_visibility(surface.hair_coverage, visibility), hair);
    let ao_exponent = 1. - clamp(dry.base, vec3<f32>(0.), vec3<f32>(0.7));
    var diffuse_ao = select(vec3<f32>(ambient_visibility),
        pow(vec3<f32>(max(ambient_visibility, 1e-8)), ao_exponent), typed);
    if skin || iris {
        // skin.2:474-476, iris.3:524-526 compare raw Customize byte zero.
        diffuse_ao *= race_ambient_gain(joint_data.optics_flags.x);
    } else if hair {
        diffuse_ao *= 0.6;
    }

    // Camera fill uses the unmodified composite light direction, even on iris.
    let custom = (joint_data.optics_flags.z & 1u) != 0u;
    let pair = select(joint_data.camera_light.xy, joint_data.camera_light.zw, skin);
    let preview = vec2<f32>(0., select(0., PREVIEW_LEGACY_FILL, hair || uses_legacy_colortable));
    let gains = select(preview, pair, custom);
    let camera_tint = joint_data.camera_tint.rgb * joint_data.camera_tint.a;
    let origin = camera.camera_position.xyz - input.world_position;
    let delta = origin + joint_data.camera_offset_scale.xyz;
    let l = delta / max(length(delta), 1e-6);
    let nl = saturate(dot(normal, l));
    let k = 1. + 0.65 * (screen_ao - 1.) * select(1., pbr_ao, positive_width);
    let wrapped = saturate(dot(normal, l) * 0.5 + 0.3);
    let cam_diffuse = select(nl, wrapped * wrapped + 0.36, skin || iris);
    let fill_light = camera_tint * (k * gains.x * cam_diffuse)
        * select(0., 1., typed || uses_legacy_colortable);
    var camera_fill = vec3<f32>(0.);
    if uses_legacy_colortable {
        let camera_lobe = legacy_camera_reflection_lobe(normal, input.world_position, surface.properties.z, joint_data.camera_offset_scale.xyz);
        camera_fill = f0 * camera_lobe * strength;
    } else if hair {
        let lobes = marschner(strand,view,l,dry_roughness,dry.base,absorption,shifts,fur.yz);
        camera_fill = min(vec3<f32>(100.), 3.14159265 * nl * lobes) * strength;
    } else if typed && gains.y > 0. {
        let h = (view + l) / max(length(view + l), 1e-6);
        let dg_fill = ggx_dg(normal, h, normal_view, nl, dry_roughness, dual, 0., anisotropy_frame);
        camera_fill = 3.14159265 * nl * fresnel_schlick(dot(view,h),f0) * dg_fill
            / (4. * normal_view * nl + 1e-8) * strength;
    }
    camera_fill *= camera_tint * (k * gains.y);

    let light_factor = 0.35 + 0.65 * saturate(dot(direct_light + fill_light * camera.viewport.w, vec3<f32>(1.0)));
    let environment_fresnel = environment_fresnel_weight(dot(normal, view), f0, roughness);
    let environment_visibility = light_factor;
    var environment_specular = select(reflected, vec3<f32>(0.), material.feature_params.y > 0.5)
        * environment_fresnel * surface.bg_specular_weight * environment_visibility * strength;
    if uses_legacy_colortable {
        // characterlegacy.3:175-177, 228-277: 4th-power Fresnel, 0.679061115 scale,
        // mad_sat luminance modulation, and mean(spec_tint)^2 attenuation.
        let f4 = pow(1. - saturate(abs(dot(normal, view))), 4.);
        let legacy_tint = mix(f0, vec3<f32>(1.), f4);
        let legacy_amb = ambient * ambient_scale;
        let legacy_luma = dot(legacy_amb * legacy_amb + direct_light + fill_light * camera.viewport.w, y601);
        let legacy_mod = saturate(0.65 * legacy_luma + 0.35) * 0.679061115;
        let mean_tint = dot(legacy_tint, vec3<f32>(1. / 3.));
        environment_specular = select(reflected, vec3<f32>(0.), material.feature_params.y > 0.5)
            * legacy_tint * (mean_tint * mean_tint) * legacy_mod * surface.bg_specular_weight * strength;
    }
    let effector_lights = diffuse_weight * surface.base * effector_irrad;
    var cloth = character_cloth_lighting(surface.base, normal, normal_view, extra, input.color.b);
    if subshader == 2u { cloth.sheen *= surface.stocking_blend; }
    @if(iris) {
        let layer = material.sheen_sphere_params.y;
        let available = material.cloth_params.x > 0. && layer >= 0.;
        var map = vec3<f32>(1.);
        if available {
            let q = camera.env_rotation;
            let inv = normal + 2. * cross(q.xyz, cross(q.xyz, normal) - q.w * normal);
            let axis = select(normal, inv, (joint_data.optics_flags.z & 2u) != 0u);
            let xy = vec2<f32>(dot(axis, camera.view_right.xyz), dot(axis, camera.view_up.xyz));
            let uv = vec2<f32>(0.5) + vec2<f32>(0.5, -0.5) * xy;
            let eye = sample_sphere(uv, layer);
            map = eye * eye;
        }
        let gain = select(joint_data.iris_gain, select(0., 1., available), joint_data.iris_gain < 0.);
        let light_scale = 0.7 + 1.1 * saturate(dot(direct_light + fill_light * camera.viewport.w, y601));
        cloth.added += map * gain * light_scale * (0.4 + 0.6 * surface.mask.b);
    }
    let sheen_light = cloth.sheen * (1.0 - metalness)
        * (direct_light + 0.6 * ambient * ambient_scale * diffuse_ao * camera.viewport.w);
    // directionallighting.1:126-128: HALF (P0 == 3) enforces a 0.04 direct shadow visibility floor.
    let spec_key_visibility = select(key_visibility, max(key_visibility, 0.04), half_type);
    let direct_lobes = point_specular + direct_specular * camera.viewport.z * spec_key_visibility;
    let lit_specular = direct_lobes
        + (environment_specular * ambient_visibility + camera_fill) * camera.viewport.w;
    var opaque_lit = direct_diffuse * camera.viewport.z * key_visibility
        + (ambient_diffuse * diffuse_ao + cloth.added + surface.base * fill_light) * camera.viewport.w
        + effector_lights + sheen_light + lit_specular * cloth.tint;
    if subshader == 4u {
        // characterreflection.shpk (PS1/PS3/PS4): view-space MatCap reflection +
        // sheen + mask.r^2 modulated metallic GGX/IBL specular without N·L diffuse attenuation.
        let spec_mult = select(1.0, surface.mask.r * surface.mask.r, material.params.w > 0.5);
        let refl_rough = clamp(select(material.specular_color.a, surface.mask.g, material.params.w > 0.5), 0.06, 1.0);
        let refl_metal = clamp(select(material.params.y, surface.mask.b, material.params.w > 0.5), 0.0, 1.0);
        let refl_f0 = mix(vec3<f32>(0.04), clamp(surface.base, vec3<f32>(0.0), vec3<f32>(1.0)), refl_metal);
        let refl_fresnel = fresnel_schlick(view_half, refl_f0);
        let refl_d = ggx_distribution(clamp(dot(normal, half_dir), 0.0, 1.0), refl_rough);
        let refl_g = ggx_geometry_schlick(normal_view, refl_rough)
            * ggx_geometry_schlick(normal_light, refl_rough);
        let refl_direct_spec = (refl_d * refl_g * refl_fresnel / max(4.0 * normal_view * normal_light, 0.001))
            * normal_light
            * PREVIEW_DIRECT_SPECULAR_SCALE
            * key_color;
        let refl_env = probe_radiance(select(
            studio_environment(reflection, refl_rough),
            weather_sky(camera, reflection, refl_rough),
            world_active,
        ), refl_ambient, reflection, refl_rough, input.world_position);
        let refl_env_spec = refl_env * environment_fresnel_weight(dot(normal, view), refl_f0, refl_rough) * light_factor;
        let sheen_luma = dot(surface.base, vec3<f32>(0.29891, 0.58661, 0.11448)) + 0.001;
        let sheen_tint = surface.base / sheen_luma;
        let refl_sheen = material.toon_sheen_params.z
            * mix(vec3<f32>(1.0), sheen_tint, material.toon_sheen_params.w)
            * pow(1.0 - normal_view, max(material.sheen_sphere_params.x, 0.01));
        opaque_lit = (surface.base + refl_sheen) * mix(1.0, ambient_visibility, 0.35) * camera.viewport.w
            + refl_direct_spec * spec_mult * camera.viewport.z * key_visibility
            + refl_env_spec * spec_mult * ambient_visibility * camera.viewport.w;
    } else if material.toon_params.w == 1. {
        let ramp = sample_toon_ramp(dot(normal, light) * 0.5 + 0.5, material.toon_sheen_params.x);
        let lobe = pow(saturate(dot(normal, half_dir)), clamp(material.toon_params.x, 1., 256.));
        let spec = sample_toon_ramp(lobe, material.toon_params.z);
        opaque_lit = (surface.base * ramp * max(material.toon_sheen_params.y, 0.)
            + spec * f0 * specular_mask) * key_color * camera.viewport.z * key_visibility
            + ambient_diffuse * diffuse_ao * camera.viewport.w + effector_lights;
    } else if material.toon_params.w >= 2. {
        let intervals = material.toon_params.w - 1.;
        let scaled = saturate(normal_light * clamp(material.toon_sheen_params.y * 0.5, 0.25, 4.)) * intervals;
        let band = (floor(scaled) + smoothstep(0.47, 0.53, fract(scaled))) / intervals;
        let lobe = pow(saturate(dot(normal, half_dir)), clamp(material.toon_params.x, 1., 256.));
        let spec_band = smoothstep(0.45, 0.52, lobe) * clamp(material.toon_params.y, 0., 8.);
        let rim_tint = mix(vec3<f32>(0.48, 0.58, 0.72), surface.base, metalness * 0.70);
        let edge = smoothstep(0.74, 0.94, 1. - normal_view);
        opaque_lit = (surface.base * (0.15 + 0.95 * band) + f0 * spec_band * specular_mask)
            * key_color * camera.viewport.z * key_visibility
            + (surface.base * 0.22 * ambient_visibility + rim_tint * edge * 0.18) * camera.viewport.w
            + effector_lights;
    }
    let lighting_enabled = material.alpha_policy_params.y > 0.5;
    let cam_fill = 0.25 + 0.75 * clamp(dot(normal, view), 0.0, 1.0);
    let unlit_transparency = (surface.base + cloth.added)
        * (ambient * ambient_scale * 0.65 + vec3<f32>(0.35 * cam_fill))
        * camera.viewport.w;
    let unlit_color = select(surface.base, unlit_transparency, subshader == 1u);
    let lit = select(unlit_color, opaque_lit, lighting_enabled);
    // Installed Character/Legacy ColorTable Final shaders scale only the
    // ColorTable emissive term by the luminance of the already-lit RGB branch.
    // g_EmissiveColor and other shader emissive terms remain independent.
    let uses_character_colortable_emissive_scale = material.properties.x > 0.5
        && material.family_params.y > 0.5;
    let lit_luminance = dot(lit, vec3<f32>(0.298910, 0.586610, 0.114480));
    let color_table_emissive_scale = select(
        1.0,
        max(lit_luminance, 1.0),
        uses_character_colortable_emissive_scale,
    );
    var unscaled_emissive = surface.emissive - surface.emissive_texture_term;
    var source_emissive = select(
        surface.emissive_texture_term,
        surface.color_table_emissive,
        uses_character_colortable_emissive_scale,
    );
    var ring_emission = surface.ring_emission;
    @if(iris) {
        // iris.3:505-509, 528, 548-554: ambient luminance boost (1x..10x),
        // g_MaterialParameterDynamic (cb5[0].xyz), and max(luma(diffuse_light), 1.0).
        let iris_amb_luma = dot(ambient * ambient_scale * camera.viewport.w, y601);
        let iris_ring_amb = 1.0 + 9.0 * saturate((iris_amb_luma - 0.02) * 3.57142854);
        let iris_diff_light = direct_light
            + (ambient * ambient_scale * diffuse_ao + fill_light) * camera.viewport.w;
        let iris_ring_diff = max(dot(iris_diff_light, y601), 1.0);
        ring_emission *= iris_ring_amb * iris_ring_diff * joint_data.dynamic_emissive.rgb;
    }
    // Apply g_MaterialParameterDynamic uniformly across source_emissive,
    // unscaled_emissive (g_EmissiveColor), and ring_emission (avoiding double-multiply on iris).
    if material.draw_role_params.z >= 2. {
        source_emissive *= joint_data.dynamic_emissive.rgb;
        unscaled_emissive *= joint_data.dynamic_emissive.rgb;
        @if(!iris) {
            ring_emission *= joint_data.dynamic_emissive.rgb;
        }
    }
    let color = lit + unscaled_emissive + ring_emission;

    var out: FragmentOutput;
    let aura = resolve_aura_surface_color(
        input,
        normal,
        color,
        source_emissive * color_table_emissive_scale,
    );
    let color_layers = dissolve_color(dissolve_state, aura.main, aura.emissive);
    let pre_glass_rgb = color_layers.main + color_layers.emissive;
    let scaled_direct_specular = select(
        vec3<f32>(0.0),
        direct_specular * camera.viewport.z * spec_key_visibility,
        lighting_enabled,
    );
    var water_deep_lit: vec3<f32>;
    var water_foam_lit: vec3<f32>;
    @if(water) {
    let water_diffuse_irradiance = diffuse_weight * (
        (diffuse_term * PREVIEW_DIRECT_DIFFUSE_SCALE / 3.14159265) * key_color * camera.viewport.z * key_visibility
        + ambient * ambient_scale * ambient_visibility * camera.viewport.w
        + effector_irrad
    );
    let water_deep_rgb = max(material.water_deep_color.rgb, vec3<f32>(0.0));
    let water_foam_rgb = max(material.water_whitecap_color.rgb, vec3<f32>(0.0));
    water_deep_lit = select(water_deep_rgb, water_deep_rgb * water_diffuse_irradiance, lighting_enabled);
    water_foam_lit = select(water_foam_rgb, water_foam_rgb * water_diffuse_irradiance, lighting_enabled);

    }
    out.color = vec4<f32>(color_layers.main + color_layers.emissive, surface.alpha);
    @if(water) if material.feature_params.y > 0.5 {
        let reflection_weight = clamp(material.water_optics.z, 0., 1.)
            * (0.0204 + 0.9796 * pow(1. - normal_view, 5.));
        let alpha = surface.alpha + (1. - surface.alpha) * reflection_weight;
        out.color = vec4<f32>(mix(out.color.rgb, reflected * camera.viewport.w,
            reflection_weight / max(alpha, 0.001)), alpha);
    }
    @if(glass) if material.glass_optics.z > 0.5 {
        // The retail shader evaluates the fifth-power edge term with a 0.04 floor,
        // refracts by 1/IOR, and offsets the transmitted ray by authored thickness.
        let ray = refract(-view, normal, 1.0 / material.glass_optics.x);
        let coverage = clamp(mix(input.color.a, 1.0, material.alpha_composition_params.x), 0.0, 1.0);
        let edge = coverage * (0.04 + 0.96 * pow(1.0 - normal_view, 5.0));
        let path_length = material.glass_optics.y / max(abs(dot(ray, normal)), 0.05);
        let absorption = coverage * (vec3<f32>(1.0) - exp(-max(vec3<f32>(1.0) - surface.base, vec3<f32>(0.0)) * path_length));
        let alpha = clamp(surface.alpha + (1.0 - surface.alpha) * (edge + (1.0-edge) * max(absorption.r, max(absorption.g, absorption.b))), 0.0, 1.0);
        out.color = vec4<f32>(mix(out.color.rgb, reflected, edge / max(alpha, 0.001)), alpha);
    }
    if world_active {
        out.color = vec4<f32>(weather_fog(camera, out.color.rgb, input.world_position), out.color.a);
    }
    if status == 1u {
        let flash = unpack4x8unorm(joint_data.optics_flags.y).yzw;
        out.color = vec4<f32>(out.color.rgb + flash * amount, out.color.a);
    } else if status == 2u || status == 3u {
        let grey = vec3<f32>(dot(out.color.rgb,y601));
        let ice = mix(out.color.rgb,grey,0.45)*vec3<f32>(0.52,0.89,1.35)+vec3<f32>(0.02,0.06,0.11);
        let stone = grey*vec3<f32>(0.83,0.87,0.91)+vec3<f32>(0.045);
        out.color = vec4<f32>(mix(out.color.rgb,select(ice,stone,status==3u),amount),out.color.a);
    }
    if material.alpha_policy_params.w < 0.5 { out.color.a = 1.0; }
    out.glare_delta.a = out.color.a;
    // Retail character.3:607-616, characterlegacy.3:286-294, iris.3:555-564,
    // bg_composite.0:411-420 unconditionally encode o0.w = peak(glare) / peak(scene)
    // from specular + emissive only (never diffuse/ambient). Leaving glare_delta=0
    // would erroneously report o0.w = 1.0 on diffuse/matte surfaces.
    let raw_reflection_glare = select(
        (direct_lobes + environment_specular * ambient_visibility * camera.viewport.w)
            * camera.dynamic_emissive_color.w,
        (direct_lobes + camera_fill * camera.viewport.w)
            * camera.dynamic_emissive_color.w
            * cloth.tint,
        typed || uses_legacy_colortable,
    );
    let reflection_glare = select(vec3<f32>(0.), raw_reflection_glare, lighting_enabled);
    let emissive_glare_scale = select(
        1.,
        material.specular_glare.w,
        !typed && !uses_legacy_colortable && material.specular_glare.w > 0.0,
    );
    let glare = reflection_glare
        + (color_layers.emissive + unscaled_emissive + ring_emission) * emissive_glare_scale;
    let peak_scene = max(0.001, max(out.color.r, max(out.color.g, out.color.b)));
    let ratio = max(glare.r, max(glare.g, glare.b)) / peak_scene;
    out.glare_delta = vec4<f32>(out.color.rgb * (ratio - 1.0), out.color.a);
    @if(debug_view) if camera.options.w == 30. {
        out.color = vec4<f32>(lit_specular * cloth.tint + sheen_light, out.color.a);
        out.glare_delta = vec4<f32>(0.);
    }
    let light_diffuse = diffuse_weight * (direct_light + ambient * ambient_scale * diffuse_ao * camera.viewport.w)
        + fill_light * camera.viewport.w;
    return SurfaceShadingResult(
        select(vec3<f32>(0.), light_diffuse, lighting_enabled),
        out,
        pre_glass_rgb,
        scaled_direct_specular,
        color_layers.emissive + unscaled_emissive + ring_emission,
        reflected,
        normal,
        view,
        normal_view,
        surface.base,
        surface.alpha,
        water_deep_lit,
        water_foam_lit,
        surface.water_foam,
        surface.water_surface_alpha,
        world_active,
    );
}

fn resolve_emissive(
    emissive_tex: vec3<f32>,
    base_color: vec3<f32>,
    normal_alpha: f32,
) -> vec3<f32> {
    let material_emissive = material.emissive_color.rgb;
    let is_bg = material.feature_params.w > 0.5;
    let shader_emissive = select(
        material.shader_emissive_color.rgb * material.shader_emissive_color.a,
        vec3<f32>(0.0),
        is_bg,
    );
    let texture_presence = material.emissive_color.a;
    // Installed Character/Legacy Final DXBC proves that ColorTable texel 2.5
    // emissive is multiplied by g_MaterialParameterDynamic.m_EmissiveColor,
    // then by max(dot(pre-emissive runtime lighting, Rec.601 luma), 1), before
    // reaching output. The offline preview has no dynamic-cbuffer provider, so
    // texture_emissive uses that multiplier's identity here. The verified
    // luminance shape is applied later to this ColorTable term using preview lit.
    let texture_emissive = emissive_tex * texture_presence;
    // bg.shpk writes GBuffer4 as sqrt(base^2 * emissive * instanceWeight *
    // normalAlpha); bg_composite squares it before adding emission. The direct
    // preview therefore uses the squared-base form, not raw g_EmissiveColor.
    let bg_emissive = base_color * base_color * material_emissive * normal_alpha;
    let fallback_emissive = select(
        material_emissive,
        bg_emissive,
        is_bg,
    ) * (1.0 - texture_presence);
    return texture_emissive + fallback_emissive + shader_emissive;
}

fn resolve_shader_diffuse_tint() -> vec3<f32> {
    return material.shader_diffuse_color.rgb;
}

fn resolve_lightshaft_color(
    primary: vec3<f32>,
    secondary: vec3<f32>,
    vertex_color: vec4<f32>,
) -> vec4<f32> {
    @if(shaft) {
        var illumination = vec3<f32>(camera.light_dir.w);
        if material.bg_env_modes.z > 0.5 {
            illumination *= select(vec3<f32>(1.), camera.weather_key.rgb, camera.weather_key.w > 0.);
        }
        return vec4<f32>(primary * secondary * material.lightshaft_color.rgb * vertex_color.a * illumination, 0.0);
    }
    @if(!shaft) {
    let multiply_factor = clamp(vertex_color.b, 0.0, 1.0)
        * material.secondary_map_params.x;
    let multiplied = mix(
        primary,
        primary * secondary,
        multiply_factor,
    );
    let emission_color = multiplied * max(material.lightshaft_color.rgb, vec3<f32>(0.0));
    let emission_strength = dot(emission_color, vec3<f32>(0.2126, 0.7152, 0.0722));
    return vec4<f32>(emission_color * emission_strength, emission_strength * vertex_color.a);
    }
}

fn resolve_view_direction(world_position: vec3<f32>) -> vec3<f32> {
    let to_camera = camera.camera_position.xyz - world_position;
    let has_direction = dot(to_camera, to_camera) > 0.000001;
    let safe_direction = to_camera + select(camera.view_dir.xyz, vec3<f32>(0.0), has_direction);
    return normalize(safe_direction);
}

fn orient_geometric_normal_toward_viewer(
    vertex_normal: vec3<f32>,
    view: vec3<f32>,
) -> vec3<f32> {
    // Two-sided surfaces must shade the visible side as front-facing. Triangle
    // winding (`front_facing`) is not a reliable orientation source because
    // imported vertex normals may disagree with it, so derive the sign from the
    // geometric relationship between the vertex normal and the viewer instead.
    // Callers rebuild the tangent frame from this oriented normal, which keeps
    // the tangent-space handedness consistent when the normal is flipped.
    let normal = normalize(vertex_normal);
    return normal * select(-1.0, 1.0, dot(normal, view) >= 0.0);
}
