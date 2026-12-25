use super::*;
use crate::assets::model::texture_array_layout_is_valid;

// Own the resources for a batch whose sampled bindings can be reused by a material effect.
enum MaterialBinding {
    Buffer(wgpu::Buffer),
    Texture(wgpu::TextureView),
    Sampler(wgpu::Sampler),
}

impl MaterialBinding {
    fn resource(&self) -> wgpu::BindingResource<'_> {
        match self {
            Self::Buffer(buffer) => buffer.as_entire_binding(),
            Self::Texture(view) => wgpu::BindingResource::TextureView(view),
            Self::Sampler(sampler) => wgpu::BindingResource::Sampler(sampler),
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
enum MaterialBufferKey {
    Crest(usize),
    ColorTable(Option<usize>),
}

pub(crate) struct MaterialBindings {
    pub(crate) group: wgpu::BindGroup,
    layout: wgpu::BindGroupLayout,
    sources: Vec<(u32, MaterialBinding)>,
    pub(crate) separate_aura: bool,
    pub(crate) material_slot: usize,
    profile: MaterialLayoutKind,
    uniform_buffer: wgpu::Buffer,
    table_buffer: Option<wgpu::Buffer>,
    base_uniform: Box<MaterialValues>,
}

impl MaterialBindings {
    #[allow(clippy::too_many_arguments)]
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        separate_aura: bool,
        material_slot: usize,
        profile: MaterialLayoutKind,
        uniform_buffer: wgpu::Buffer,
        table_buffer: Option<wgpu::Buffer>,
        base_uniform: MaterialValues,
        bindings: Vec<(u32, MaterialBinding)>,
    ) -> Self {
        let entries: Vec<_> = bindings
            .iter()
            .map(|(binding, source)| wgpu::BindGroupEntry {
                binding: *binding,
                resource: source.resource(),
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("model material bind group"),
            layout,
            entries: &entries,
        });
        Self {
            group,
            layout: layout.clone(),
            sources: if separate_aura { bindings } else { Vec::new() },
            separate_aura,
            material_slot,
            profile,
            uniform_buffer,
            table_buffer,
            base_uniform: Box::new(base_uniform),
        }
    }

    /// Update ColorTable and MaterialValues GPU uniform buffers in place via
    /// `queue.write_buffer`, reusing the existing bind group and pipeline with
    /// zero GPU object allocations.
    pub(crate) fn write_stain_buffers(&self, queue: &wgpu::Queue, material: &ModelMaterial) {
        let mut uniform = *self.base_uniform;
        uniform.diffuse_color = [
            material.diffuse_color[0],
            material.diffuse_color[1],
            material.diffuse_color[2],
            material.opacity.clamp(0.0, 1.0),
        ];
        uniform.emissive_color = [
            material.emissive_color[0],
            material.emissive_color[1],
            material.emissive_color[2],
            f32::from(material.has_emission_map()),
        ];
        uniform.specular_color = [
            material.specular_color[0],
            material.specular_color[1],
            material.specular_color[2],
            material.roughness,
        ];
        uniform.params[1] = material.metalness;
        queue.write_buffer(&self.uniform_buffer, 0, &uniform.pack(self.profile));
        if let Some(table_buffer) = &self.table_buffer {
            let rows = material.active_color_table().unwrap_or_default();
            queue.write_buffer(table_buffer, 0, bytemuck::cast_slice(&gpu_color_table(rows)));
        }
    }

    pub(crate) fn bind_aura(
        &self,
        device: &wgpu::Device,
        aura: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let entries: Vec<_> = self
            .sources
            .iter()
            .map(|(binding, source)| {
                let resource = if *binding == 31 {
                    wgpu::BindingResource::TextureView(aura)
                } else {
                    source.resource()
                };
                wgpu::BindGroupEntry {
                    binding: *binding,
                    resource,
                }
            })
            .collect();
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("material with ModelSkin texture bindings"),
            layout: &self.layout,
            entries: &entries,
        })
    }
}

