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
enum MaterialStorageKey {
    Diffuse { ramp: Option<usize>, crest: Option<usize> },
    Sphere(usize),
}

pub(crate) struct MaterialBindings {
    pub(crate) group: wgpu::BindGroup,
    sources: Option<Box<[MaterialBinding; 34]>>,
    dissolve_slots: [u32; 2],
    pub(crate) separate_aura: bool,
}

impl MaterialBindings {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        dissolve_slots: [u32; 2],
        separate_aura: bool,
        bindings: [MaterialBinding; 34],
    ) -> Self {
        let entries: [_; 34] = std::array::from_fn(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: bindings[i].resource(),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("weapon material bind group"),
            layout,
            entries: &entries,
        });
        let retain = separate_aura
            || (!super::super::context::supports_hardware_sampling(&device.limits())
                && dissolve_slots != [0; 2]);
        Self {
            group,
            sources: retain.then(|| Box::new(bindings)),
            dissolve_slots,
            separate_aura,
        }
    }

    pub(crate) fn samples_noise(&self) -> bool {
        self.dissolve_slots[0] != 0
    }

    pub(crate) fn can_bind_dissolve(&self) -> bool {
        self.dissolve_slots != [0; 2] && self.sources.is_some()
    }

    pub(crate) fn bind_effects(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        dissolve: Option<(&[wgpu::TextureView; 2], &wgpu::Sampler)>,
        aura: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        let bindings = self
            .sources
            .as_ref()
            .expect("vacant material array bindings");
        let mut entries: [_; 34] = std::array::from_fn(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: bindings[i].resource(),
        });
        if let Some(view) = aura {
            entries[15].resource = wgpu::BindingResource::TextureView(view);
        }
        if let Some((views, sampler)) = dissolve {
            for (source, slot) in self.dissolve_slots.into_iter().enumerate() {
                let (image, filtering) = match slot {
                    1 => (17, 29), // tile atlas
                    2 => (18, 30), // detail atlas
                    3 => (16, 28), // debug multi-map
                    _ => continue,
                };
                entries[image].resource = wgpu::BindingResource::TextureView(&views[source]);
                entries[filtering].resource = wgpu::BindingResource::Sampler(sampler);
            }
        }
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("material with ModelSkin texture bindings"),
            layout,
            entries: &entries,
        })
    }
}

pub(crate) fn create_material_bind_groups<M: ModelRenderData + ?Sized>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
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

    // Pair related atlases horizontally to stay below common WebGPU per-stage texture limits.
    let mut atlas = |first, second, kind, label| {
        let pair = model_texture_pair_for_kinds(model, first, second);
        cached_material_texture(device, queue, model.textures(), &mut texture_cache,
            MaterialTextureKey::Atlas { pair, kind }, label).create_view(&Default::default())
    };
    let tile_array_pair_view = atlas(ModelTextureKind::TileNormalArray, ModelTextureKind::TileOrbArray,
        AtlasKind::Tile, "weapon tile array pair");
    let detail_array_pair_view = atlas(ModelTextureKind::DetailDiffuseArray, ModelTextureKind::DetailNormalArray,
        AtlasKind::Detail, "weapon detail array pair");
    let mut material_storage_buffers = HashMap::new();
    let neutral_colorset = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("neutral ColorTable diffuse storage"),
        contents: bytemuck::cast_slice(&[1u32, 1, 0x3c003c00, 0x3c003c00]),
        usage: wgpu::BufferUsages::STORAGE,
    });
    let overlay_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("weapon default surface overlay uniform"),
        contents: bytemuck::bytes_of(&SurfaceOverlayUniform {
            aura_params: [[0.0; 4]; 16],
        }),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let (materials, overlays) = draw_batches
        .iter()
        .map(|batch| {
            let fallback = fallback_material();
            let material = model
                .materials()
                .get(batch.material_slot)
                .unwrap_or(&fallback);
            create_material_bind_group(
                device,
                queue,
                layout,
                overlay_layout,
                &overlay_uniform,
                material,
                model,
                batch.prepared_material,
                batch.draw_role,
                &tile_array_pair_view,
                &detail_array_pair_view,
                &mut texture_cache,
                &mut material_storage_buffers,
                &neutral_colorset,
            )
        })
        .unzip();
    (materials, overlays, texture_cache.finish(), caustics)
}

