import package::visibility::{directional_visibility, screen_visibility};
import package::camera::effector_irradiance;
import package::point_shadow::model_point_visibility;
// Model shader module, part of the `package` WESL package
// Compiled for each selected material profile by build.rs.
import package::dissolve::dissolve_color;
import package::aura::resolve_aura_surface_color;
import package::bindings::{FragmentOutput, VertexOutput, camera, face_decal_texture, linear_clamp, linear_repeat, mask_texture, material, toon_ramp, sphere_array, iris_reflection};
import package::world_environment::{weather_fog, weather_sh, weather_sky};
import package::lighting::{PREVIEW_AMBIENT_SCALE, PREVIEW_DIRECT_DIFFUSE_SCALE, PREVIEW_DIRECT_SPECULAR_SCALE, PREVIEW_KEY_COLOR, PREVIEW_LEGACY_KEY, PREVIEW_LEGACY_FILL, environment_fresnel_weight, legacy_directional_gloss, legacy_reflection_lobe, fresnel_schlick, ggx_anisotropic_distribution, ggx_distribution, ggx_geometry_schlick, hemisphere_irradiance, legacy_camera_reflection_lobe, resolve_anisotropy_frame, studio_environment};
import package::surface::{ExtraProperties, SurfaceSamples, SurfaceState, resolve_specular_mask_factor, resolve_texture_mip_bias, resolve_uv};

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
        // hair family：MainColor 乘 diffuse；头发/尾/兔耳无 base 纹理，mask **R 通道**
        // 是发丝明暗渐变（AO，真实纹理解码验证：R=渐变、G=挑染区域、B≈常量、
        // A=R 副本）作明暗细节；脸部 hair 材质（眉毛/睫毛）的 mask R 同为明暗
        // 细节图（眉发丝纹理 + 睫毛区压暗），平色发色会亮成白粉点（敖龙女实证）。
        // MeshColor 挑染区域用 **G 通道**。
        if material.character_main.a > 0.5 {
            let use_mask_detail = material.character_params.x > 0.5 && material.params.w > 0.5;
            let hair_detail = select(vec3<f32>(1.0), vec3<f32>(samples.mask.r), use_mask_detail);
            var hair_color = hair_detail * material.character_main.rgb;
            if material.character_mesh.a > 0.5 && material.params.w > 0.5 {
                let mask_uv = resolve_uv(input, material.uv_sources0.z, material.uv_scroll_masks0.z);
                let hair_mask = textureSampleBias(
                    mask_texture,
                    linear_repeat,
                    mask_uv,
                    resolve_texture_mip_bias(),
                );
                hair_color = mix(
                    hair_color,
                    hair_detail * material.character_mesh.rgb,
                    clamp(hair_mask.g * material.character_mesh.a, 0.0, 1.0),
                );
            }
            color = hair_color;
        }
        // iris family（MeddleTools iris.shpk 节点组）：单眼材质双眼共享，顶点色
        // G>0.5 选右眼色；diffuse × mix(眼白 g_WhiteEyeColor, 虹膜色, mask.B)。
        // 角膜环：d = |uv0 - (0.5,0.5)|，环带在 radius.xy ± fade.xy 内软过渡
        // （内缘 ramp 上、外缘 ramp 下），发射 = 环色 × factor × 每侧 limbal
        // 强度（虹膜色 alpha）× g_IrisRingEmissiveIntensity。
        var is_right = false;
        if material.character_left_iris.a > 0.5 {
            is_right = input.color.g > 0.5;
            let iris_color = select(
                material.character_left_iris.rgb,
                material.character_right_iris.rgb,
                is_right,
            );
            let eye_tint = mix(
                material.iris_white_eye.rgb,
                iris_color,
                clamp(samples.mask.b, 0.0, 1.0),
            );
            color = color * eye_tint;
        }
        if material.iris_ring_color.a > 0.5 {
            let d = length(input.uv0 - vec2<f32>(0.5, 0.5));
            let radius = material.iris_ring_a.yz;
            let fade = material.iris_ring_b.xy;
            let inner = max(radius.x - fade.x, 0.0);
            let outer = radius.y + fade.y;
            let ramp_in = clamp((d - inner) / max(radius.x - inner, 1e-5), 0.0, 1.0);
            let ramp_out = clamp((outer - d) / max(outer - radius.y, 1e-5), 0.0, 1.0);
            let gate_in = select(0.0, 1.0, d < radius.y);
            let gate_out = select(0.0, 1.0, d > radius.x);
            let factor = clamp(ramp_in * gate_in + ramp_out * gate_out, 0.0, 1.0);
            let limbal = select(material.iris_ring_a.w, material.iris_ring_b.z, is_right);
            *ring_emission += material.iris_ring_color.rgb
                * (factor * limbal * max(material.iris_ring_a.x, 0.0));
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
    @if(iris) return textureSample(iris_reflection, linear_clamp, uv, index).rgb;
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
    surface: SurfaceState,
    input: VertexOutput,
    dissolve_state: vec2<f32>,
    extra: ExtraProperties,
) -> SurfaceShadingResult {
    let subshader = u32(round(material.character_subshader.x));
    if subshader == 6u {
        // characterocclusion.shpk: multiplicative albedo/AO darkening pass.
        // Glare delta uses the same Multiply blend state, so 1.0 is identity.
        let occ_out = FragmentOutput(
            vec4<f32>(surface.occlusion_mult, 1.0),
            vec4<f32>(1.0),
        );
        return SurfaceShadingResult(
            occ_out,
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
    let half_dir = normalize(light + view);
    let normal_light = max(dot(normal, light), 0.0);
    let normal_view = clamp(dot(normal, view), 0.001, 1.0);
    let view_half = max(dot(view, half_dir), 0.0);
    let metalness = clamp(surface.properties.x, 0.0, 1.0);
    let specular_strength = max(surface.properties.w, 0.0);
    // Modern Roughness is independent from GlossStrength. Installed Legacy
    // DXBC writes exp2(-GlossStrength / 15) into the same MRT component for
    // its material-parameter path. Keep the transform here, after the float
    // ramp has incorporated staining, and retain raw GlossStrength in Z for
    // debug and the still-unsupported pass-specific consumers.
    let legacy_gloss_roughness = exp2(-max(surface.properties.z, 0.0) / 15.0);
    let roughness_source = select(
        surface.properties.y,
        legacy_gloss_roughness,
        material.properties.x > 0.5 && material.family_params.x > 0.5,
    );
    let roughness = clamp(roughness_source, 0.06, 1.0);
    let uses_legacy_colortable = material.properties.x > 0.5
        && material.family_params.x > 0.5;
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
    let f0 = mix(dielectric_f0, clamp(surface.base, vec3<f32>(0.0), vec3<f32>(1.0)), metalness);
    let fresnel = fresnel_schlick(view_half, f0);
    let anisotropy_frame = resolve_anisotropy_frame(input, normal);
    let distribution = ggx_anisotropic_distribution(
        normal,
        half_dir,
        roughness,
        surface.anisotropy,
        anisotropy_frame,
    );
    let geometry = ggx_geometry_schlick(normal_view, roughness)
        * ggx_geometry_schlick(normal_light, roughness);
    let specular_brdf = distribution * geometry * fresnel
        / max(4.0 * normal_view * normal_light, 0.001);
    let diffuse_weight = (vec3<f32>(1.0) - fresnel) * (1.0 - metalness);
    let specular_mask = clamp(resolve_specular_mask_factor(surface.mask.r), 0.0, 1.35);
    let is_skin = material.skin_optics.x > 0.5 || subshader == 5u;
    var diffuse_term = vec3<f32>(normal_light);
    if is_skin || (subshader == 2u && surface.stocking_blend < 0.999) {
        let scatter = select(
            0.45,
            clamp(surface.mask.b, 0., 1.),
            material.params.w > 0.5 && subshader != 5u && subshader != 2u,
        );
        let geometric = orient_geometric_normal_toward_viewer(input.normal, view);
        let broad_normal = normalize(mix(normal, geometric, 0.65 * scatter));
        let cosine = dot(broad_normal, light);
        // Shorter blue/green mean free paths keep the terminator warm. Base
        // albedo filters the result, including the runtime complexion color.
        let radius = vec3<f32>(0.8, 0.43, 0.25) * scatter;
        let wrapped = max((cosine + radius) / (1. + radius), vec3<f32>(0.));
        let rim = pow(1. - clamp(dot(geometric, view), 0., 1.), 1.4);
        let transmission = scatter * rim * max(-cosine, 0.) * max(-dot(light, view), 0.);
        // Broad diffusion carries red across the terminator; the narrow lobe
        // retains detail. The normal deviation controls the broad-lobe weight.
        let bend = 1. - clamp(dot(geometric, normal), 0., 1.);
        let wide_radius = vec3<f32>(1.6, 0.70, 0.38) * scatter;
        let wide = max((dot(geometric, light) + wide_radius) / (1. + wide_radius), vec3<f32>(0.));
        let dermal = mix(wrapped, wide, select(0., (0.35 + 0.55 * bend) * scatter * camera.material_optics.x, material.skin_optics.x > 0.5));
        let skin_diffuse = dermal + transmission * vec3<f32>(0.90, 0.30, 0.13);
        diffuse_term = select(
            mix(skin_diffuse, diffuse_term, surface.stocking_blend),
            skin_diffuse,
            is_skin,
        );
    }
    let world_active = camera.weather_key.w > 0.;
    let key_color = select(PREVIEW_KEY_COLOR, camera.weather_key.rgb, world_active);
    let key_irradiance = (diffuse_term * PREVIEW_DIRECT_DIFFUSE_SCALE / 3.14159265) * key_color;
    let direct_diffuse = diffuse_weight * surface.base * key_irradiance;
    let ggx_direct_specular = specular_brdf
        * normal_light
        * PREVIEW_DIRECT_SPECULAR_SCALE
        * key_color
        * surface.bg_specular_weight
        * specular_mask;
    // directionallighting.1:133-153. The preview has no model wetness input.
    let legacy_direct_lobe = legacy_reflection_lobe(
        normal, view, light, legacy_directional_gloss(legacy_gloss_roughness, 0.0),
    );
    let legacy_direct_specular = f0 * legacy_direct_lobe * PREVIEW_LEGACY_KEY * key_color * specular_mask;
    var direct_specular = select(
        ggx_direct_specular,
        legacy_direct_specular,
        uses_legacy_colortable,
    );

    if is_skin {
        // Broad dermal lobe plus a tighter surface lobe. Mask G sets
        // roughness, R weights the highlight, and normal detail breaks it up.
        let nh = clamp(dot(normal, half_dir), 0., 1.);
        let broad = clamp(roughness * 0.65 + 0.32, 0.32, 0.92);
        let tight = clamp(roughness * 0.65 + 0.14, 0.2, 0.7);
        let lobes = mix(ggx_distribution(nh, broad), ggx_distribution(nh, tight), 0.18);
        let visibility = ggx_geometry_schlick(normal_view, broad) * ggx_geometry_schlick(normal_light, broad);
        let detail = clamp(dot(normal, orient_geometric_normal_toward_viewer(input.normal, view)), 0., 1.);
        direct_specular = key_color * fresnel_schlick(view_half, vec3<f32>(0.028))
            * lobes * visibility * mix(0.4, 1., detail) * specular_strength
            * PREVIEW_DIRECT_SPECULAR_SCALE / max(4. * normal_view, 0.004);
    }

    let reflection = reflect(-view, normal);
    var ambient = hemisphere_irradiance(normal, view);
    var ambient_scale = PREVIEW_AMBIENT_SCALE;
    var reflected = studio_environment(reflection, roughness);
    if world_active {
        ambient_scale = 1.;
        ambient = weather_sh(camera, normal, 0.666667, 0.25) * camera.weather_fill.w + camera.weather_fill.rgb;
        reflected = weather_sky(camera, reflection, roughness);
    }
    let ambient_diffuse = diffuse_weight
        * surface.base
        * ambient
        * ambient_scale;
    let effector_irrad = effector_irradiance(camera, normal, input.world_position, model_point_visibility(camera, input.world_position, normal)) / 3.14159265;
    // hair.3:445-458 and character.3:523-536 use the diffuse light buffer
    // (before albedo), not the reflected sky, to attenuate dark areas.
    let key_visibility = directional_visibility(input.world_position, input.normal);
    let direct_light = key_irradiance * camera.viewport.z * key_visibility + effector_irrad;
    let light_factor = 0.35 + 0.65 * saturate(dot(direct_light, vec3<f32>(1.0)));
    let environment_fresnel = environment_fresnel_weight(dot(normal, view), f0, roughness);
    let environment_visibility = light_factor * mix(0.82, 0.24, roughness);
    let environment_specular = select(reflected, vec3<f32>(0.), material.feature_params.y > 0.5)
        * environment_fresnel
        * surface.bg_specular_weight
        * environment_visibility
        * specular_mask;
    let effector_lights = diffuse_weight * surface.base * effector_irrad;
    // Character Final scales ambient visibility by 0.85 * g_SSAOMask.
    let ao_weight = clamp(material.surface_params.x, 0.0, 1.0);
    let screen_ao = screen_visibility(input.clip_position);
    let ambient_visibility = mix(1.0, camera.particle_tone.w * camera.particle_tone.w * screen_ao, 0.85 * ao_weight);
    var cloth = character_cloth_lighting(surface.base, normal, normal_view, extra, input.color.b);
    if subshader == 2u {
        cloth.sheen *= surface.stocking_blend;
    }
    @if(iris) if material.cloth_params.x > 0.0 && material.sheen_sphere_params.y >= 0.0 {
        let projected = vec2<f32>(dot(normal, camera.view_right.xyz), -dot(normal, camera.view_up.xyz));
        let eye = sample_sphere(projected * 0.5 + 0.5, material.sheen_sphere_params.y);
        let light_scale = 0.7 + 1.1 * clamp(dot(direct_diffuse, vec3<f32>(0.29891, 0.58661, 0.11448)), 0.0, 1.0);
        cloth.added += eye * eye * light_scale * (0.4 + 0.6 * surface.mask.b);
    }
    // characterlegacy.3:118-134 adds the camera light independently of
    // directional shadowing. t10 modulates both camera terms.
    let camera_lobe = legacy_camera_reflection_lobe(normal, input.world_position, surface.properties.z);
    let camera_fill = select(vec3<f32>(0.), f0 * camera_lobe * PREVIEW_LEGACY_FILL
        * (0.35 + 0.65 * screen_ao) * specular_mask, uses_legacy_colortable);
    // character.3:554-605 adds sheen before (1-metal) and irradiance.
    // A negative sphere mask tints both specular paths, never diffuse.
    let sheen_light = cloth.sheen * (1.0 - metalness)
        * (direct_light + 0.6 * ambient * ambient_scale * ambient_visibility * camera.viewport.w);
    let lit_specular = direct_specular * camera.viewport.z * key_visibility
        + (environment_specular * ambient_visibility + camera_fill) * camera.viewport.w;
    var opaque_lit = direct_diffuse * camera.viewport.z * key_visibility
        + (ambient_diffuse * ambient_visibility + cloth.added) * camera.viewport.w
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
        let refl_env = select(
            studio_environment(reflection, refl_rough),
            weather_sky(camera, reflection, refl_rough),
            world_active,
        );
        let refl_env_spec = refl_env * environment_fresnel_weight(dot(normal, view), refl_f0, refl_rough) * mix(0.95, 0.28, refl_rough);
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
            + ambient_diffuse * ambient_visibility * camera.viewport.w + effector_lights;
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
    let unscaled_emissive = surface.emissive - surface.emissive_texture_term;
    let source_emissive = select(
        surface.emissive_texture_term,
        surface.color_table_emissive,
        uses_character_colortable_emissive_scale,
    );
    let color = lit + unscaled_emissive + surface.ring_emission;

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
        direct_specular * camera.viewport.z * key_visibility,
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
    if material.alpha_policy_params.w < 0.5 { out.color.a = 1.0; }
    out.glare_delta.a = out.color.a;
    if material.specular_glare.w > 0.0 {
        // bg_composite stores peak(glare) / peak(scene) beside its color.
        // BrightPassFilter multiplies the original RGB by that scalar.
        let reflection_glare = direct_specular * camera.viewport.z * key_visibility
            + environment_specular * ambient_visibility * camera.viewport.w;
        let glare = reflection_glare + surface.emissive * material.specular_glare.w;
        let peak_scene = max(0.001, max(out.color.r, max(out.color.g, out.color.b)));
        let ratio = max(glare.r, max(glare.g, glare.b)) / peak_scene;
        out.glare_delta = vec4<f32>(out.color.rgb * (ratio - 1.0), out.color.a);
    }
    return SurfaceShadingResult(
        out,
        pre_glass_rgb,
        scaled_direct_specular,
        color_layers.emissive + unscaled_emissive + surface.ring_emission,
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
