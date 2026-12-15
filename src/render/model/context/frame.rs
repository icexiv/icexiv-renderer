use super::*;
struct PreparedFrame {
    plan: FramePlan,
    lods: Vec<FrameLod>,
    sorted_transparent: SortedSceneTransparentDraws,
    draws: Vec<(usize, VfxDrawItem)>,
    material_draws: Vec<(usize, VfxDrawItem)>,
    parallel_writer: Option<(usize, VfxDrawRange)>,
    mask_target: Option<wgpu::TextureView>,
    shadows: [Option<crate::assets::VfxPointShadow>; 2],
    stable_inverse_vp: [[f32; 4]; 4],
    previous: Option<(glam::Mat4, f32)>,
    focus: f32,
}
impl ModelRenderContext {
    #[cfg(all(test, feature = "gpu-tests", not(target_arch = "wasm32")))]
    pub(crate) fn frame_stats(&self) -> &FrameExecutionStats {
        &self.frame.stats
    }
    /// Merge document draw ranges from independently uploaded resource tables.
    /// Screen copies and soft/decal pass boundaries follow global draw order.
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
        auras: &[&WeaponVfxAuraResource],
        dissolves: &[&VfxDissolveResource],
    ) {
        let options = options.normalized();
        let frame = self.prepare_frame(
            instances, viewport, yaw, pitch, zoom, pan, options, batches, auras,
        );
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
        encoder.stats.new_bind_groups = encoder.cache.finish();
        self.targets.bindings = encoder.cache;
        self.frame.stats = encoder.stats;
        self.gpu.queue.submit([encoder.raw.finish()]);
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
                &self.targets.visibility_buffer,
                instances,
                lods,
                &frame.shadows,
            );
        }
        if plan.active(Phase::Shadow) || plan.active(Phase::Ssao) {
            self.targets.visibility.as_ref().unwrap().draw(
                encoder,
                &self.frame.camera_bind_group,
                &self.targets.visibility_buffer,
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
                &snapshot.mirror_view(),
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
                options,
                frame.focus,
            );
        }

        let blur_pipeline = &self
            .pipelines
            .blur_pipeline
            .as_ref()
            .expect("blur pipeline prepared")
            .gpu;

        target.finish_post(
            encoder,
            blur_pipeline,
            self.pipelines
                .compose_pipelines
                .get(&self.gpu.format)
                .map(|p| &p.gpu),
            self.targets
                .grade
                .as_ref()
                .filter(|_| plan.active(Phase::Grade)),
        );
    }

    fn upload_frame(
        &self,
        uniform: &CameraUniform,
        auras: &[&WeaponVfxAuraResource],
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
                filter: [options.color_grade_strength, 0., 0., 0.],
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
        auras: &[&WeaponVfxAuraResource],
    ) -> PreparedFrame {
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
        let effects = || {
            batches
                .iter()
                .flat_map(|batch| batch.scene_effects.iter().map(|(_, _, effect)| effect))
        };
        apply_quake(&mut uniform, effects());
        let focus = bounds_radius.max(0.1) * zoom.max(1.15);
        let stable_inverse_vp = uniform.inverse_view_proj;
        let previous =
            self.targets
                .temporal
                .advance(&mut uniform, options.taa_enabled, viewport, focus);
        let (filters, selected_parallel_document) = screen_filters(batches, &uniform);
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
            &self.gpu.camera_layout,
            &self.targets.visibility_buffer,
            &self.gpu.bg_noise_table,
            &mut uniform,
            batches,
        );
        if shadows.iter().any(Option::is_some) {
            if self.targets.point_shadow_pass.is_none() {
                self.targets.point_shadow_pass = Some(point_shadow::PointShadowPass::new(self));
            }
            self.targets.point_shadow_pass.as_ref().unwrap().prepare(
                &self.gpu.queue,
                &mut uniform,
                &shadows,
            );
        }
        let camera_depth_row = preview_camera_depth_row(&uniform);
        self.frame.view_projection = uniform.view_proj;
        if let Some(draws) = &mut self.frame.surface_draws {
            draws.clear();
        }
        let eye = glam::Vec3::from_slice(&uniform.camera_position);
        let lods: Vec<_> = instances
            .iter()
            .map(|instance| instance.select_lods(eye, options.lod_override))
            .collect();
        let plane = planar_reflection::dominant(instances, &lods, options);
        if let Some(p) = plane {
            uniform.water_plane = p.to_array();
        }
        let mut skin_culls = Vec::new();
        if options.debug_mode == ModelDebugMode::Final
            && options.skin_screen_diffusion
            && options.skin_diffusion_strength > 0.
        {
            for (m, lod) in instances
                .iter()
                .zip(&lods)
                .filter(|(m, _)| m.surfaces_visible && m.asset.has_skin)
            {
                for b in m.batches_for_lod(lod).filter(|b| sss::skin(b)) {
                    skin_culls.push((b.layout, !b.render_backfaces()));
                }
            }
        }
        let diffuse = !skin_culls.is_empty();
        let has_water_decals = batches.iter().any(|b| {
            b.decal_draw_ranges
                .iter()
                .any(|r| matches!(r.depth_type, 1 | 2))
        }) && instances.iter().zip(&lods).any(|(m, lod)| {
            m.surfaces_visible && m.batches_for_lod(lod).any(receives_water_decals)
        });
        let draws = ordered_vfx_batches(batches, camera_depth_row, has_water_decals);
        self.upload_frame(&uniform, auras, options);
        let sorted_transparent = sorted_scene_transparent_triangles(
            instances,
            &lods,
            -glam::Vec3::from_slice(&uniform.view_dir),
        );
        let weighted = |draw: &SceneTransparentDraw| {
            let instance = instances[draw.instance_index];
            instance.surfaces_visible
                && oit::eligible(&instance.asset.draw_batches[draw.batch_index], options)
        };
        let has_oit = options.weighted_oit && sorted_transparent.draws.iter().any(weighted);
        let has_fog = options.vertical_fog_opacity.iter().any(|&v| v > 0.)
            && instances.iter().zip(&lods).any(|(instance, lod)| {
                instance.surfaces_visible
                    && instance.vertical_fog_gain > 0.
                    && instance
                        .batches_for_lod(lod)
                        .any(|batch| batch.pass() == PreparedRenderPass::VerticalFog)
            });
        for (instance, indices) in instances.iter().zip(&sorted_transparent.indices) {
            if !indices.is_empty() {
                self.gpu.queue.write_buffer(
                    &instance.transparent_index_buffer,
                    0,
                    bytemuck::cast_slice(indices),
                );
            }
        }
        let viewport = [viewport[0].max(1), viewport[1].max(1)];
        self.ensure_post_process_targets(viewport);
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
        let grade_enabled = options.color_grade_strength > 0.
            && (self.gpu.custom_lut.is_some() || options.weather.is_some());
        let mut additive = false;
        let mut dither = false;
        for (m, lod) in instances
            .iter()
            .zip(&lods)
            .filter(|(m, _)| m.surfaces_visible)
        {
            for batch in m.batches_for_lod(lod) {
                additive |= batch.pass().uses_additive_pipeline();
                dither |= options.dither_depth_prepass && batch.uses_dither_depth_prepass();
            }
        }
        let features = frame_plan::Features {
            point: shadows.iter().any(Option::is_some),
            material: !material_draws.is_empty(),
            water: has_water_decals,
            mirror: plane.is_some() && has_refraction,
            diffuse,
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
        let plan = FramePlan::build(
            options,
            features,
            &sorted_transparent.draws,
            |d| has_oit && weighted(d),
            &draws,
            batches,
        );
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
            skin_culls,
        );
        PreparedFrame {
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
        }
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
        skin_culls: Vec<(MaterialLayoutKind, bool)>,
    ) -> Option<wgpu::TextureView> {
        let casters = || {
            instances
                .iter()
                .zip(lods)
                .filter(|(m, _)| m.surfaces_visible)
                .flat_map(|(m, lod)| m.batches_for_lod(lod))
        };
        if let Some(mut pass) = self.targets.visibility.take() {
            for b in casters().filter(|b| {
                b.draw_role.renders_in_main_pass()
                    && matches!(
                        b.pass(),
                        PreparedRenderPass::Opaque | PreparedRenderPass::Cutout
                    )
            }) {
                pass.prepare_layout(self, b.layout);
            }
            self.targets.visibility = Some(pass);
        }
        if let Some(mut pass) = self.targets.point_shadow_pass.take() {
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
                &self.gpu.device,
                viewport,
                self.gpu.msaa_samples,
            );
        }
        if plan.active(Phase::Fog) && self.targets.vertical_fog.is_none() {
            self.targets.vertical_fog = Some(VerticalFogPass::new(self));
        }
        if plan.active(Phase::Refraction) {
            if let Some(refraction) = &mut self.targets.refraction {
                refraction.resize(
                    &self.gpu.device,
                    &self.frame.camera_buffer,
                    &self.targets.visibility_buffer,
                    &self.gpu.bg_noise_table,
                    viewport,
                    plan.active(Phase::Mirror),
                );
            } else {
                self.targets.refraction = Some(RefractionPass::new(
                    self,
                    viewport,
                    plan.active(Phase::Mirror),
                ));
            }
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
                pass.prepare_layout(self, b.layout);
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
        if plan.active(Phase::Lens) && self.targets.lens.is_none() {
            self.targets.lens = Some(lens::LensPass::new(&self.gpu.device, self.gpu.msaa_samples));
        }
        if options.taa_enabled {
            self.targets.lens.as_mut().unwrap().prepare_history(
                &self.gpu.device,
                self.targets.post_process.as_ref().unwrap(),
            );
        }
        if plan.active(Phase::Grade) {
            if self.targets.grade.is_none() {
                self.ensure_post_shader();
                let post_shader = self
                    .pipelines
                    .post_shader
                    .as_ref()
                    .expect("post shader initialized");
                self.targets.grade = Some(grading::GradePass::new(
                    &self.gpu.device,
                    post_shader,
                    &self.gpu.post_bind_group_layout,
                    self.gpu.format,
                ));
            }
            self.targets.grade.as_mut().unwrap().prepare(
                &self.gpu.device,
                &self.gpu.queue,
                self.gpu.custom_lut.as_ref(),
                options.weather,
            );
        }
        self.prepare_scene_pipelines(
            instances,
            lods,
            sorted_transparent,
            options,
            plan.active(Phase::DecalSeed),
            plan.active(Phase::Refraction),
            plan.active(Phase::Effects),
            plan.active(Phase::Grade),
        );
        if plan.active(Phase::Diffusion) {
            let old = self.targets.diffusion.take();
            self.targets.diffusion = Some(sss::Diffusion::prepare(self, old, viewport, skin_culls));
        }
        if plan.active(Phase::Mirror) {
            let old = self.targets.mirror.take();
            self.targets.mirror = Some(planar_reflection::Mirror::prepare(
                self, old, viewport, uniform, instances, lods,
            ));
        }
        mask_target
    }
}