fn create_material_bind_group<M: ModelRenderData + ?Sized>(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    overlay_layout: &wgpu::BindGroupLayout,
    overlay_uniform: &wgpu::Buffer,
    material: &ModelMaterial,
    model: &M,
    prepared_material: PreparedMaterial,
    draw_role: ModelMeshDrawRole,
    tile_array_pair_view: &wgpu::TextureView,
    detail_array_pair_view: &wgpu::TextureView,
    texture_cache: &mut MaterialTextureCache,
    material_storage_buffers: &mut HashMap<MaterialStorageKey, wgpu::Buffer>,
    neutral_colorset: &wgpu::Buffer,
) -> (MaterialBindings, wgpu::BindGroup) {
    let wrinkle_maps = material
        .secondary_normal_texture
        .zip(material.wrinkle_mask_texture)
        .filter(|&(normal, mask)| {
            prepared_material.shader_family == MaterialShaderFamily::Skin
                && model.textures().get(normal).is_some()
                && model.textures().get(mask).is_some()
        });
    let effective_mask_texture = effective_mask_texture(material);
    let effective_normal_texture = effective_normal_texture(material, prepared_material);
    let water = prepared_material.shader_family == MaterialShaderFamily::Water;
    let river = material.shader_package_name.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("river.shpk"));
    let optics = material.water_optics.unwrap_or_else(|| crate::assets::model::WaterOptics::package_default(river));
    // Both packages can use the vacant linear mask binding for foam.
    let whitecap = material.water_whitecap_texture.filter(|&i| {
        water && (material.river_whitecap.is_some() || optics.shore_foam.is_some())
            && model.textures().get(i).is_some() && effective_mask_texture.is_none()
    });
    let second_wave = water.then_some(material.water_wave1_texture).flatten()
        .filter(|&i| model.textures().get(i).is_some());
    let uv_sources = material_uv_source_params(prepared_material);
    let uv_scroll_masks = material_uv_scroll_mask_params(prepared_material);
    let sheen_sphere_params = material_sheen_sphere_params(material, prepared_material);
    let mut character_channels = material_character_color_channels(material);
    // Skin face paint can occupy the otherwise unused ColorTable diffuse slot,
    // leaving the fragment stage within WebGPU's 16-texture limit with Aura.
    let material_face_decal = character_channels.decal_uv[3] > 0.0
        && material.colorset_diffuse_texture.is_none();
    if material_face_decal {
        character_channels.decal_uv[3] = 2.0;
    }
    let colorset_params = material_colorset_params(material, model);
    let colorset = material.colorset_diffuse_texture.and_then(|index| {
        model.textures().get(index).map(|texture| (index, texture))
    });
    // Only the AB ramp reads this slot as an unfiltered texture. Keep exactly
    // the same RGBA16F words in storage when another sampled view can use it.
    let storage_colorset = !material_face_decal
        && (colorset_params[0] == 0.0 || colorset.is_some_and(|(_, texture)| {
            let bytes = 8 + u64::from(texture.width) * u64::from(texture.height) * 8;
            texture.width >= 2 && texture.height != 0 && bytes <= device.limits().max_storage_buffer_binding_size
        }));
    // Stockings PS1 has no sphere lookup. A stored AB ramp also frees binding
    // 15. Keep the three maps atomic and never borrow a face or tail material.
    let underlay = if prepared_material.shader_family == MaterialShaderFamily::CharacterStockings
        && storage_colorset && material.multi_map_texture.is_none()
        && !prepared_material.feature_flags.uses_secondary_maps
    {
        model.materials().iter().find_map(|body| {
            if body.shader_package_name.as_deref() != Some("skin.shpk")
                || !body.path.as_deref()?.contains("/obj/body/") {
                return None;
            }
            let maps = [body.base_color_texture?, body.normal_texture?, body.mask_texture?];
            maps.iter().all(|&i| model.textures().get(i).is_some())
                .then_some((maps, body.shader_diffuse_color))
        })
    } else {
        None
    };
    let crest = material.crest_texture.filter(|&i| model.textures().get(i).is_some());
    let housing_crest = crest.filter(|_| material.shader_package_name.as_deref() == Some("bgcrestchange.shpk"));
    let stored_ramp = colorset.filter(|_| storage_colorset && colorset_params[0] != 0.0);
    let ramp_bytes = stored_ramp.map_or(16, |(_, t)| 8 + u64::from(t.width) * u64::from(t.height) * 8);
    let equipment_crest = crest.filter(|&index| {
        let t = &model.textures()[index];
        housing_crest.is_none() && t.width > 0 && t.height > 0
            && t.rgba.len() == usize::from(t.width) * usize::from(t.height) * 4
            && ramp_bytes + crest_storage_size(t) <= device.limits().max_storage_buffer_binding_size
    });
    let mut role_params = draw_role_params(draw_role);
    if housing_crest.is_some() || equipment_crest.is_some() {
        role_params[1] = 0.;
        role_params[3] = if housing_crest.is_some() { 2. } else { 1. };
    }
    let colorset_buffer = if stored_ramp.is_some() || equipment_crest.is_some() {
        let key = MaterialStorageKey::Diffuse { ramp: stored_ramp.map(|(i, _)| i), crest: equipment_crest };
        material_storage_buffers.entry(key).or_insert_with(|| {
            let (width, height, pixels) = float_ramp_bytes(stored_ramp.map(|(_, t)| t), [1.; 4]);
            let mut bytes = Vec::with_capacity(8 + pixels.len());
            bytes.extend_from_slice(&width.to_le_bytes());
            bytes.extend_from_slice(&height.to_le_bytes());
            bytes.extend_from_slice(&pixels);
            if let Some(index) = equipment_crest {
                append_crest_storage(&mut bytes, &model.textures()[index]);
            }
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("material diffuse AB ramp and equipment crest"),
                contents: &bytes,
                usage: wgpu::BufferUsages::STORAGE,
            })
        }).clone()
    } else {
        neutral_colorset.clone()
    };
    let iris_params = material_iris_params(material, prepared_material);
    let arrays = material_array_params(prepared_material);
    let toon_ramp = material.toon_ramp_texture.filter(|&i| material.toon_bands == 0 && model.textures().get(i).is_some());
    let scroll_catchlight = (prepared_material.shader_family == MaterialShaderFamily::CharacterScroll)
        .then_some(material.catchlight_texture)
        .flatten()
        .filter(|&i| model.textures().get(i).is_some());
    let reflection_catchlight = (prepared_material.shader_family == MaterialShaderFamily::CharacterReflection)
        .then_some(material.catchlight_texture.or(material.base_color_texture))
        .flatten()
        .filter(|&i| model.textures().get(i).is_some());
    let wrinkle_mask = wrinkle_maps.map(|(_, mask)| mask);
    let multi_map_index = wrinkle_mask
        .or(toon_ramp)
        .or(scroll_catchlight)
        .or(material.multi_map_texture);
    let has_multi_map = material
        .multi_map_texture
        .and_then(|i| model.textures().get(i))
        .is_some();
    let free_multi_slot = underlay.is_none() && wrinkle_mask.is_none()
        && !has_multi_map
        && toon_ramp.is_none()
        && scroll_catchlight.is_none();
    let mut toon_params = material_toon_params(material, prepared_material);
    if toon_ramp.is_some() { toon_params[3] = -1.; }
    let noise_slot = if arrays[2] < 0.5 { 1 } else if free_multi_slot { 3 } else { 0 };
    let distortion_slot = if arrays[3] < 0.5 { 2 } else if free_multi_slot && noise_slot != 3 { 3 } else { 0 };
    // One shared RGBA8 buffer per original sphere array. Manual bilinear sampling
    // leaves both the 16 sampled-texture budget and the dissolve slots intact.
    let sphere = material
        .texture_arrays
        .sphere_map
        .and_then(|i| model.textures().get(i).map(|t| (i, t)))
        .filter(|(_, t)| {
            t.kind == ModelTextureKind::SphereMapArray
                && texture_array_layout_is_valid(t)
                && t.rgba.len() as u64 <= device.limits().max_storage_buffer_binding_size
        });
    let sphere_buffer = if let Some((index, texture)) = sphere {
        material_storage_buffers
            .entry(MaterialStorageKey::Sphere(index))
            .or_insert_with(|| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("character sphere map RGBA8 layers"),
                    contents: &texture.rgba,
                    usage: wgpu::BufferUsages::STORAGE,
                })
            })
            .clone()
    } else {
        neutral_colorset.clone()
    };
    let cube = material.environment_texture.filter(|&i| {
        prepared_material.shader_family == MaterialShaderFamily::Crystal
            && model.textures().get(i).is_some_and(ModelTexture::has_valid_cube)
    });
    let uv_scales = if cube.is_some() {
        // crystal PS derives base and specular UVs from the already scaled normal UV.
        let n = material.normal_uv_scale;
        let c = material.color_uv_scale;
        let s = material.specular_uv_scale;
        ([n[0] * c[0], n[1] * c[1], 1., 1.], n, [n[0] * s[0], n[1] * s[1], 1., 1.])
    } else {
        material_uv_scales(material, prepared_material)
    };
    let cube_view = cached_material_texture(
        device, queue, model.textures(), texture_cache,
        MaterialTextureKey::EnvironmentCube { index: cube }, "model environment cube",
    ).create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::Cube),
        ..Default::default()
    });
    let default_fog = crate::assets::model::VerticalFogMaterial::default();
    let fog = material.vertical_fog.as_ref().unwrap_or(&default_fog);
    let fog_range = fog.radial_fade.unwrap_or_default();
    let fog_flags = u32::from(fog.vertex_alpha) | (u32::from(fog.radial_fade.is_some()) << 1);
    let (bg_specular_glare, multi_specular_vertex_mode) =
        material_specular_and_vertex_params(material, prepared_material.shader_family);
    let uniform = MaterialUniform {
        dissolve_slots: [
            noise_slot, distortion_slot, u32::from(has_multi_map), u32::from(storage_colorset),
        ],
        cloth_params: [
            sphere.map_or(0., |(_, t)| f32::from(t.array_size)),
            f32::from(prepared_material.shader_family.has_cloth_lighting()),
            f32::from(prepared_material.shader_family == MaterialShaderFamily::Iris),
            sphere.map_or(0., |(_, t)| f32::from(t.width)),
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
            match material.shader_package_name.as_deref() { Some("bgprop.shpk") => 2., Some("bg.shpk") => 1., _ => 0. },
            f32::from(material.lightshaft_type == crate::render::MaterialLightShaftType::Type1),
            f32::from(material.mask_texture.is_some()),
        ],
        fog_layer_color: fog.layer_color,
        fog_layer_depth: [fog.layer_depth, fog.layer_spread, fog.layer_density, fog.color_falloff],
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
        bg_specular_glare,
        multi_specular_vertex_mode,
        crystal_params: if cube.is_some() {
            [material.crystal_env_blend, 1.0, 0.0, 0.0]
        } else { [0.0; 4] },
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
            material
                .emissive_texture
                .and_then(|index| model.textures().get(index))
                .map(|_| 1.0)
                .unwrap_or(0.0),
        ],
        specular_color: [
            material.specular_color[0],
            material.specular_color[1],
            material.specular_color[2],
            material.roughness,
        ],
        params: [
            reflection_catchlight
                .or(material.base_color_texture)
                .and_then(|index| model.textures().get(index))
                .map(|_| 1.0)
                .unwrap_or(0.0),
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
            material
                .material_properties_texture
                .and_then(|index| model.textures().get(index))
                .map(|_| 1.0)
                .unwrap_or(0.0),
            material
                .specular_texture
                .and_then(|index| model.textures().get(index))
                .map(|_| 1.0)
                .unwrap_or(0.0),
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
            let mode = match optics.color_mode { Distance => 0., Depth => 1., WaterDepth => 2. };
            [mode, optics.depth_rate, optics.reflection_power, optics.distance_offset]
        },
        water_wave: [optics.wave_time[0], optics.wave_time[1], optics.second_normal_scale, f32::from(second_wave.is_some())],
        water_wave_scale: optics.wave_scale,
        water_flow: [optics.wave_speed[0], optics.wave_speed[1], f32::from(river), optics.sea_wave_scale],
        skin_optics: [
            // Negative distinguishes a skin underlay even when its tint is black.
            if underlay.is_some() { -1. } else {
                f32::from(prepared_material.shader_family == MaterialShaderFamily::Skin)
            },
            material.lip_roughness_scale,
            f32::from(wrinkle_maps.is_some()),
            f32::from(material.decal_color_mode == crate::render::MaterialDecalColorMode::Rgba),
        ],
        whitecap_layers: if whitecap.is_none() {
            [[0.; 4]; 3]
        } else if let Some(foam) = optics.shore_foam {
            [[foam.scale, foam.speed, foam.depth_rate, 0.], [foam.distortion[0], foam.distortion[1], 0., 2.], [0.; 4]]
        } else if let Some(params) = material.river_whitecap {
            let [a, b, c] = params.uv_scales;
            let [sa, sb, sc] = params.scroll_speeds;
            [[a[0], a[1], b[0], b[1]], [c[0], c[1], params.time_scale, 1.], [sa, sb, sc, 0.]]
        } else {
            [[0.; 4]; 3]
        },
        extra_properties: material_extra_texture_flags(material, model, prepared_material),
        shader_params: material_shader_params(material),
        tile_params: material_tile_params(material),
        toon_sheen_params: material_toon_sheen_params(material),
        toon_params,
        sheen_sphere_params,
        detail_params: material_detail_params(material, prepared_material),
        array_params: arrays,
        tile_lod_params: material_tile_lod_params(material, model, prepared_material),
        colorset_params,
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
        character_subshader: if let Some((_, [r, g, b, _])) = underlay {
            [2., r, g, b]
        } else {
            material_character_subshader_params(
                material,
                prepared_material,
                scroll_catchlight.is_some(),
                reflection_catchlight.is_some(),
            )
        },
        scroll_slot0: material_character_scroll_slot(material.character_scroll_slot0),
        scroll_slot1: material_character_scroll_slot(material.character_scroll_slot1),
    };
    let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("weapon material uniform"),
        contents: bytemuck::bytes_of(&uniform),
        usage: wgpu::BufferUsages::UNIFORM,
    });

    let (base_color_key, base_color_label) = reflection_catchlight
        .or(material.base_color_texture)
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            let label = format!("weapon texture {}", texture.path);
            if reflection_catchlight.is_some() {
                (
                    MaterialTextureKey::Mipped {
                        index,
                        semantic: RgbaMipSemantic::SrgbColor,
                    },
                    label,
                )
            } else if texture.rgba_f32.is_some() {
                (
                    MaterialTextureKey::FloatRamp {
                        index,
                        neutral: [1.0; 4].map(f32::to_bits),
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
                "weapon white texture".to_string(),
            )
        });
    let texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        base_color_key,
        &base_color_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let (mask_key, mask_label) = whitecap.or(effective_mask_texture)
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Mipped {
                    index,
                    semantic: RgbaMipSemantic::LinearData,
                },
                format!("weapon mask texture {}", texture.path),
            )
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [255, 128, 0, 255],
                    semantic: RgbaMipSemantic::LinearData,
                },
                "weapon neutral mask texture".to_string(),
            )
        });
    let mask_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        mask_key,
        &mask_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let (emissive_key, emissive_label) = material
        .emissive_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            let label = format!("weapon emissive texture {}", texture.path);
            if texture.rgba_f32.is_some() {
                (
                    MaterialTextureKey::FloatRamp {
                        index,
                        neutral: [0.0, 0.0, 0.0, 1.0].map(f32::to_bits),
                    },
                    label,
                )
            } else {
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
                "weapon black emissive texture".to_string(),
            )
        });
    let emissive_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        emissive_key,
        &emissive_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let (normal_key, normal_label) = effective_normal_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Mipped {
                    index,
                    semantic: RgbaMipSemantic::PackedNormalRg,
                },
                format!("weapon normal texture {}", texture.path),
            )
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [128, 128, 255, 255],
                    semantic: RgbaMipSemantic::PackedNormalRg,
                },
                "weapon flat normal texture".to_string(),
            )
        });
    let normal_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        normal_key,
        &normal_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let (material_properties_key, material_properties_label) = material
        .material_properties_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            let label = format!("weapon material properties texture {}", texture.path);
            if texture.rgba_f32.is_some() {
                (
                    MaterialTextureKey::FloatRamp {
                        index,
                        neutral: [0.0, 1.0, 1.0, 1.0].map(f32::to_bits),
                    },
                    label,
                )
            } else {
                (
                    MaterialTextureKey::Mipped {
                        index,
                        semantic: RgbaMipSemantic::LinearData,
                    },
                    label,
                )
            }
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [
                        unorm_byte(material.metalness),
                        unorm_byte(material.roughness),
                        255,
                        255,
                    ],
                    semantic: RgbaMipSemantic::LinearData,
                },
                "weapon neutral material properties texture".to_string(),
            )
        });
    let material_properties_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        material_properties_key,
        &material_properties_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let (specular_key, specular_label) = material
        .specular_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            let label = format!("weapon specular texture {}", texture.path);
            if texture.rgba_f32.is_some() {
                (
                    MaterialTextureKey::FloatRamp {
                        index,
                        neutral: [1.0; 4].map(f32::to_bits),
                    },
                    label,
                )
            } else {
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
                    rgba: [
                        unorm_byte(material.specular_color[0]),
                        unorm_byte(material.specular_color[1]),
                        unorm_byte(material.specular_color[2]),
                        255,
                    ],
                    semantic: RgbaMipSemantic::LinearData,
                },
                "weapon neutral specular texture".to_string(),
            )
        });
    let specular_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        specular_key,
        &specular_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let uses_secondary_maps = prepared_material.feature_flags.uses_secondary_maps;
    let tile_binding_texture = if uses_secondary_maps {
        material.secondary_base_color_texture
    } else {
        material.tile_properties_texture
    };
    let tile_binding_format = texture_format_for_color_space(if uses_secondary_maps {
        prepared_material
            .texture_sampling
            .secondary_base_color
            .color_space
    } else {
        prepared_material
            .texture_sampling
            .tile_properties
            .color_space
    });
    let (tile_key, tile_label) = tile_binding_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Rgba {
                    index,
                    format: tile_binding_format,
                },
                format!("weapon tile/secondary color texture {}", texture.path),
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
                    format: tile_binding_format,
                },
                "weapon neutral tile/secondary color texture".to_string(),
            )
        });
    // bgcrestchange PS samples ColorMap1 at map2 UV and blends it over ColorMap0.
    let tile_key = housing_crest.map_or(tile_key, |index| MaterialTextureKey::Mipped {
        index, semantic: RgbaMipSemantic::SrgbColor,
    });
    let tile_properties_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        tile_key,
        &tile_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let sheen_binding_texture = if let Some((normal, _)) = wrinkle_maps {
        Some(normal)
    } else if water {
        second_wave
    } else if uses_secondary_maps {
        material.secondary_normal_texture
    } else {
        material.sheen_properties_texture
    };
    let sheen_binding_index =
        sheen_binding_texture.filter(|&index| model.textures().get(index).is_some());
    let (sheen_key, sheen_label) = if water || uses_secondary_maps || wrinkle_maps.is_some() {
        sheen_binding_index.map_or_else(
            || {
                (
                    MaterialTextureKey::RgbaFallback {
                        rgba: [128, 128, 255, 255],
                        format: wgpu::TextureFormat::Rgba8Unorm,
                    },
                    "weapon neutral secondary normal texture".to_string(),
                )
            },
            |index| {
                (
                    MaterialTextureKey::Rgba {
                        index,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                    },
                    format!(
                        "weapon secondary normal texture {}",
                        model.textures()[index].path
                    ),
                )
            },
        )
    } else {
        sheen_binding_index.map_or_else(
            || {
                (
                    MaterialTextureKey::FloatRampFallback {
                        neutral: [0.0, 0.0, 0.0, 1.0].map(f32::to_bits),
                    },
                    "weapon neutral sheen texture".to_string(),
                )
            },
            |index| {
                (
                    MaterialTextureKey::FloatRamp {
                        index,
                        neutral: [0.0, 0.0, 0.0, 1.0].map(f32::to_bits),
                    },
                    format!("weapon sheen texture {}", model.textures()[index].path),
                )
            },
        )
    };
    let sheen_properties_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        sheen_key,
        &sheen_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let sphere_binding_texture = if uses_secondary_maps {
        material.secondary_specular_texture
    } else {
        material.sphere_properties_texture
    };
    let sphere_binding_index =
        sphere_binding_texture.filter(|&index| model.textures().get(index).is_some());
    let (sphere_key, sphere_label) = if let Some(([index, _, _], _)) = underlay {
        (MaterialTextureKey::Mipped { index, semantic: RgbaMipSemantic::LinearData },
            "stockings raw skin diffuse".to_owned())
    } else if uses_secondary_maps {
        sphere_binding_index.map_or_else(
            || {
                (
                    MaterialTextureKey::RgbaFallback {
                        rgba: [
                            unorm_byte(material.specular_color[0]),
                            unorm_byte(material.specular_color[1]),
                            unorm_byte(material.specular_color[2]),
                            255,
                        ],
                        format: wgpu::TextureFormat::Rgba8Unorm,
                    },
                    "weapon neutral secondary specular texture".to_string(),
                )
            },
            |index| {
                (
                    MaterialTextureKey::Rgba {
                        index,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                    },
                    format!(
                        "weapon secondary specular texture {}",
                        model.textures()[index].path
                    ),
                )
            },
        )
    } else {
        sphere_binding_index.map_or_else(
            || {
                (
                    MaterialTextureKey::FloatRampFallback {
                        neutral: [0.0, 0.0, 1.0, 1.0].map(f32::to_bits),
                    },
                    "weapon neutral sphere texture".to_string(),
                )
            },
            |index| {
                (
                    MaterialTextureKey::FloatRamp {
                        index,
                        neutral: [0.0, 0.0, 1.0, 1.0].map(f32::to_bits),
                    },
                    format!("weapon sphere texture {}", model.textures()[index].path),
                )
            },
        )
    };
    let sphere_properties_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        sphere_key,
        &sphere_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let tile_matrix_index = material
        .tile_matrix_texture
        .filter(|&index| model.textures().get(index).is_some());
    let tile_matrix_label = tile_matrix_index
        .map(|index| {
            format!(
                "weapon tile matrix texture {}",
                model.textures()[index].path
            )
        })
        .unwrap_or_else(|| "weapon neutral tile matrix texture".to_string());
    let tile_matrix_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        MaterialTextureKey::TileMatrix {
            index: tile_matrix_index,
        },
        &tile_matrix_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let (index_key, index_label) = material
        .index_texture
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Rgba {
                    index,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                },
                format!("weapon ColorTable index texture {}", texture.path),
            )
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::RgbaFallback {
                    rgba: [0, 0, 0, 255],
                    format: wgpu::TextureFormat::Rgba8Unorm,
                },
                "weapon neutral ColorTable index texture".to_string(),
            )
        });
    let index_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        index_key,
        &index_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());
    let colorset_diffuse_texture_view = if let Some(([_, index, _], _)) = underlay {
        Some(cached_material_texture(
            device, queue, model.textures(), texture_cache,
            MaterialTextureKey::Mipped { index, semantic: RgbaMipSemantic::PackedNormalRg },
            "stockings skin normal",
        ).create_view(&Default::default()))
    } else {
        colorset.filter(|_| !storage_colorset && !material_face_decal)
            .map(|(index, texture)| {
                cached_material_texture(
                    device, queue, model.textures(), texture_cache,
                    MaterialTextureKey::FloatRamp { index, neutral: [1.0; 4].map(f32::to_bits) },
                    &format!("weapon colorset diffuse ramp texture {}", texture.path),
                ).create_view(&Default::default())
            })
    };
    let (multi_map_key, multi_map_label) = underlay.map(|([_, _, mask], _)| mask).or(multi_map_index)
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            if scroll_catchlight == Some(index) {
                (
                    MaterialTextureKey::Mipped {
                        index,
                        semantic: RgbaMipSemantic::SrgbColor,
                    },
                    format!("weapon character scroll catchlight texture {}", texture.path),
                )
            } else {
                (
                    MaterialTextureKey::Rgba {
                        index,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                    },
                    format!("weapon multi map texture {}", texture.path),
                )
            }
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::RgbaFallback {
                    rgba: [0, 0, 0, 255],
                    format: wgpu::TextureFormat::Rgba8Unorm,
                },
                "weapon neutral multi map texture".to_string(),
            )
        });
    let multi_map_texture_view = cached_material_texture(
        device,
        queue,
        model.textures(),
        texture_cache,
        multi_map_key,
        &multi_map_label,
    )
    .create_view(&wgpu::TextureViewDescriptor::default());

    let base_color_sampler = create_sampler_for_sampling(
        device,
        "weapon base color sampler",
        prepared_material.texture_sampling.base_color,
    );
    let normal_sampler = create_sampler_for_sampling(
        device,
        "weapon normal sampler",
        prepared_material.texture_sampling.normal,
    );
    let environment_sampler = create_sampler_for_sampling(
        device,
        "model environment sampler",
        prepared_material.texture_sampling.environment,
    );
    let mask_sampler = create_sampler_for_sampling(
        device,
        "weapon mask sampler",
        if whitecap.is_some() {
            prepared_material.texture_sampling.water_whitecap
        } else {
            prepared_material.texture_sampling.mask
        },
    );
    let emissive_sampler = create_sampler_for_sampling(
        device,
        "weapon emissive sampler",
        prepared_material.texture_sampling.emissive,
    );
    let material_properties_sampler = create_sampler_for_sampling(
        device,
        "weapon material properties sampler",
        prepared_material.texture_sampling.material_properties,
    );
    let specular_sampler = create_sampler_for_sampling(
        device,
        "weapon specular sampler",
        prepared_material.texture_sampling.specular,
    );
    let tile_sampler = create_sampler_for_sampling(
        device,
        "weapon tile or secondary color sampler",
        if uses_secondary_maps {
            prepared_material.texture_sampling.secondary_base_color
        } else {
            prepared_material.texture_sampling.tile_properties
        },
    );
    let sheen_sampler = create_sampler_for_sampling(
        device,
        "weapon sheen or secondary normal sampler",
        if water {
            prepared_material.texture_sampling.water_wave1
        } else if uses_secondary_maps {
            prepared_material.texture_sampling.secondary_normal
        } else {
            prepared_material.texture_sampling.sheen_properties
        },
    );
    let sphere_sampler = create_sampler_for_sampling(
        device,
        "weapon sphere or secondary specular sampler",
        if uses_secondary_maps {
            prepared_material.texture_sampling.secondary_specular
        } else {
            prepared_material.texture_sampling.sphere_properties
        },
    );
    let index_sampler = create_sampler_for_sampling(
        device,
        "weapon ColorTable index sampler",
        prepared_material.texture_sampling.index,
    );
    let multi_map_sampler = create_sampler_for_sampling(
        device,
        "weapon multi map sampler",
        if scroll_catchlight.is_some() {
            PreparedTextureSampling {
                color_space: PreparedTextureColorSpace::Srgb,
                filter: PreparedTextureFilter::Linear,
                address_mode: PreparedTextureAddressMode::Repeat,
            }
        } else {
            prepared_material.texture_sampling.multi_map
        },
    );
    let tile_array_sampler = create_sampler_for_sampling(
        device,
        "weapon tile array pair sampler",
        prepared_material.texture_sampling.tile_normal_array,
    );
    let detail_array_sampler = create_sampler_for_sampling(
        device,
        "weapon detail array pair sampler",
        prepared_material.texture_sampling.detail_diffuse_array,
    );
    // 面妆 decal：仅 skin family 且数据层挂接了 decal 贴图时非退化；其余材质
    // 绑定 1×1 全零透明占位（has-texture 标记为 0，WGSL 不采样其内容）。
    let (decal_key, decal_label) = material.character_colors.as_ref().and_then(|c| c.decal_texture)
        .and_then(|index| model.textures().get(index).map(|texture| (index, texture)))
        .map(|(index, texture)| {
            (
                MaterialTextureKey::Mipped {
                    index,
                    semantic: if prepared_material.shader_family == MaterialShaderFamily::Skin
                        && material.decal_color_mode != crate::render::MaterialDecalColorMode::Rgba {
                        RgbaMipSemantic::LinearData
                    } else { RgbaMipSemantic::SrgbColor },
                },
                format!("weapon face decal texture {}", texture.path),
            )
        })
        .unwrap_or_else(|| {
            (
                MaterialTextureKey::MippedFallback {
                    rgba: [0; 4],
                    semantic: RgbaMipSemantic::SrgbColor,
                },
                "weapon transparent face decal texture".to_string(),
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
    let decal_sampler = create_sampler_for_sampling(
        device,
        "weapon face decal sampler",
        PreparedTextureSampling {
            color_space: PreparedTextureColorSpace::Srgb,
            filter: PreparedTextureFilter::Linear,
            address_mode: PreparedTextureAddressMode::ClampToEdge,
        },
    );

    use MaterialBinding::{Buffer, Sampler, Texture};
    let material_bind_group = MaterialBindings::new(
        device, layout,
        [noise_slot, distortion_slot], storage_colorset && underlay.is_none(),
        [
            Buffer(uniform_buffer),
            Texture(texture_view),
            Sampler(base_color_sampler),
            Texture(normal_texture_view),
            Texture(mask_texture_view),
            Texture(emissive_texture_view),
            Texture(material_properties_texture_view),
            Texture(specular_texture_view),
            Sampler(normal_sampler),
            Texture(tile_properties_texture_view),
            Texture(sheen_properties_texture_view),
            Texture(sphere_properties_texture_view),
            Texture(tile_matrix_texture_view),
            Sampler(environment_sampler),
            Texture(index_texture_view),
            Texture(colorset_diffuse_texture_view.unwrap_or(face_view)),
            Texture(multi_map_texture_view),
            Texture(tile_array_pair_view.clone()),
            Texture(detail_array_pair_view.clone()),
            Sampler(mask_sampler),
            Sampler(emissive_sampler),
            Sampler(material_properties_sampler),
            Sampler(specular_sampler),
            Sampler(tile_sampler),
            Sampler(sheen_sampler),
            Sampler(sphere_sampler),
            Sampler(index_sampler),
            Sampler(decal_sampler.clone()),
            Sampler(multi_map_sampler),
            Sampler(tile_array_sampler),
            Sampler(detail_array_sampler),
            Buffer(colorset_buffer),
            Texture(cube_view),
            Buffer(sphere_buffer),
        ],
    );
    let overlay_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("weapon surface overlay bind group"),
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
                resource: wgpu::BindingResource::Sampler(&decal_sampler),
            },
            wgpu::BindGroupEntry { binding: 3, resource: overlay_uniform.as_entire_binding() },
        ],
    });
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

#[repr(C)]
#[derive(Copy, Clone, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct MaterialUniform {
    pub(crate) bg_alpha_multi: [f32; 4],
    pub(crate) bg_specular_glare: [f32; 4],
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
    pub(crate) extra_properties: [f32; 4],
    pub(crate) shader_params: [f32; 4],
    pub(crate) tile_params: [f32; 4],
    pub(crate) toon_sheen_params: [f32; 4],
    pub(crate) toon_params: [f32; 4],
    pub(crate) sheen_sphere_params: [f32; 4],
    pub(crate) detail_params: [f32; 4],
    pub(crate) array_params: [f32; 4],
    pub(crate) tile_lod_params: [f32; 4],
    // x: the shader composes the full-resolution base diffuse with the
    // colorset_diffuse_texture ramp row color (Compatibility base × colorset).
    pub(crate) colorset_params: [f32; 4],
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
    // TC1 binding, TD binding, authored multi-map present, diffuse AB ramp in storage.
    pub(crate) dissolve_slots: [u32; 4],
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
    pub(crate) character_subshader: [f32; 4],
    pub(crate) scroll_slot0: [f32; 4],
    pub(crate) scroll_slot1: [f32; 4],
}