pub(crate) fn create_material_bind_groups<M: ModelRenderData + ?Sized>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layouts: &HashMap<MaterialLayoutKind, wgpu::BindGroupLayout>,
    overlay_layout: &wgpu::BindGroupLayout,
    model: &M,
    draw_batches: &[DrawBatch],
    shared: &mut SharedTextureCache,
    precomputed_texture_ids: Option<&[crate::assets::AssetId]>,
) -> (
    Vec<MaterialBindings>,
    Vec<wgpu::BindGroup>,
    Vec<std::sync::Arc<SharedTexture>>,
    Option<wgpu::TextureView>,
) {
    let mut texture_cache = MaterialTextureCache::new_with_digests(shared, precomputed_texture_ids);
    if draw_batches.is_empty() {
        return (Vec::new(), Vec::new(), Vec::new(), None);
    }
    let caustics = draw_batches
        .iter()
        .filter_map(|batch| {
            model
                .materials()
                .get(batch.material_slot)?
                .water_caustics_texture
        })
        .find(|&i| {
            model.textures().get(i).is_some_and(|t| {
                t.texel_layout == crate::assets::model::ModelTextureTexelLayout::Volume
                    && (t.width, t.height, t.array_size) == (256, 256, 32)
                    && t.rgba.len() == 256 * 256 * 32 * 4
            })
        })
        .map(|index| {
            cached_material_texture(
                device,
                queue,
                model.textures(),
                &mut texture_cache,
                MaterialTextureKey::WaterCaustics { index },
                "water caustic volume",
            )
            .create_view(&Default::default())
        });

    let mut material_buffers = HashMap::new();
    let neutral_storage = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("empty material storage"),
        contents: bytemuck::cast_slice(&[0u32; 4]),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let overlay_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("model default surface overlay uniform"),
        contents: bytemuck::bytes_of(&SurfaceOverlayUniform {
            aura_params: [[0.0; 4]; 16],
        }),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let samplers = [
        (
            "linear repeat",
            PreparedTextureFilter::Linear,
            PreparedTextureAddressMode::Repeat,
        ),
        (
            "linear clamp",
            PreparedTextureFilter::Linear,
            PreparedTextureAddressMode::ClampToEdge,
        ),
    ]
    .map(|(label, filter, address_mode)| {
        create_sampler_for_sampling(
            device,
            label,
            PreparedTextureSampling {
                filter,
                address_mode,
                color_space: PreparedTextureColorSpace::NonColor,
            },
        )
    });
    let mut overlay_cache: HashMap<MaterialTextureKey, wgpu::BindGroup> = HashMap::new();
    let unique_count = draw_batches
        .iter()
        .map(|b| b.material_bind_group_index)
        .max()
        .map_or(0, |m| m + 1);
    let mut representatives: Vec<Option<&DrawBatch>> = vec![None; unique_count];
    for batch in draw_batches {
        if representatives[batch.material_bind_group_index].is_none() {
            representatives[batch.material_bind_group_index] = Some(batch);
        }
    }
    let fallback_batch = &draw_batches[0];
    let (materials, overlays) = representatives
        .into_iter()
        .map(|batch| {
            let batch = batch.unwrap_or(fallback_batch);
            let fallback = fallback_material();
            let material = model
                .materials()
                .get(batch.material_slot)
                .unwrap_or(&fallback);
            create_material_bind_group(
                device,
                queue,
                batch.layout,
                &layouts[&batch.layout],
                overlay_layout,
                &overlay_uniform,
                &mut overlay_cache,
                material,
                model,
                batch.prepared_material,
                batch.draw_role,
                &mut texture_cache,
                &mut material_buffers,
                &neutral_storage,
                &samplers,
                batch.material_slot,
                crate::assets::model::helmet_set(&batch.model_path).is_some(),
            )
        })
        .unzip();
    (materials, overlays, texture_cache.finish(), caustics)
}

// Both material layouts must interpret all three vectors identically.
fn packed_type(p: [f32; 16]) -> [[f32; 4]; 3] {
    [
        [p[0], p[1], p[3], p[7]],
        [p[8], p[9], p[10], p[11]],
        // P52 is a Hair offset. Other types need P60. P8 never aliases P28.
        [p[12], if p[0] == 1. { p[13] } else { p[15] }, p[14], p[2]],
    ]
}

#[test]
fn retail_type_width_is_independent_of_metal_and_hair_offsets() {
    let table = crate::assets::formats::spm::retail();
    for (i, row) in table.into_iter().enumerate() {
        let [controls, shifts, params] = packed_type(row);
        assert_eq!(controls, [row[0], row[1], row[3], row[7]]);
        assert_eq!(shifts, row[8..12]);
        assert_eq!(params[1], if i == 3 { row[13] } else { row[15] });
        assert_eq!(
            params[3] > 0.,
            matches!(i + 32, 33 | 39 | 41 | 42 | 43 | 47 | 48)
        );
    }
    let mut only = table[0];
    only[7] = 1.;
    let [controls, _, params] = packed_type(only);
    assert_eq!((controls[3], params[3]), (1., 0.));
}

