use super::*;
struct PreparedFrame {
    options: ModelRenderOptions,
    plan: FramePlan,
    lods: Vec<FrameLod>,
    sorted_transparent: SortedSceneTransparentDraws,
    draws: Vec<(usize, VfxDrawItem)>,
    material_draws: Vec<(usize, VfxDrawItem)>,
    parallel_writer: Option<(usize, VfxDrawRange)>,
    mask_target: Option<wgpu::TextureView>,
    shadows: LocalShadows,
    stable_inverse_vp: [[f32; 4]; 4],
    previous: Option<(glam::Mat4, f32)>,
    focus: f32,
}
impl ModelRenderContext {
    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn frame_stats(&self) -> &FrameExecutionStats {
        &self.frame.stats
    }

    /// Release regenerable offscreen / MSAA / history / shadow / AO / lens
    /// render targets while keeping compiled `RenderPipeline`s, shader modules,
    /// and GPU asset caches intact.
    pub(crate) fn release_transient_targets(&mut self) -> u64 {
        let released = self.ledger.peak_bytes;
        self.depth = None;
        let t = &mut self.targets;
        t.post_process = None;
        t.motion = None;
        if let Some(lens) = &mut t.lens {
            lens.release_history();
        }
        t.oit = None;
        t.vertical_fog = None;
        t.scattering = None;
        t.mirror = None;
        t.refraction = None;
        t.water_receiver = None;
        t.material_decals = None;
        t.grade = None;
        t.bindings = Default::default();
        t.history_valid = false;
        t.temporal = Default::default();
        visibility::release_inactive(self, ModelRenderOptions::default(), false);
        self.ledger = FrameResourceLedger::default();
        self.gpu.material_textures.lock().unwrap().prune();
        released
    }
    /// Merge document draw ranges from independently uploaded resource tables.
    /// Screen copies and soft/decal pass boundaries follow global draw order.
    ///
    /// # Panics
    /// If even the minimal frame cannot fit the policy cap. Use
    /// [Self::render_frame] to handle budget errors explicitly.
    pub fn render_scene_with_vfx_batches(
        &mut self,
        instances: &[&ModelInstance],
        target_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
        batches: &[&VfxParticles],
        auras: &[&ModelVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) {
        self.render_frame(
            instances,
            target_view,
            Some(depth_view),
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
            batches,
            auras,
            dissolves,
        )
        .expect("low-level frame exceeds offscreen limits");
    }

    /// Fallible frame entry. Pass None to let the context own depth, or supply
    /// the requested depth attachment. If policy changes the sample count the
    /// context substitutes matching internal depth before issuing any draws.
    pub fn render_frame(
        &mut self,
        instances: &[&ModelInstance],
        target_view: &wgpu::TextureView,
        depth_view: Option<&wgpu::TextureView>,
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
        batches: &[&VfxParticles],
        auras: &[&ModelVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) -> Result<(), crate::render::RenderError> {
        let viewport = viewport.map(|v| v.max(1));
        let options = ModelRenderOptions {
            msaa_samples: self.requested_samples,
            ..options.normalized()
        };
        let frame = self.prepare_frame(
            instances, viewport, yaw, pitch, zoom, pan, options, batches, auras,
        )?;
        let options = frame.options;
        let samples = options.msaa_samples;
        let depth = depth_view
            .filter(|v| v.texture().sample_count() == samples)
            .cloned()
            .unwrap_or_else(|| {
                if self
                    .depth
                    .as_ref()
                    .is_some_and(|v| [v.texture().width(), v.texture().height()] != viewport)
                {
                    self.depth = None;
                }
                self.depth
                    .get_or_insert_with(|| {
                        self.gpu
                            .device
                            .create_texture(&wgpu::TextureDescriptor {
                                label: Some("scene shared depth"),
                                size: wgpu::Extent3d {
                                    width: viewport[0],
                                    height: viewport[1],
                                    depth_or_array_layers: 1,
                                },
                                mip_level_count: 1,
                                sample_count: samples,
                                dimension: wgpu::TextureDimension::D2,
                                format: wgpu::TextureFormat::Depth24Plus,
                                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                                    | wgpu::TextureUsages::TEXTURE_BINDING,
                                view_formats: &[],
                            })
                            .create_view(&Default::default())
                    })
                    .clone()
            });
        let depth_view = &depth;
        let plan = &frame.plan;
        let view = SceneView {
            instances,
            lods: &frame.lods,
            auras,
            dissolves,
            options,
            sorted: &frame.sorted_transparent,
        };
        let post = self
            .targets
            .post_process
            .as_ref()
            .expect("post process targets are initialized");
        let target = FrameTarget {
            post,
            depth: depth_view,
            output: target_view,
            clear: if options.background_color.is_some() {
                wgpu::Color::TRANSPARENT
            } else {
                wgpu::Color {
                    r: 0.055,
                    g: 0.061,
                    b: 0.067,
                    a: 1.,
                }
            },
        };
        let mut cache = std::mem::take(&mut self.targets.bindings);
        let groups = self.particle_bindings(&mut cache, plan, batches, depth_view);
        let mut passes = std::mem::take(&mut self.frame.stats.passes);
        passes.clear();
        passes.extend(plan.nodes.iter().map(|n| n.phase.label()));
        let mut encoder = FrameEncoder {
            raw: self.gpu.device.create_command_encoder(&Default::default()),
            cache,
            stats: FrameExecutionStats {
                passes,
                ..Default::default()
            },
        };
        let history = plan.active(Phase::HistoryCopy);
        if history && !self.targets.history_valid {
            target.initialize_history(&mut encoder);
        }
        self.targets.history_valid = history;
        self.draw_prepasses(&mut encoder, &frame, &view, batches, &groups);
        let mut capture = self.frame.surface_draws.take();
        self.draw_view(&mut encoder, &target, plan, &view, &mut capture);
        self.frame.surface_draws = capture;
        self.draw_particles(&mut encoder, &target, plan, &groups, batches, &frame.draws);
        if let (Some((i, range)), Some(target)) = (frame.parallel_writer, &frame.mask_target) {
            self.draw_parallel_mask(
                &mut encoder,
                target,
                groups.scene.as_ref().unwrap(),
                batches[i],
                range,
            );
        }

        self.draw_post(&mut encoder, &target, &frame, options);
        if let Some(motion) = &self.targets.motion {
            motion.finish(&mut encoder.raw);
        }
        encoder.stats.new_bind_groups = encoder.cache.finish();
        self.targets.bindings = encoder.cache;
        self.frame.stats = encoder.stats;
        self.gpu.queue.submit([encoder.raw.finish()]);
        Ok(())
    }
}

impl ModelRenderContext {
    fn draw_prepasses(
        &self,
        encoder: &mut FrameEncoder,
        frame: &PreparedFrame,
        view: &SceneView,
        batches: &[&VfxParticles],
        groups: &particles::ParticleBindings,
    ) {
        let SceneView {
            instances,
            lods,
            auras,
            dissolves,
            ..
        } = *view;
        let plan = &frame.plan;
        let material_pass = self
            .targets
            .material_decals
            .as_ref()
            .filter(|_| plan.active(Phase::DecalSeed));
        if let Some(pass) = self
            .targets
            .point_shadow_pass
            .as_ref()
            .filter(|_| plan.active(Phase::PointShadow))
        {
            pass.draw(
                encoder,
                visibility::Casters {
                    models: instances,
                    lods,
                    auras,
                    dissolves,
                },
                &frame.shadows,
            );
        }
        if let Some(motion) = &self.targets.motion {
            motion.draw(
                self,
                encoder,
                visibility::Casters {
                    models: instances,
                    lods,
                    auras,
                    dissolves,
                },
            );
        }
        if plan.active(Phase::Shadow) || plan.active(Phase::AmbientOcclusion) {
            self.targets.visibility.as_ref().unwrap().draw(
                self,
                encoder,
                visibility::Casters {
                    models: instances,
                    lods,
                    auras,
                    dissolves,
                },
            );
        }
        if let Some(pass) = material_pass {
            pass.draw(
                encoder,
                self,
                instances,
                lods,
                auras,
                dissolves,
                batches,
                &frame.material_draws,
                &groups.material,
            );
        }
        if plan.active(Phase::WaterDepth) {
            self.targets.water_receiver.as_ref().unwrap().draw(
                encoder,
                &self.frame.camera_bind_group,
                instances,
                lods,
            );
        }

        let refraction_pass = self
            .targets
            .refraction
            .as_ref()
            .filter(|_| plan.active(Phase::Refraction));
        if let Some(snapshot) = refraction_pass.filter(|_| plan.active(Phase::Mirror)) {
            self.targets.mirror.as_ref().unwrap().draw(
                encoder,
                snapshot,
                self,
                batches,
                groups.scene.as_ref(),
                instances,
                lods,
                auras,
                dissolves,
            );
        }
    }

    fn draw_post(
        &self,
        encoder: &mut FrameEncoder,
        target: &FrameTarget,
        frame: &PreparedFrame,
        options: ModelRenderOptions,
    ) {
        let plan = &frame.plan;
        let post = target.post;
        if frame.plan.active(Phase::HistoryCopy) {
            target.snapshot_scene(encoder, post.history().texture());
            encoder.stats.history_copy_bytes = u64::from(post.width) * u64::from(post.height) * 8;
        }
        if plan.active(Phase::Effects) {
            post.draw_effects(
                encoder,
                &self
                    .pipelines
                    .scene_effect_pipeline
                    .as_ref()
                    .expect("scene effect pipeline prepared")
                    .gpu,
            );
        }

        if plan.active(Phase::Lens) {
            self.targets.lens.as_ref().unwrap().draw(
                &self.gpu.device,
                &self.gpu.queue,
                encoder,
                target,
                &self.gpu.post_sampler,
                frame.stable_inverse_vp,
                frame.previous,
                self.targets.motion.as_ref(),
                options,
                frame.focus,
            );
        }

        target.finish_post(
            encoder,
            self.pipelines.blur_pipeline.as_ref().map(|p| &p.gpu),
            self.pipelines
                .compose_pipelines
                .get(&self.gpu.format)
                .map(|p| &p.gpu),
            self.targets
                .grade
                .as_ref()
                .filter(|_| plan.active(Phase::Grade))
                .map(|g| (g, &self.pipelines.grade_pipelines, self.gpu.format)),
        );
    }

    fn output_lut(&self, o: ModelRenderOptions) -> Option<&Arc<ColorLut>> {
        if o.output_color_mode == OutputColorMode::GameSqrtUnorm
            && let Some(filter) = o.color_vision_filter
        {
            return self.gpu.vision_luts[filter as usize]
                .as_ref()
                .or(self.gpu.custom_lut.as_ref());
        }
        self.gpu.custom_lut.as_ref()
    }

    fn envb_color_grade_active(o: ModelRenderOptions) -> bool {
        let Some(w) = o.weather else {
            return false;
        };
        let non_identity_t10 = w.color_filter.is_some_and(|cf| !cf.is_identity());
        let non_default_t9 = w
            .tone_map
            .is_some_and(|tm| !tm.is_studio_default(o.adapted_luminance));
        let explicit_weather =
            o.color_grade_strength > 0.0 && (w.color_filter.is_some() || w.tone_map.is_some());
        non_identity_t10 || non_default_t9 || explicit_weather
    }

    fn grade_enabled(&self, o: ModelRenderOptions) -> bool {
        (o.color_grade_strength > 0.
            && (self.output_lut(o).is_some()
                || (o.output_color_mode == OutputColorMode::LegacySrgb && o.weather.is_some())))
            || Self::envb_color_grade_active(o)
    }

    fn upload_frame(
        &self,
        uniform: &CameraUniform,
        auras: &[&ModelVfxAuraResource],
        options: ModelRenderOptions,
    ) {
        self.gpu
            .queue
            .write_buffer(&self.frame.camera_buffer, 0, bytemuck::bytes_of(uniform));
        for aura in auras {
            if let Some(aura_uniform) = aura.uniform_with_camera_up(
                [
                    uniform.camera_position[0],
                    uniform.camera_position[1],
                    uniform.camera_position[2],
                ],
                [
                    uniform.view_dir[0],
                    uniform.view_dir[1],
                    uniform.view_dir[2],
                ],
                Some(uniform.up()),
            ) {
                self.gpu.queue.write_buffer(
                    &aura.uniform_buffer,
                    0,
                    bytemuck::bytes_of(&aura_uniform),
                );
            }
        }
        let mut compose_params = compose_post_params(options.bloom_strength(), self.gpu.format);
        let compose_bg = if let Some(bg) = options.background_color {
            compose_params[3] = 1.0;
            bg
        } else {
            [0.; 4]
        };
        self.gpu.queue.write_buffer(
            &self.frame.compose_uniform_buffer,
            0,
            bytemuck::bytes_of(&PostUniform {
                params: compose_params,
                mask: compose_bg,
                filter: [
                    if self.output_lut(options).is_some()
                        || (!Self::envb_color_grade_active(options) && self.grade_enabled(options))
                    {
                        options.color_grade_strength
                    } else {
                        0.
                    },
                    options.output_gamma(),
                    (u8::from(options.straight_alpha) | (u8::from(options.chromatic_stars()) << 1))
                        as f32,
                    if options.bloom_strength() > 0. {
                        options.soft_focus_weight
                    } else {
                        0.
                    },
                ],
            }),
        );
    }

    fn prepare_frame(
        &mut self,
        instances: &[&ModelInstance],
        viewport: [u32; 2],
        yaw: f32,
        pitch: f32,
        zoom: f32,
        pan: [f32; 2],
        options: ModelRenderOptions,
        batches: &[&VfxParticles],
        auras: &[&ModelVfxAuraResource],
    ) -> Result<PreparedFrame, crate::render::RenderError> {
        let (bounds_center, bounds_radius) = scene_bounds(instances);
        let mut uniform = camera_uniform(
            bounds_center,
            bounds_radius,
            viewport,
            yaw,
            pitch,
            zoom,
            pan,
            options,
        );
        uniform.env_probe = self.targets.maps.probes.params;
        uniform.local_counts[2] = self.targets.maps.probes.ambient_bias.to_bits();
        uniform.local_counts[3] = (1.0 - self.targets.maps.probes.replace_blend).to_bits();
        let effects = || {
            batches
                .iter()
                .flat_map(|batch| batch.scene_effects.iter().map(|(_, _, effect)| effect))
        };
        apply_quake(&mut uniform, effects());
        let focus = bounds_radius.max(0.1) * zoom.max(1.15);
        let stable_inverse_vp = uniform.inverse_view_proj;
        let (filters, selected_parallel_document) = screen_filters(batches, &uniform);
        let mut light_preview = uniform;
        let shadows = apply_lights(&mut light_preview, effects().filter(|e| e.affect_game));
        let camera_depth_row = preview_camera_depth_row(&uniform);
        if let Some(draws) = &mut self.frame.surface_draws {
            draws.clear();
        }
        let eye = glam::Vec3::from_slice(&uniform.camera_position);
        let lods: Vec<_> = instances
            .iter()
            .map(|instance| instance.select_lods(eye, options.lod_override))
            .collect();
        let planes = planar_reflection::clustered(instances, &lods, options);
        let has_water_decals = batches.iter().any(|b| {
            b.decal_draw_ranges
                .iter()
                .any(|r| matches!(r.depth_type, 1 | 2))
        }) && instances.iter().zip(&lods).any(|(m, lod)| {
            m.surfaces_visible && m.batches_for_lod(lod).any(receives_water_decals)
        });
        let draws = ordered_vfx_batches(batches, camera_depth_row, has_water_decals);
        let view_forward = -glam::Vec3::from_slice(&uniform.view_dir);
        let mut sorted_transparent = sorted_scene_transparent_draws(
            instances,
            &lods,
            view_forward,
            options,
        );
        let weighted = |draw: &SceneTransparentDraw, o: ModelRenderOptions| {
            let instance = instances[draw.instance_index];
            instance.surfaces_visible
                && oit::eligible(&instance.asset.draw_batches[draw.batch_index], o)
        };
        let has_oit = options.weighted_oit
            && sorted_transparent.draws.iter().any(|d| weighted(d, options));
        let has_fog = options.vertical_fog_opacity.iter().any(|&v| v > 0.)
            && instances.iter().zip(&lods).any(|(instance, lod)| {
                instance.surfaces_visible
                    && instance.vertical_fog_gain > 0.
                    && instance
                        .batches_for_lod(lod)
                        .any(|batch| batch.pass() == PreparedRenderPass::VerticalFog)
            });
        for instance in instances {
            instance.upload_optics(self);
        }
        let has_refraction = options.debug_mode == ModelDebugMode::Final
            && sorted_transparent.draws.iter().any(|draw| {
                instances
                    .get(draw.instance_index)
                    .filter(|instance| instance.surfaces_visible)
                    .and_then(|instance| instance.asset.draw_batches.get(draw.batch_index))
                    .is_some_and(|batch| refraction::uses_screen_refraction(batch, options))
            });
        let mut material_draws = Vec::new();
        if batches.iter().any(|b| {
            b.decal_draw_ranges
                .iter()
                .any(VfxDecalDrawRange::draws_into_main_gbuffer)
        }) && instances.iter().zip(&lods).any(|(m, lod)| {
            m.surfaces_visible && m.batches_for_lod(lod).any(receives_material_decals)
        }) {
            for (i, b) in batches.iter().enumerate() {
                material_draws.extend(
                    b.decal_draw_ranges
                        .iter()
                        .filter(|r| r.draws_into_main_gbuffer())
                        .map(|&r| (i, VfxDrawItem::Decal(r, DecalReceiver::Material))),
                );
            }
        }
        let parallel_writer =
            last_parallel_mask(batches, selected_parallel_document, camera_depth_row);
        let grade_enabled = self.grade_enabled(options);
        let mut scatter = Scattering::default();
        let mut scatter_keys = Vec::new();
        let mut additive = false;
        let mut dither = false;
        for (m, lod) in instances
            .iter()
            .zip(&lods)
            .filter(|(m, _)| m.surfaces_visible)
        {
            for batch in m.batches_for_lod(lod) {
                let active = sss::active(batch, options);
                if active.fur || active.diffuse {
                    scatter.fur |= active.fur;
                    scatter.diffuse |= active.diffuse;
                    scatter_keys.push((
                        batch.layout,
                        !batch.render_backfaces(),
                        receives_material_decals(batch),
                    ));
                }
                additive |= batch.pass().uses_additive_pipeline();
                dither |= options.dither_depth_prepass && batch.uses_dither_depth_prepass();
            }
        }
        let features = frame_plan::Features {
            point_layers: 2 * shadows.iter().flatten().count() as u32,
            material: !material_draws.is_empty(),
            water: has_water_decals,
            mirror_layers: if has_refraction {
                planes.len() as u32
            } else {
                0
            },
            diffuse: scatter.diffuse,
            fur: scatter.fur,
            fog: has_fog,
            refract: has_refraction,
            mask: parallel_writer.map(|(i, r)| batches[i].scene_inputs[r.group]),
            effects: !filters.is_empty(),
            grade: grade_enabled,
            material_history: material_draws
                .iter()
                .any(|(i, d)| batches[*i].scene_inputs[d.group()].previous),
            additive,
            dither,
        };
        let requested_tier = options.quality_tier;
        let parallel = filters.iter().any(|f| f.params[0] == 3.);
        let requested_oit = options.weighted_oit;
        let (options, plan, ledger) = frame_plan::solve(&self.capabilities, options, |o| {
            let plan = FramePlan::build(
                o,
                frame_plan::Features {
                    point_layers: if o.quality_tier == QualityTier::Low {
                        0
                    } else {
                        features.point_layers
                    },
                    diffuse: features.diffuse && (o.skin_screen_diffusion || o.material_diffusion),
                    fur: features.fur && o.fur_blur != FurBlurMode::Off,
                    mirror_layers: if !o.water_planar_reflections {
                        0
                    } else if o.quality_tier == QualityTier::Medium {
                        features.mirror_layers.min(2)
                    } else {
                        features.mirror_layers
                    },
                    ..features
                },
                &sorted_transparent.draws,
                |d| o.weighted_oit && has_oit && weighted(d, o),
                &draws,
                batches,
            );
            let ledger = plan.ledger(o, viewport, self.gpu.format, parallel);
            (plan, ledger)
        })?;
        if requested_oit && !options.weighted_oit {
            // Budget downgrade disabled weighted OIT; rebuild ordered transparent streams.
            sorted_transparent = sorted_scene_transparent_draws(
                instances,
                &lods,
                view_forward,
                options,
            );
        }
        for (instance, indices) in instances.iter().zip(&sorted_transparent.indices) {
            if !indices.is_empty() {
                self.gpu.queue.write_buffer(
                    &instance.transparent_index_buffer,
                    0,
                    bytemuck::cast_slice(indices),
                );
            }
        }
        self.switch_samples(options.msaa_samples);
        // GenerationCache owns views. Evict the prior set before allocating
        // a different footprint, even if the current passes never bind them.
        let footprint = |t: &FrameTargetCost| (t.name, t.format, t.size, t.samples, t.layers);
        if !self
            .ledger
            .targets
            .iter()
            .map(footprint)
            .eq(ledger.targets.iter().map(footprint))
        {
            self.targets.bindings = Default::default();
        }
        self.release_inactive(&plan, options, parallel);
        self.ledger = ledger;
        let active_planes = if options.water_planar_reflections {
            &planes[..planes.len().min(plan.mirror_layers as usize)]
        } else {
            &[]
        };
        if let Some(&p) = active_planes.first() {
            uniform.water_plane = p.to_array();
        }
        let stable_vp = uniform.view_proj;
        let previous = self.targets.temporal.advance(
            &mut uniform,
            viewport,
            focus,
            lens::HistoryKey::main(options, requested_tier, instances, &lods),
        );
        self.frame.view_projection = uniform.view_proj;
        visibility::prepare(
            self,
            &mut uniform,
            viewport,
            bounds_center,
            bounds_radius,
            options,
        );
        let shadows = self.frame.light_cameras.prepare(
            &self.gpu.device,
            &self.gpu.queue,
            &self.gpu.vfx_camera_layout,
            &mut uniform,
            batches,
        );
        if plan.active(Phase::PointShadow) {
            if self
                .targets
                .point_shadow_pass
                .as_ref()
                .is_none_or(|p| p.layer_count() != plan.point_layers)
            {
                self.targets.point_shadow_pass =
                    Some(point_shadow::PointShadowPass::new(self, plan.point_layers));
                visibility::refresh(self);
            }
            self.targets.point_shadow_pass.as_ref().unwrap().prepare(
                &self.gpu.queue,
                &mut uniform,
                &shadows,
                options.shadow_bias,
            );
        }
        if options.needs_motion() {
            motion::prepare(
                self, viewport, instances, &lods, stable_vp, previous, options,
            );
        }
        self.upload_frame(&uniform, auras, options);
        let bloom = options.bloom_strength() > 0.;
        self.ensure_post_process_targets(viewport, bloom, bloom || !filters.is_empty());
        self.prepare_glare(options);
        let mask_target = self.prepare_targets(
            &plan,
            instances,
            &lods,
            &sorted_transparent,
            options,
            viewport,
            batches,
            &mut material_draws,
            parallel_writer,
            &filters,
            &uniform,
            active_planes,
            scatter_keys,
        );
        Ok(PreparedFrame {
            options,
            plan,
            lods,
            sorted_transparent,
            draws,
            material_draws,
            parallel_writer,
            mask_target,
            shadows,
            stable_inverse_vp,
            previous,
            focus,
        })
    }

    fn release_inactive(&mut self, plan: &FramePlan, o: ModelRenderOptions, parallel: bool) {
        let t = &mut self.targets;
        if !plan.active(Phase::Accumulate) {
            t.oit = None;
        }
        if !plan.active(Phase::ScatterMrt) {
            t.scattering = None;
        } else if let Some(pass) = &mut t.scattering {
            pass.release_inactive(plan);
        }
        if !plan.active(Phase::Refraction) {
            t.refraction = None;
        }
        if !plan.active(Phase::Mirror) {
            t.mirror = None;
        }
        if !plan.active(Phase::WaterDepth) {
            t.water_receiver = None;
        }
        if !plan.active(Phase::DecalSeed) {
            t.material_decals = None;
        }
        if !plan.active(Phase::Lens)
            && let Some(l) = &mut t.lens
        {
            l.release_history();
        }
        if !o.taa_enabled
            && let Some(l) = &mut t.lens
        {
            l.release_history();
        }
        if let Some(post) = &mut t.post_process {
            post.release_inactive(
                plan.active(Phase::SoftDepth),
                parallel || plan.active(Phase::Mask),
                plan.active(Phase::Snapshot)
                    || plan.active(Phase::Effects)
                    || plan.active(Phase::Lens),
                plan.active(Phase::HistoryCopy),
            );
        }
        if !o.needs_motion() {
            self.targets.motion = None;
        }
        visibility::release_inactive(self, o, plan.active(Phase::PointShadow));
    }

    fn prepare_targets(
        &mut self,
        plan: &FramePlan,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        sorted_transparent: &SortedSceneTransparentDraws,
        options: ModelRenderOptions,
        viewport: [u32; 2],
        batches: &[&VfxParticles],
        material_draws: &mut [(usize, VfxDrawItem)],
        parallel_writer: Option<(usize, VfxDrawRange)>,
        filters: &[PostUniform],
        uniform: &CameraUniform,
        water_planes: &[glam::Vec4],
        scatter_keys: Vec<(MaterialLayoutKind, bool, bool)>,
    ) -> Option<wgpu::TextureView> {
        let casters = || {
            instances
                .iter()
                .zip(lods)
                .filter(|(m, _)| m.surfaces_visible)
                .flat_map(|(m, lod)| m.batches_for_lod(lod))
        };
        if (plan.active(Phase::Shadow) || plan.active(Phase::AmbientOcclusion))
            && let Some(mut pass) = self.targets.visibility.take()
        {
            let has_shadow = plan.active(Phase::Shadow);
            let has_ao = plan.active(Phase::AmbientOcclusion);
            for b in casters().filter(|b| {
                b.draw_role.renders_in_main_pass()
                    && matches!(
                        b.pass(),
                        PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
                    )
            }) {
                if has_shadow {
                    pass.prepare_layout(self, b.layout, false);
                }
                if has_ao {
                    pass.prepare_layout(self, b.layout, !b.render_backfaces());
                }
            }
            self.targets.visibility = Some(pass);
        }
        if plan.active(Phase::PointShadow)
            && let Some(mut pass) = self.targets.point_shadow_pass.take()
        {
            for b in casters().filter(|b| {
                b.draw_role == ModelMeshDrawRole::ShadowOnly
                    || matches!(
                        b.pass(),
                        PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
                    )
            }) {
                pass.prepare_layout(self, b.layout);
            }
            self.targets.point_shadow_pass = Some(pass);
        }
        let camera_depth_row = preview_camera_depth_row(uniform);
        self.targets
            .post_process
            .as_mut()
            .unwrap()
            .prepare_snapshots(
                &self.gpu.device,
                plan.active(Phase::Snapshot)
                    || plan.active(Phase::Effects)
                    || plan.active(Phase::Lens),
                plan.active(Phase::HistoryCopy),
            );
        if plan.active(Phase::Accumulate) {
            oit::Oit::prepare(
                &mut self.targets.oit,
                &mut self.pipelines.oit_pipeline,
                &self.gpu.device,
                viewport,
                self.gpu.msaa_samples,
            );
        }
        if plan.active(Phase::Fog) && self.targets.vertical_fog.is_none() {
            self.targets.vertical_fog = Some(VerticalFogPass::new(self));
        }
        if plan.active(Phase::Refraction) {
            let mirror_layers = if plan.active(Phase::Mirror) {
                plan.mirror_layers.max(1)
            } else {
                0
            };
            if let Some(refraction) = &mut self.targets.refraction {
                refraction.resize(
                    &self.gpu.device,
                    self.pipelines.refraction_pipelines.camera_layout(),
                    &self.frame.camera_buffer,
                    &self.targets.maps,
                    &self.gpu.bg_noise_table,
                    viewport,
                    mirror_layers,
                );
            } else {
                self.targets.refraction =
                    Some(RefractionPass::new(self, viewport, mirror_layers));
            }
            self.targets
                .refraction
                .as_ref()
                .unwrap()
                .upload_planes(&self.gpu.queue, water_planes);
            self.frame.refraction_captures += 1;
        }
        if plan.active(Phase::WaterDepth) {
            if let Some(receiver) = &mut self.targets.water_receiver {
                receiver.resize(&self.gpu.device, viewport, self.gpu.msaa_samples);
            } else {
                self.targets.water_receiver = Some(WaterDecalReceiver::new(self, viewport));
            }
        }
        for b in batches {
            self.prepare_vfx_pipelines(b, plan.active(Phase::Mirror));
        }
        if plan.active(Phase::DecalSeed) {
            let ranges: Vec<_> = batches
                .iter()
                .map(|b| b.document_sort_ranges.as_slice())
                .collect();
            sort_vfx_batches(material_draws, &ranges, camera_depth_row);
            if self
                .targets
                .material_decals
                .as_ref()
                .is_none_or(|p| p.viewport != viewport)
            {
                self.targets.material_decals = Some(MaterialDecalPass::new(self, viewport));
            }
            let mut pass = self.targets.material_decals.take().unwrap();
            for b in casters().filter(|b| receives_material_decals(b)) {
                pass.prepare_layout(self, b.layout, options.debug_mode != ModelDebugMode::Final);
            }
            self.targets.material_decals = Some(pass);
            let pass = self.targets.material_decals.as_mut().unwrap();
            for (_, item) in material_draws.iter() {
                if let VfxDrawItem::Decal(range, _) = item {
                    pass.prepare(
                        &self.gpu.device,
                        self.pipelines.vfx_decal_shader.as_ref().unwrap(),
                        &self.gpu.vfx_decal_pipeline_layout,
                        range.blend_mode,
                        self.gpu.msaa_samples,
                    );
                }
            }
        }
        let mask_target = parallel_writer.map(|(_, range)| {
            for &cull in parallel_mask_cull_indices(&range) {
                self.prepare_parallel_mask_pipeline(range.blend_mode, cull, range.screen_copy);
            }
            self.targets
                .post_process
                .as_mut()
                .unwrap()
                .parallel_mask(&self.gpu.device)
                .clone()
        });
        if plan.active(Phase::SoftDepth) {
            self.ensure_vfx_depth_copy_pipeline();
            self.targets
                .post_process
                .as_mut()
                .expect("post process targets are initialized")
                .ensure_soft_depth_target(&self.gpu.device, self.gpu.msaa_samples);
        }
        if plan.active(Phase::Effects) {
            self.targets.post_process.as_mut().unwrap().prepare_effects(
                &self.gpu.device,
                &self.gpu.queue,
                &self.gpu.post_bind_group_layout,
                &self.gpu.post_sampler,
                filters,
            );
        }
        if plan.active(Phase::Lens) {
            let lens = self
                .targets
                .lens
                .get_or_insert_with(|| lens::LensPass::new(&self.gpu.device, self.gpu.msaa_samples));
            lens.prepare_pipelines(
                &self.gpu.device,
                options.taa_enabled,
                options.depth_of_field.is_some(),
            );
        }
        if options.taa_enabled {
            self.targets.lens.as_mut().unwrap().prepare_history(
                &self.gpu.device,
                self.targets.post_process.as_ref().unwrap(),
            );
        }
        if plan.active(Phase::Grade) {
            self.ensure_post_shader();
            let post_shader = self
                .pipelines
                .post_shader
                .as_ref()
                .expect("post shader initialized");
            let lut = self.output_lut(options).cloned();
            let use_color_filter = Self::envb_color_grade_active(options);
            let grade = self
                .targets
                .grade
                .get_or_insert_with(grading::GradeTargets::new);
            if use_color_filter {
                let layout = self.pipelines.grade_pipelines.ensure_color_filter(
                    &self.gpu.device,
                    post_shader,
                    &self.gpu.post_bind_group_layout,
                    self.gpu.format,
                );
                let w = options.weather.expect("weather active");
                let tone_map = w.tone_map.unwrap_or_default();
                let color_filter = w.color_filter.unwrap_or_default();
                let strength = if options.color_grade_strength > 0.0 {
                    options.color_grade_strength
                } else {
                    1.0
                };
                grade.prepare_color_filter(
                    &self.gpu.device,
                    &self.gpu.queue,
                    layout,
                    tone_map,
                    options.adapted_luminance,
                    color_filter,
                    strength,
                    lut.as_ref(),
                );
            } else {
                let layout = self.pipelines.grade_pipelines.ensure_lut3d(
                    &self.gpu.device,
                    post_shader,
                    &self.gpu.post_bind_group_layout,
                    self.gpu.format,
                );
                grade.prepare_lut3d(
                    &self.gpu.device,
                    &self.gpu.queue,
                    layout,
                    lut.as_ref(),
                    options.weather,
                );
            }
        }
        self.prepare_scene_pipelines(
            instances,
            lods,
            sorted_transparent,
            options,
            plan.active(Phase::ScatterMrt),
            plan.active(Phase::DecalSeed),
            plan.active(Phase::Refraction),
            plan.active(Phase::Effects),
            plan.active(Phase::Grade),
        );
        if plan.active(Phase::ScatterMrt) {
            let old = self.targets.scattering.take();
            self.targets.scattering = Some(sss::ScatterPass::prepare(
                self,
                old,
                viewport,
                plan,
                scatter_keys,
            ));
        }
        if plan.active(Phase::Mirror) {
            let old = self.targets.mirror.take();
            self.targets.mirror = Some(planar_reflection::Mirror::prepare(
                self,
                old,
                viewport,
                uniform,
                water_planes,
                instances,
                lods,
            ));
        }
        mask_target
    }
}