fn create_material_bind_group<M: ModelRenderData + ?Sized>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    profile: MaterialLayoutKind,
    layout: &wgpu::BindGroupLayout,
    overlay_layout: &wgpu::BindGroupLayout,
    overlay_uniform: &wgpu::Buffer,
    overlay_cache: &mut HashMap<MaterialTextureKey, wgpu::BindGroup>,
    material: &ModelMaterial,
    model: &M,
    prepared_material: PreparedMaterial,
    draw_role: ModelMeshDrawRole,
    texture_cache: &mut MaterialTextureCache,
    material_buffers: &mut HashMap<MaterialBufferKey, wgpu::Buffer>,
    neutral_storage: &wgpu::Buffer,
    samplers: &[wgpu::Sampler; 2],
    material_slot: usize,
    head_slot: bool,
) -> (MaterialBindings, wgpu::BindGroup) {
    use crate::assets::model::{
        CharacterShader as C, MaterialKind as K, OpticalParams as T, OrganicParams as O,
        SpecialParams,
    };
    let kind = material.kind();
    let pbr = match kind {
        K::CharacterPbr(p) => Some(p),
        _ => None,
    };
    let wrinkle_maps = match kind {
        K::CharacterOrganic(O::Skin { wrinkle, .. }) => wrinkle,
        _ => None,
    }
    .filter(|&(normal, mask)| {
        model.textures().get(normal).is_some() && model.textures().get(mask).is_some()
    });
    let effective_mask_texture = effective_mask_texture(material);
    let effective_normal_texture = effective_normal_texture(material, prepared_material);
    let (water, optics, second_wave, whitecap) = match kind {
        K::Optical(T::Water {
            optics,
            second_wave,
            whitecap,
        }) => (true, optics.copied(), second_wave, whitecap),
        _ => (false, None, None, None),
    };
    let river = material
        .shader_package_name
        .as_deref()
        .is_some_and(|s| s.eq_ignore_ascii_case("river.shpk"));
    let optics =
        optics.unwrap_or_else(|| crate::assets::model::WaterOptics::package_default(river));
    let whitecap = whitecap.filter(|&i| {
        water
            && (material.river_whitecap.is_some() || optics.shore_foam.is_some())
            && model.textures().get(i).is_some()
            && effective_mask_texture.is_none()
    });
    let second_wave = second_wave.filter(|&i| model.textures().get(i).is_some());
    let uv_sources = material_uv_source_params(prepared_material);
    let uv_scroll_masks = material_uv_scroll_mask_params(prepared_material);
    let sheen_sphere_params = material_sheen_sphere_params(material);
    let character_channels = material_character_color_channels(material);
    let tile_lod_params = material_tile_lod_params(material, model, prepared_material);
    let has_table = tile_lod_params[1] > 0.;
    let rows = match kind {
        K::CharacterPbr(p) => p.rows,
        K::Optical(T::Glass { rows, .. }) => rows,
        _ => None,
    }
    .filter(|_| has_table)
    .unwrap_or_default();
    let table_buffer = profile.bindings().contains(&17).then(|| {
        material_buffers
            .entry(MaterialBufferKey::ColorTable(
                has_table.then_some(material_slot),
            ))
            .or_insert_with(|| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("ColorTable rows"),
                    contents: bytemuck::cast_slice(&gpu_color_table(rows)),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                })
            })
            .clone()
    });
    let underlay = if matches!(pbr.map(|p| p.shader), Some(C::Stockings)) {
        model.materials().iter().find_map(|body| {
            if body.shader_package_name.as_deref() != Some("skin.shpk")
                || !body.path.as_deref()?.contains("/obj/body/")
            {
                return None;
            }
            let maps = [
                body.base_color_texture?,
                body.normal_texture?,
                body.mask_texture?,
            ];
            maps.iter()
                .all(|&i| model.textures().get(i).is_some())
                .then_some((maps, body.shader_diffuse_color))
        })
    } else {
        None
    };
    let housing_crest = match kind {
        K::EnvironmentBg(bg) => bg.crest,
        _ => None,
    }
    .filter(|&i| model.textures().get(i).is_some());
    let crest = pbr
        .and_then(|p| p.crest)
        .filter(|&i| model.textures().get(i).is_some());
    let equipment_crest = crest.filter(|&index| {
        let t = &model.textures()[index];
        housing_crest.is_none()
            && t.width > 0
            && t.height > 0
            && t.rgba.len() == usize::from(t.width) * usize::from(t.height) * 4
            && crest_storage_size(t) <= device.limits().max_storage_buffer_binding_size
    });
    let mut role_params = draw_role_params(draw_role);
    // Keep the material-change bit. Slot zero is the head equipment slot,
    // independent of this batch's index in the assembled material array.
    if head_slot && material.dynamic_material_selector == 0 {
        role_params[2] += 2.;
    }
    if housing_crest.is_some() || equipment_crest.is_some() {
        role_params[1] = 0.;
        role_params[3] = if housing_crest.is_some() { 2. } else { 1. };
    }
    let crest_buffer = if let Some(index) = equipment_crest {
        material_buffers
            .entry(MaterialBufferKey::Crest(index))
            .or_insert_with(|| {
                let mut bytes = Vec::new();
                append_crest_storage(&mut bytes, &model.textures()[index]);
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("equipment crest"),
                    contents: &bytes,
                    usage: wgpu::BufferUsages::STORAGE,
                })
            })
            .clone()
    } else {
        neutral_storage.clone()
    };
    let iris_params = material_iris_params(material, prepared_material);
    let arrays = material_array_params(prepared_material);
    let (toon_ramp, scroll_catchlight, reflection_catchlight) = match pbr.map(|p| p.shader) {
        Some(C::Toon(i)) => (Some(i), None, None),
        Some(C::Scroll { catchlight, .. }) => (None, catchlight, None),
        Some(C::Reflection { catchlight }) => (None, None, catchlight),
        _ => (None, None, None),
    };
    let [toon_ramp, scroll_catchlight, reflection_catchlight] =
        [toon_ramp, scroll_catchlight, reflection_catchlight]
            .map(|i| i.filter(|&i| model.textures().get(i).is_some()));
    let has_multi_map = material
        .multi_map_texture
        .and_then(|i| model.textures().get(i))
        .is_some();
    let mut toon_params = material_toon_params(material, prepared_material);
    if toon_ramp.is_some() {
        toon_params[3] = 1.;
    }
    let sphere = match kind {
        K::CharacterOrganic(O::Iris { reflection, .. }) => reflection,
        K::CharacterPbr(_) | K::Optical(T::Glass { .. }) => material.texture_arrays.sphere_map,
        _ => None,
    }
    .and_then(|i| model.textures().get(i).map(|t| (i, t)))
    .filter(|(_, t)| {
        t.kind == ModelTextureKind::SphereMapArray && texture_array_layout_is_valid(t)
    });
    let (environment, blend) = match kind {
        K::Optical(T::Crystal { environment, blend }) => (environment, blend),
        _ => (None, 0.),
    };
    let cube = environment.filter(|&i| {
        prepared_material.shader_family == MaterialShaderFamily::Crystal
            && model
                .textures()
                .get(i)
                .is_some_and(ModelTexture::has_valid_cube)
    });
    let uv_scales = if cube.is_some() {
        // crystal PS derives base and specular UVs from the already scaled normal UV.
        let n = material.normal_uv_scale;
        let c = material.color_uv_scale;
        let s = material.specular_uv_scale;
        (
            [n[0] * c[0], n[1] * c[1], 1., 1.],
            n,
            [n[0] * s[0], n[1] * s[1], 1., 1.],
        )
    } else {
        material_uv_scales(material, prepared_material)
    };
    let default_fog = crate::assets::model::VerticalFogMaterial::default();
    let fog = match kind {
        K::Special(SpecialParams::VerticalFog(Some(f))) => f,
        _ => &default_fog,
    };
    let fog_range = fog.radial_fade.unwrap_or_default();
    let fog_flags = u32::from(fog.vertex_alpha) | (u32::from(fog.radial_fade.is_some()) << 1);
    let (specular_glare, multi_specular_vertex_mode) =
        material_specular_and_vertex_params(material, prepared_material.shader_family);
    const TYPES: crate::assets::formats::spm::ShaderTypes = crate::assets::formats::spm::retail();
    let types = material.shader_types.as_deref().unwrap_or(&TYPES);
    let organic_index = match prepared_material.shader_family {
        MaterialShaderFamily::Hair => material.shader_type.unwrap_or(3),
        MaterialShaderFamily::Skin => material.shader_type.unwrap_or(1),
        MaterialShaderFamily::Iris => 15,
        _ => 0,
    }
    .min(31) as usize;
    let uniform = MaterialValues {
        cloth_params: [
            sphere.map_or(0., |(_, t)| f32::from(t.array_size)),
            f32::from(prepared_material.shader_family.has_cloth_lighting()),
            f32::from(prepared_material.shader_family == MaterialShaderFamily::Iris),
            f32::from(has_multi_map),
        ],
        glass_optics: material_glass_optics(material, prepared_material.shader_family),
        movement_shaft: material_movement_and_shaft(material, prepared_material.shader_family),
        detail_color_strength: material_detail_color_strength(material),
        fog_color: fog.color,
        bg_noise_range: material.bg_surface.map_or([0.; 4], |bg| bg.noise_range),
        bg_env_modes: [
            material.bg_surface.map_or(0., |bg| {
                // GetSingleValues uses PS21 for every non-default selector.
                if bg.noise_layers != 0 && material.value_mode == MaterialValueMode::Single {
                    1.
                } else {
                    f32::from(bg.noise_layers)
                }
            }),
            match material.shader_package_name.as_deref() {
                Some("bgprop.shpk") => 2.,
                Some("bg.shpk") => 1.,
                _ => 0.,
            },
            f32::from(material.lightshaft_type == crate::render::MaterialLightShaftType::Type1),
            f32::from(material.mask_texture.is_some()),
        ],
        fog_layer_color: fog.layer_color,
        fog_layer_depth: [
            fog.layer_depth,
            fog.layer_spread,
            fog.layer_density,
            fog.color_falloff,
        ],
        fog_layer_scroll: [fog.scroll[0], fog.scroll[1], fog.uv_scale, 0.],
        fog_params: [fog.density, fog_range[0], fog_range[1], fog_flags as f32],
        bg_alpha_multi: {
            let [threshold, normal_blend, _, strength] = material
                .bg_surface
                .map_or([0.; 4], |bg| bg.alpha_multi_param);
            let mode = match material.value_mode {
                MaterialValueMode::AlphaMulti if material.bg_surface.is_some() => 1.0,
                MaterialValueMode::AlphaMulti2 => 2.0,
                MaterialValueMode::AlphaMulti3 => 3.0,
                _ => 0.0,
            };
            [threshold, normal_blend, mode, strength]
        },
        specular_glare,
        multi_specular_vertex_mode,
        crystal_params: if cube.is_some() {
            [blend, 1.0, 0.0, 0.0]
        } else {
            [0.0; 4]
        },
        diffuse_color: [
            material.diffuse_color[0],
            material.diffuse_color[1],
            material.diffuse_color[2],
            material.opacity.clamp(0.0, 1.0),
        ],
        emissive_color: [
            material.emissive_color[0],
            material.emissive_color[1],
            material.emissive_color[2],
            f32::from(material.has_emission_map()),
        ],
        specular_color: [
            material.specular_color[0],
            material.specular_color[1],
            material.specular_color[2],
            material.roughness,
        ],
        params: [
            f32::from(
                has_table
                    || reflection_catchlight
                        .or(material.base_color_texture)
                        .and_then(|i| model.textures().get(i))
                        .is_some(),
            ),
            material.metalness,
            effective_normal_texture
                .and_then(|index| model.textures().get(index))
                .map(|_| 1.0)
                .unwrap_or(0.0),
            effective_mask_texture
                .and_then(|index| model.textures().get(index))
                .map(|_| 1.0)
                .unwrap_or(0.0),
        ],
        properties: [
            f32::from(has_table),
            f32::from(
                has_table
                    || material
                        .specular_texture
                        .and_then(|i| model.textures().get(i))
                        .is_some(),
            ),
            if material.apply_vertex_color {
                1.0
            } else {
                0.0
            },
            material_legacy_specular_mode(material),
        ],
        render: [
            render_mode_value_for_pass(material, prepared_material),
            material.opacity,
            alpha_mode_value_for_pass(material, prepared_material),
            material.alpha_threshold.clamp(0.0, 1.0),
        ],
        alpha_params: material_alpha_params(material),
        alpha_policy_params: material_alpha_policy_params(prepared_material),
        alpha_composition_params: material_alpha_composition_params(material),
        water_deep_color: {
            let [r, g, b, _] = material_water_deep_color(material);
            [r, g, b, optics.shore_rate]
        },
        water_refraction_color: {
            let [r, g, b, _] = material_water_refraction_color(material);
            [
                r,
                g,
                b,
                if material.water_caustics_texture.is_some() {
                    optics.caustics_power
                } else {
                    0.
                },
            ]
        },
        water_whitecap_color: material_water_whitecap_color(material),
        water_optics: {
            use crate::assets::model::WaterColorMode::*;
            let mode = match optics.color_mode {
                Distance => 0.,
                Depth => 1.,
                WaterDepth => 2.,
            };
            [
                mode,
                optics.depth_rate,
                optics.reflection_power,
                optics.distance_offset,
            ]
        },
        water_wave: [
            optics.wave_time[0],
            optics.wave_time[1],
            optics.second_normal_scale,
            f32::from(second_wave.is_some()),
        ],
        water_wave_scale: optics.wave_scale,
        water_flow: [
            optics.wave_speed[0],
            optics.wave_speed[1],
            f32::from(river),
            optics.sea_wave_scale,
        ],
        skin_optics: [
            f32::from(prepared_material.shader_family == MaterialShaderFamily::Skin),
            material.lip_roughness_scale,
            f32::from(wrinkle_maps.is_some()),
            f32::from(material.decal_color_mode == crate::render::MaterialDecalColorMode::Rgba),
        ],
        whitecap_layers: if whitecap.is_none() {
            [[0.; 4]; 3]
        } else if let Some(foam) = optics.shore_foam {
            [
                [foam.scale, foam.speed, foam.depth_rate, 0.],
                [foam.distortion[0], foam.distortion[1], 0., 2.],
                [0.; 4],
            ]
        } else if let Some(params) = material.river_whitecap {
            let [a, b, c] = params.uv_scales;
            let [sa, sb, sc] = params.scroll_speeds;
            [
                [a[0], a[1], b[0], b[1]],
                [c[0], c[1], params.time_scale, 1.],
                [sa, sb, sc, 0.],
            ]
        } else {
            [[0.; 4]; 3]
        },
        shader_params: material_shader_params(material),
        tile_params: material_tile_params(material),
        toon_sheen_params: material_toon_sheen_params(material),
        toon_params,
        sheen_sphere_params,
        detail_params: material_detail_params(material, prepared_material),
        array_params: arrays,
        tile_lod_params,
        detail_color: material_detail_color(material),
        multi_detail_color: material_multi_detail_color(material),
        shader_diffuse_color: material_shader_diffuse_color(material),
        shader_multi_diffuse_color: material_shader_multi_diffuse_color(material),
        shader_emissive_color: material_shader_emissive_color(material),
        shader_multi_emissive_color: material_shader_multi_emissive_color(material),
        outline_params: material_outline_params(material),
        specular_color_mask: material_specular_color_mask(material),
        surface_params: material_surface_params(material, prepared_material),
        detail_color_uv_scale: material_detail_color_uv_scale(material),
        detail_normal_uv_scale: material_detail_normal_uv_scale(material),
        uv_scroll: material_uv_scroll(material),
        lightshaft_color: material_lightshaft_color(material),
        lightshaft_tex_anim: material_lightshaft_tex_anim(material),
        lightshaft_tex_u: material_lightshaft_tex_u(material),
        lightshaft_tex_v: material_lightshaft_tex_v(material),
        lightshaft_ray: material_lightshaft_ray(material),
        uv_sources0: uv_sources.0,
        uv_sources1: uv_sources.1,
        uv_sources2: uv_sources.2,
        uv_sources3: uv_sources.3,
        uv_scroll_masks0: uv_scroll_masks.0,
        uv_scroll_masks1: uv_scroll_masks.1,
        uv_scroll_masks2: uv_scroll_masks.2,
        uv_scroll_masks3: uv_scroll_masks.3,
        feature_params: material_feature_params(prepared_material),
        shader_types: std::array::from_fn(|i| packed_type(types[i / 3])[i % 3]),
        organic_type: {
            let mut row = packed_type(types[organic_index]);
            if prepared_material.shader_family == MaterialShaderFamily::Skin {
                row[2][2] = organic_index as f32; // P56 is only used for hair.
            }
            row
        },
        family_params: material_family_params(material),
        secondary_map_params: material_secondary_map_params(material, model, prepared_material),
        draw_role_params: role_params,
        debug_color: draw_role_debug_color(draw_role),
        unsupported_color: unsupported_inputs_diagnostic_color(prepared_material),
        character_skin: character_channels.skin,
        character_lip: character_channels.lip,
        character_main: character_channels.main,
        character_mesh: character_channels.mesh,
        character_left_iris: character_channels.left_iris,
        character_right_iris: character_channels.right_iris,
        character_option: character_channels.option,
        character_decal: character_channels.decal,
        character_decal_uv: character_channels.decal_uv,
        character_params: character_channels.params,
        uv_scale_a: uv_scales.0,
        uv_scale_b: uv_scales.1,
        uv_scale_c: uv_scales.2,
        iris_white_eye: iris_params.0,
        iris_ring_color: iris_params.1,
        iris_ring_a: iris_params.2,
        iris_ring_b: iris_params.3,
        underlay_tint: underlay.map_or([0.; 4], |(_, [r, g, b, _])| [r, g, b, 1.]),
        character_subshader: material_character_subshader_params(
            material,
            prepared_material,
            scroll_catchlight.is_some(),
            reflection_catchlight.is_some(),
        ),
        scroll_slot0: material_character_scroll_slot(material.character_scroll_slot0),
        scroll_slot1: material_character_scroll_slot(material.character_scroll_slot1),
    };
    let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("model material uniform"),
        contents: &uniform.pack(profile),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let (base_color_key, base_color_label) = reflection_catchlight
        .or(material.base_color_texture)
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            let label = format!("model texture {}", texture.path);
            if reflection_catchlight.is_some() {
                (
                    MaterialTextureKey::Mipped {
                        index,
                        semantic: RgbaMipSemantic::SrgbColor,
                    },
                    label,
                )
            } else {
                (
                    MaterialTextureKey::Mipped {
                        index,
                        semantic: mip_semantic_for_color_space(
                            prepared_material.texture_sampling.base_color.color_space,
                        ),
                    },
                    label,
                )
            }
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [255, 255, 255, 255],
                    semantic: RgbaMipSemantic::SrgbColor,
                },
                "model white texture".to_string(),
            )
        });
    let (mask_key, mask_label) = effective_mask_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Mipped {
                    index,
                    semantic: RgbaMipSemantic::LinearData,
                },
                format!("model mask texture {}", texture.path),
            )
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [255, 128, 0, 255],
                    semantic: RgbaMipSemantic::LinearData,
                },
                "model neutral mask texture".to_string(),
            )
        });
    let (emissive_key, emissive_label) = material
        .emissive_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            let label = format!("model emissive texture {}", texture.path);
            {
                (
                    MaterialTextureKey::Mipped {
                        index,
                        semantic: mip_semantic_for_color_space(
                            prepared_material.texture_sampling.emissive.color_space,
                        ),
                    },
                    label,
                )
            }
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [0, 0, 0, 255],
                    semantic: RgbaMipSemantic::SrgbColor,
                },
                "model black emissive texture".to_string(),
            )
        });
    let (normal_key, normal_label) = effective_normal_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Mipped {
                    index,
                    semantic: RgbaMipSemantic::PackedNormalRg,
                },
                format!("model normal texture {}", texture.path),
            )
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [128, 128, 255, 255],
                    semantic: RgbaMipSemantic::PackedNormalRg,
                },
                "model flat normal texture".to_string(),
            )
        });
    let (specular_key, specular_label) = material
        .specular_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            let label = format!("model specular texture {}", texture.path);
            {
                (
                    MaterialTextureKey::Mipped {
                        index,
                        semantic: mip_semantic_for_color_space(
                            prepared_material.texture_sampling.specular.color_space,
                        ),
                    },
                    label,
                )
            }
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: if has_table {
                        [0, 0, 0, 255]
                    } else {
                        [
                            unorm_byte(material.specular_color[0]),
                            unorm_byte(material.specular_color[1]),
                            unorm_byte(material.specular_color[2]),
                            255,
                        ]
                    },
                    semantic: RgbaMipSemantic::LinearData,
                },
                "model neutral specular texture".to_string(),
            )
        });
    let uses_secondary_maps = prepared_material.feature_flags.uses_secondary_maps;
    let [secondary_color, secondary_normal, secondary_specular] = match kind {
        K::EnvironmentBg(bg) => bg.secondary,
        K::Optical(T::Water { .. }) => [None, second_wave, None],
        _ => [material.secondary_base_color_texture, None, None],
    };
    let secondary_format = texture_format_for_color_space(
        prepared_material
            .texture_sampling
            .secondary_base_color
            .color_space,
    );
    let (secondary_color_key, secondary_color_label) = secondary_color
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Rgba {
                    index,
                    format: secondary_format,
                },
                format!("model secondary color texture {}", texture.path),
            )
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::RgbaFallback {
                    rgba: if uses_secondary_maps {
                        [255, 255, 255, 255]
                    } else {
                        [0, 255, 255, 255]
                    },
                    format: secondary_format,
                },
                "model neutral secondary color texture".to_string(),
            )
        });
    // bgcrestchange PS samples ColorMap1 at map2 UV and blends it over ColorMap0.
    let secondary_color_key =
        housing_crest.map_or(secondary_color_key, |index| MaterialTextureKey::Mipped {
            index,
            semantic: RgbaMipSemantic::SrgbColor,
        });
    let (decal_key, decal_label) = material
        .character_colors
        .as_ref()
        .and_then(|c| c.decal_texture)
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Mipped {
                    index,
                    semantic: if prepared_material.shader_family == MaterialShaderFamily::Skin
                        && material.decal_color_mode != crate::render::MaterialDecalColorMode::Rgba
                    {
                        RgbaMipSemantic::LinearData
                    } else {
                        RgbaMipSemantic::SrgbColor
                    },
                },
                format!("model face decal texture {}", texture.path),
            )
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [0; 4],
                    semantic: RgbaMipSemantic::SrgbColor,
                },
                "model transparent face decal texture".to_string(),
            )
        });
    let decal_texture = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        decal_key,
        &decal_label,
    );
    let face_view = decal_texture.create_view(&Default::default());
    let decal_texture_view = decal_texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let [linear_repeat, linear_clamp] = samplers;
    let base_sampler = match prepared_material.texture_sampling.base_color.address_mode {
        PreparedTextureAddressMode::Repeat => linear_repeat,
        PreparedTextureAddressMode::ClampToEdge | PreparedTextureAddressMode::Clip => linear_clamp,
    };

    use MaterialBinding::{Buffer, Sampler, Texture};
    let mut bindings = Vec::new();
    for &binding in profile.bindings() {
        let mut data = |index: Option<usize>, semantic: Option<RgbaMipSemantic>, neutral| {
            let format = wgpu::TextureFormat::Rgba8Unorm;
            let key = match (index.filter(|i| *i < model.textures().len()), semantic) {
                (Some(index), Some(semantic)) => MaterialTextureKey::Mipped { index, semantic },
                (Some(index), None) => MaterialTextureKey::Rgba { index, format },
                (None, _) => MaterialTextureKey::RgbaFallback {
                    rgba: neutral,
                    format,
                },
            };
            Texture(
                cached_material_texture(
                    device,
                    queue,
                    model.textures(),
                    texture_cache,
                    key,
                    "family texture",
                )
                .create_view(&Default::default()),
            )
        };
        let black = [0, 0, 0, 255];
        let flat = [128, 128, 255, 255];
        let resource = match binding {
            0 => Buffer(uniform_buffer.clone()),
            1 | 34 => Texture(
                cached_material_texture(
                    device,
                    queue,
                    model.textures(),
                    texture_cache,
                    base_color_key,
                    &base_color_label,
                )
                .create_view(&wgpu::TextureViewDescriptor::default()),
            ),
            2 => Texture(
                cached_material_texture(
                    device,
                    queue,
                    model.textures(),
                    texture_cache,
                    normal_key,
                    &normal_label,
                )
                .create_view(&wgpu::TextureViewDescriptor::default()),
            ),
            3 => Texture(
                cached_material_texture(
                    device,
                    queue,
                    model.textures(),
                    texture_cache,
                    mask_key,
                    &mask_label,
                )
                .create_view(&wgpu::TextureViewDescriptor::default()),
            ),
            4 => Texture(
                cached_material_texture(
                    device,
                    queue,
                    model.textures(),
                    texture_cache,
                    emissive_key,
                    &emissive_label,
                )
                .create_view(&wgpu::TextureViewDescriptor::default()),
            ),
            5 => Texture(
                cached_material_texture(
                    device,
                    queue,
                    model.textures(),
                    texture_cache,
                    specular_key,
                    &specular_label,
                )
                .create_view(&wgpu::TextureViewDescriptor::default()),
            ),
            6 | 33 => Texture(
                cached_material_texture(
                    device,
                    queue,
                    model.textures(),
                    texture_cache,
                    secondary_color_key,
                    &secondary_color_label,
                )
                .create_view(&wgpu::TextureViewDescriptor::default()),
            ),
            7 => data(secondary_normal, None, flat),
            8 => data(secondary_specular, None, black),
            9 => Texture(face_view.clone()),
            10 => data(pbr.and_then(|p| p.multi_map), None, black),
            11 | 12 | 15 | 32 | 35 | 36 => {
                use RgbaMipSemantic::*;
                let maps = &material.texture_arrays;
                let (index, semantic, rgba) = match binding {
                    11 => (maps.tile_normal, PackedNormalRg, flat),
                    35 => (maps.tile_orb, LinearData, [255, 128, 255, 255]),
                    12 => (maps.detail_diffuse, LinearData, [128, 128, 128, 255]),
                    36 => (maps.detail_normal, PackedNormalRg, flat),
                    _ => (sphere.map(|(i, _)| i), LinearData, black),
                };
                let key = index
                    .filter(|&i| {
                        model
                            .textures()
                            .get(i)
                            .is_some_and(texture_array_layout_is_valid)
                    })
                    .map_or(
                        MaterialTextureKey::MippedFallback { rgba, semantic },
                        |index| MaterialTextureKey::Array { index, semantic },
                    );
                Texture(
                    cached_material_texture(
                        device,
                        queue,
                        model.textures(),
                        texture_cache,
                        key,
                        "material array",
                    )
                    .create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2Array),
                        ..Default::default()
                    }),
                )
            }
            13 => Buffer(texture_cache.index_buffer(device, model.textures(), material.index_texture)),
            14 => Texture(
                cached_material_texture(
                    device,
                    queue,
                    model.textures(),
                    texture_cache,
                    MaterialTextureKey::EnvironmentCube { index: cube },
                    "model environment cube",
                )
                .create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::Cube),
                    ..Default::default()
                }),
            ),
            16 => Buffer(crest_buffer.clone()),
            17 => Buffer(table_buffer.as_ref().unwrap().clone()),
            18 => Sampler(linear_repeat.clone()),
            19 => Sampler(linear_clamp.clone()),
            22 => Sampler(base_sampler.clone()),
            23 => data(
                underlay.map(|v| v.0[0]),
                Some(RgbaMipSemantic::LinearData),
                black,
            ),
            24 => data(
                underlay.map(|v| v.0[1]),
                Some(RgbaMipSemantic::PackedNormalRg),
                flat,
            ),
            25 => data(underlay.map(|v| v.0[2]), None, black),
            26 => data(wrinkle_maps.map(|v| v.0), None, flat),
            27 => data(wrinkle_maps.map(|v| v.1), None, black),
            28 => data(whitecap, Some(RgbaMipSemantic::LinearData), black),
            29 => data(toon_ramp, None, black),
            30 => data(scroll_catchlight, Some(RgbaMipSemantic::SrgbColor), black),
            31 => data(None, None, black),
            _ => unreachable!(),
        };
        bindings.push((binding, resource));
    }
    let material_bind_group = MaterialBindings::new(
        device,
        layout,
        profile.bindings().contains(&31),
        material_slot,
        profile,
        uniform_buffer,
        has_table.then_some(table_buffer).flatten(),
        uniform,
        bindings,
    );
    let overlay_bind_group = overlay_cache
        .entry(decal_key)
        .or_insert_with(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("model surface overlay bind group"),
                layout: overlay_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: overlay_uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&decal_texture_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(linear_clamp),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: overlay_uniform.as_entire_binding(),
                    },
                ],
            })
        })
        .clone();
    (material_bind_group, overlay_bind_group)
}

pub(crate) fn create_sampler_for_sampling(
    device: &wgpu::Device,
    label: &'static str,
    sampling: PreparedTextureSampling,
) -> wgpu::Sampler {
    device.create_sampler(&sampler_descriptor_for_sampling(label, sampling))
}

pub(crate) fn sampler_descriptor_for_sampling(
    label: &'static str,
    sampling: PreparedTextureSampling,
) -> wgpu::SamplerDescriptor<'static> {
    let address_mode = sampler_address_mode(sampling.address_mode);
    let filter_mode = sampler_filter_mode(sampling.filter);
    wgpu::SamplerDescriptor {
        label: Some(label),
        address_mode_u: address_mode,
        address_mode_v: address_mode,
        address_mode_w: address_mode,
        mag_filter: filter_mode,
        min_filter: filter_mode,
        mipmap_filter: match sampling.filter {
            PreparedTextureFilter::Linear => wgpu::MipmapFilterMode::Linear,
            PreparedTextureFilter::Nearest => wgpu::MipmapFilterMode::Nearest,
        },
        ..Default::default()
    }
}

pub(crate) fn sampler_address_mode(address_mode: PreparedTextureAddressMode) -> wgpu::AddressMode {
    match address_mode {
        PreparedTextureAddressMode::Repeat => wgpu::AddressMode::Repeat,
        PreparedTextureAddressMode::ClampToEdge | PreparedTextureAddressMode::Clip => {
            wgpu::AddressMode::ClampToEdge
        }
    }
}

pub(crate) fn sampler_filter_mode(filter: PreparedTextureFilter) -> wgpu::FilterMode {
    match filter {
        PreparedTextureFilter::Linear => wgpu::FilterMode::Linear,
        PreparedTextureFilter::Nearest => wgpu::FilterMode::Nearest,
    }
}

include!(concat!(env!("OUT_DIR"), "/uniforms.rs"));

// CPU inputs for generated family packers. Never uploaded as a block.
#[derive(Clone, Copy)]
struct MaterialValues {
    pub(crate) bg_alpha_multi: [f32; 4],
    pub(crate) specular_glare: [f32; 4],
    pub(crate) multi_specular_vertex_mode: [f32; 4],
    pub(crate) crystal_params: [f32; 4],
    pub(crate) diffuse_color: [f32; 4],
    pub(crate) emissive_color: [f32; 4],
    pub(crate) specular_color: [f32; 4],
    pub(crate) params: [f32; 4],
    pub(crate) properties: [f32; 4],
    pub(crate) render: [f32; 4],
    pub(crate) alpha_params: [f32; 4],
    pub(crate) alpha_policy_params: [f32; 4],
    pub(crate) alpha_composition_params: [f32; 4],
    pub(crate) water_deep_color: [f32; 4],
    pub(crate) water_refraction_color: [f32; 4],
    pub(crate) water_whitecap_color: [f32; 4],
    pub(crate) water_optics: [f32; 4],
    pub(crate) water_wave: [f32; 4],
    pub(crate) water_wave_scale: [f32; 4],
    pub(crate) water_flow: [f32; 4],
    pub(crate) skin_optics: [f32; 4],
    pub(crate) whitecap_layers: [[f32; 4]; 3],
    pub(crate) shader_params: [f32; 4],
    pub(crate) tile_params: [f32; 4],
    pub(crate) toon_sheen_params: [f32; 4],
    pub(crate) toon_params: [f32; 4],
    pub(crate) sheen_sphere_params: [f32; 4],
    pub(crate) detail_params: [f32; 4],
    pub(crate) array_params: [f32; 4],
    pub(crate) tile_lod_params: [f32; 4],
    pub(crate) detail_color: [f32; 4],
    pub(crate) multi_detail_color: [f32; 4],
    pub(crate) shader_diffuse_color: [f32; 4],
    pub(crate) shader_multi_diffuse_color: [f32; 4],
    pub(crate) shader_emissive_color: [f32; 4],
    pub(crate) shader_multi_emissive_color: [f32; 4],
    pub(crate) outline_params: [f32; 4],
    pub(crate) specular_color_mask: [f32; 4],
    pub(crate) surface_params: [f32; 4],
    pub(crate) detail_color_uv_scale: [f32; 4],
    pub(crate) detail_normal_uv_scale: [f32; 4],
    pub(crate) uv_scroll: [f32; 4],
    pub(crate) lightshaft_color: [f32; 4],
    pub(crate) lightshaft_tex_anim: [f32; 4],
    pub(crate) lightshaft_tex_u: [f32; 4],
    pub(crate) lightshaft_tex_v: [f32; 4],
    pub(crate) lightshaft_ray: [f32; 4],
    pub(crate) uv_sources0: [f32; 4],
    pub(crate) uv_sources1: [f32; 4],
    pub(crate) uv_sources2: [f32; 4],
    pub(crate) uv_sources3: [f32; 4],
    pub(crate) uv_scroll_masks0: [f32; 4],
    pub(crate) uv_scroll_masks1: [f32; 4],
    pub(crate) uv_scroll_masks2: [f32; 4],
    pub(crate) uv_scroll_masks3: [f32; 4],
    pub(crate) feature_params: [f32; 4],
    shader_types: [[f32; 4]; 96],
    organic_type: [[f32; 4]; 3],
    pub(crate) family_params: [f32; 4],
    pub(crate) secondary_map_params: [f32; 4],
    pub(crate) draw_role_params: [f32; 4],
    pub(crate) debug_color: [f32; 4],
    pub(crate) unsupported_color: [f32; 4],
    // 角色颜色通道（尾部 16 字节对齐区）：RGB 为 squared RGB 线性色，W 为
    // 激活/强度标记；无 character_colors 的材质全零，WGSL 分支不激活，
    // 对武器/装备渲染零影响。面妆贴图在 group(3) 与 Aura 共用采样槽。
    pub(crate) character_skin: [f32; 4],
    pub(crate) character_lip: [f32; 4],
    pub(crate) character_main: [f32; 4],
    pub(crate) character_mesh: [f32; 4],
    pub(crate) character_left_iris: [f32; 4],
    pub(crate) character_right_iris: [f32; 4],
    pub(crate) character_option: [f32; 4],
    pub(crate) character_decal: [f32; 4],
    pub(crate) character_decal_uv: [f32; 4],
    pub(crate) character_params: [f32; 4],
    // bg 域逐贴图 UV 缩放（仅 Bg 家族非 1）：color/normal/specular 各 map0.xy+map1.xy。
    pub(crate) uv_scale_a: [f32; 4],
    pub(crate) uv_scale_b: [f32; 4],
    pub(crate) uv_scale_c: [f32; 4],
    // iris.shpk 专用（仅 Iris 家族非零）：眼白/环色/环带参数与每侧 limbal 强度。
    pub(crate) iris_white_eye: [f32; 4],
    pub(crate) iris_ring_color: [f32; 4],
    pub(crate) iris_ring_a: [f32; 4],
    pub(crate) iris_ring_b: [f32; 4],
    pub(crate) fog_color: [f32; 4],
    pub(crate) bg_noise_range: [f32; 4],
    pub(crate) bg_env_modes: [f32; 4],
    pub(crate) fog_layer_color: [f32; 4],
    pub(crate) fog_layer_depth: [f32; 4],
    pub(crate) fog_layer_scroll: [f32; 4],
    pub(crate) fog_params: [f32; 4],
    pub(crate) cloth_params: [f32; 4],
    pub(crate) glass_optics: [f32; 4],
    pub(crate) movement_shaft: [f32; 4],
    pub(crate) detail_color_strength: [f32; 4],
    // x: subshader id (1=transparency, 2=stockings, 3=scroll, 4=reflection, 5=tattoo, 6=occlusion),
    // y: variant/mode (scroll variant / tattoo DecalColorMode / reflection catchlight present),
    // z: scroll catchlight present, w: reserved.
    pub(crate) underlay_tint: [f32; 4],
    pub(crate) character_subshader: [f32; 4],
    pub(crate) scroll_slot0: [f32; 4],
    pub(crate) scroll_slot1: [f32; 4],
}
