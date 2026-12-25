use super::*;
pub(super) fn solid_batches<'a>(
    instance: &'a ModelInstance,
    lod: &'a FrameLod,
) -> impl Iterator<Item = &'a DrawBatch> {
    [PreparedRenderPass::Opaque, PreparedRenderPass::Cutout]
        .into_iter()
        .flat_map(move |phase| {
            instance
                .batches_for_lod(lod)
                .filter(move |b| b.solid_pass() == Some(phase))
        })
}

pub(super) struct SceneView<'a> {
    pub instances: &'a [&'a ModelInstance],
    pub lods: &'a [FrameLod],
    pub auras: &'a [&'a ModelVfxAuraResource],
    pub dissolves: &'a [&'a VfxDissolveResource],
    pub options: ModelRenderOptions,
    pub sorted: &'a SortedSceneTransparentDraws,
}

impl ModelRenderContext {
    pub(super) fn draw_view(
        &self,
        encoder: &mut FrameEncoder,
        target: &FrameTarget,
        plan: &FramePlan,
        view: &SceneView,
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        let SceneView {
            instances,
            lods,
            sorted: sorted_transparent,
            ..
        } = *view;
        let depth_view = target.depth;
        let fog_depth = self
            .targets
            .vertical_fog
            .as_ref()
            .filter(|_| plan.active(Phase::Fog))
            .map(|fog| fog.bind_depth(&self.gpu.device, depth_view, &mut encoder.cache));
        let refraction_pass = self
            .targets
            .refraction
            .as_ref()
            .filter(|_| plan.active(Phase::Refraction));
        let mut nodes = plan.nodes.as_slice();
        while let Some((node, tail)) = nodes.split_first() {
            nodes = tail;
            match node.phase {
                Phase::ScatterMrt => self.targets.scattering.as_ref().unwrap().draw(
                    encoder,
                    self,
                    target,
                    view,
                    node.resolve,
                    capture,
                ),
                Phase::FurSnapshot
                | Phase::FurDirectional
                | Phase::FurFinish
                | Phase::Diffusion => self.targets.scattering.as_ref().unwrap().filter(
                    encoder,
                    self,
                    target,
                    node.phase,
                    node.resolve,
                ),
                Phase::Refraction => {
                    let refraction = refraction_pass.unwrap();
                    let caustics = sorted_transparent.draws.iter().find_map(|draw| {
                        let instance = instances[draw.instance_index];
                        let batch = &instance.asset.draw_batches[draw.batch_index];
                        (instance.surfaces_visible
                            && batch.prepared_material.shader_family == MaterialShaderFamily::Water)
                            .then_some(instance.asset.water_caustics.as_ref())
                            .flatten()
                    });
                    refraction.capture(self, caustics, encoder, target, depth_view);
                }
                Phase::Accumulate => {
                    let mut pass = self
                        .targets
                        .oit
                        .as_ref()
                        .unwrap()
                        .begin(encoder, depth_view);
                    let mut state = PassStateCache::default();
                    self.draw_transparent_run(
                        &mut pass,
                        &mut state,
                        view,
                        &sorted_transparent.draws[node.range.clone()],
                        refraction_pass,
                        capture,
                    );
                }
                Phase::Fog => {
                    let mut pass = target.begin_scene_pass(encoder, node.phase, node.resolve);
                    pass.set_bind_group(0, &self.frame.camera_bind_group, &[]);
                    self.targets.vertical_fog.as_ref().unwrap().draw_meshes(
                        &mut pass,
                        fog_depth.as_ref(),
                        instances,
                        lods,
                        capture,
                    );
                }
                Phase::Opaque
                | Phase::DitherDepth
                | Phase::FogBlend
                | Phase::Composite
                | Phase::Transparent
                | Phase::Additive => {
                    // Coalesce adjacent draws sharing the scene attachments, including
                    // sorted runs immediately following an OIT composite.
                    let count = nodes
                        .iter()
                        .take_while(|n| matches!(n.phase, Phase::Transparent | Phase::Additive))
                        .count();
                    let (more, rest) = nodes.split_at(count);
                    nodes = rest;
                    let mut render_pass = target.begin_scene_pass(
                        encoder,
                        node.phase,
                        more.last().unwrap_or(node).resolve,
                    );
                    let mut state = PassStateCache::default();
                    for draw in std::iter::once(node).chain(more) {
                        state.set_bind_group0(&mut render_pass, &self.frame.camera_bind_group);
                        match draw.phase {
                            Phase::DitherDepth => {
                                for (index, instance) in instances.iter().enumerate() {
                                    if !instance.surfaces_visible
                                        || instance.asset.index_buffer.size() == 0
                                        || instance.asset.vertex_buffer.size() == 0
                                    {
                                        continue;
                                    }
                                    state.set_vertex_buffer(
                                        &mut render_pass,
                                        &instance.asset.vertex_buffer,
                                    );
                                    state.set_index_buffer(
                                        &mut render_pass,
                                        &instance.asset.index_buffer,
                                    );
                                    self.draw_dither_depth(
                                        &mut render_pass,
                                        &mut state,
                                        view,
                                        index,
                                        capture,
                                    );
                                }
                            }
                            Phase::Opaque => self.draw_opaque(
                                &mut render_pass,
                                &mut state,
                                view,
                                plan,
                                capture,
                            ),
                            Phase::FogBlend => {
                                self.targets
                                    .vertical_fog
                                    .as_ref()
                                    .unwrap()
                                    .draw_meshes(&mut render_pass, None, instances, lods, capture);
                                state.reset();
                            }
                            Phase::Composite => {
                                self.targets
                                    .oit
                                    .as_ref()
                                    .unwrap()
                                    .composite(&mut render_pass);
                                state.reset();
                            }
                            Phase::Transparent => self.draw_transparent_run(
                                &mut render_pass,
                                &mut state,
                                view,
                                &sorted_transparent.draws[draw.range.clone()],
                                refraction_pass,
                                capture,
                            ),
                            Phase::Additive => {
                                self.draw_additive(&mut render_pass, &mut state, view, capture)
                            }
                            _ => unreachable!(),
                        }
                    }
                }
                _ => {}
            }
        }
    }
    fn draw_opaque<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        state: &mut PassStateCache<'a>,
        view: &SceneView<'a>,
        plan: &FramePlan,
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        let SceneView {
            instances,
            lods,
            auras,
            dissolves,
            options,
            ..
        } = *view;
        let sample_count = self.gpu.msaa_samples;
        let material_pass = self
            .targets
            .material_decals
            .as_ref()
            .filter(|_| plan.active(Phase::DecalSeed));
        let scatter = plan.active(Phase::ScatterMrt);
        let has_refraction = plan.active(Phase::Refraction);
        if options.weather.is_some() && options.background_color.is_none() {
            let layers = self.sky_layers(options);
            if let Some(sky) = layers {
                render_pass.set_bind_group(1, &sky.group, &[]);
            }
            render_pass.set_pipeline(
                self.pipelines
                    .sky_pipelines
                    .get(&(self.gpu.msaa_samples, layers.is_some()))
                    .expect("sky pipeline prepared"),
            );
            render_pass.draw(0..3, 0..1);
            state.reset();
        }
        let debug = options.debug_mode != ModelDebugMode::Final;
        let mut last_solid_key: Option<(MaterialLayoutKind, bool, bool)> = None;
        let mut last_solid_pipeline: Option<&'a SurfacePipeline> = None;
        for (index, &instance) in instances.iter().enumerate() {
            if !instance.surfaces_visible
                || instance.asset.index_buffer.size() == 0
                || instance.asset.vertex_buffer.size() == 0
            {
                continue;
            }
            state.set_vertex_buffer(render_pass, &instance.asset.vertex_buffer);
            state.set_index_buffer(render_pass, &instance.asset.index_buffer);

            // Fill the inflated back faces first so the visible surface always
            // covers its own hull, including thin or double-sided geometry.
            state.set_bind_group0(render_pass, &self.frame.camera_bind_group);
            for batch in instance.batches_for_lod(&lods[index]).filter(|batch| {
                options.debug_mode == ModelDebugMode::Final && batch.uses_outline_pass()
            }) {
                self.pipelines.model_pipelines[&ModelPipelineKey::Outline {
                    layout: batch.layout,
                    sample_count,
                }]
                    .draw_cached(
                        render_pass,
                        state,
                        (index, instance),
                        batch,
                        None,
                        auras,
                        dissolves,
                        capture,
                    );
            }

            for batch in solid_batches(instance, &lods[index]) {
                if scatter && sss::active(batch, options).any() {
                    continue;
                }
                let pass = material_pass.filter(|_| receives_material_decals(batch));
                state.set_bind_group0(
                    render_pass,
                    pass.map_or(&self.frame.camera_bind_group, |p| &p.camera),
                );
                let cull_backfaces = !batch.render_backfaces();
                let solid_key = (batch.layout, cull_backfaces, pass.is_some());
                let pipeline = if last_solid_key == Some(solid_key) {
                    last_solid_pipeline.unwrap()
                } else {
                    let resolved = if let Some(p) = pass {
                        let key = (batch.layout, debug);
                        &p.lighting[&key][usize::from(cull_backfaces)]
                    } else {
                        &self.pipelines.model_pipelines[&ModelPipelineKey::Surface {
                            layout: batch.layout,
                            debug,
                            blend: ModelPipelineBlend::Opaque,
                            lightshaft: false,
                            cull_backfaces,
                            sample_count,
                        }]
                    };
                    last_solid_key = Some(solid_key);
                    last_solid_pipeline = Some(resolved);
                    resolved
                };
                pipeline.draw_cached(
                    render_pass,
                    state,
                    (index, instance),
                    batch,
                    None,
                    auras,
                    dissolves,
                    capture,
                );
            }
            if !has_refraction && !scatter {
                self.draw_dither_depth(render_pass, state, view, index, capture);
            }
        }
    }
    fn draw_dither_depth<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        state: &mut PassStateCache<'a>,
        view: &SceneView<'a>,
        index: usize,
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        let SceneView {
            instances,
            lods,
            auras,
            dissolves,
            options,
            ..
        } = *view;
        let instance = instances[index];
        let sample_count = self.gpu.msaa_samples;
        state.set_bind_group0(render_pass, &self.frame.camera_bind_group);
        for batch in instance
            .batches_for_lod(&lods[index])
            .filter(|batch| options.dither_depth_prepass && batch.uses_dither_depth_prepass())
        {
            let pipeline = &self.pipelines.model_pipelines[&ModelPipelineKey::Surface {
                layout: batch.layout,
                debug: options.debug_mode != ModelDebugMode::Final,
                blend: ModelPipelineBlend::DitherDepth,
                lightshaft: false,
                cull_backfaces: !batch.render_backfaces(),
                sample_count,
            }];
            pipeline.draw_cached(
                render_pass,
                state,
                (index, instance),
                batch,
                None,
                auras,
                dissolves,
                capture,
            );
        }
    }
    fn draw_transparent_run<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        state: &mut PassStateCache<'a>,
        view: &SceneView<'a>,
        run: &[SceneTransparentDraw],
        refraction_pass: Option<&'a RefractionPass>,
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        let SceneView {
            instances,
            auras,
            dissolves,
            options,
            ..
        } = *view;
        let sample_count = self.gpu.msaa_samples;
        state.set_bind_group0(render_pass, &self.frame.camera_bind_group);
        #[derive(Clone, Copy, PartialEq, Eq)]
        struct TransparentPipeCacheKey {
            layout: MaterialLayoutKind,
            cull_backfaces: bool,
            dithered: bool,
            refract: bool,
            pass: PreparedRenderPass,
            shader_family: MaterialShaderFamily,
            oit: bool,
        }
        let mut last_pipe_key: Option<TransparentPipeCacheKey> = None;
        let mut last_pipeline: Option<&'a SurfacePipeline> = None;
        for draw in run {
            let Some(instance) = instances.get(draw.instance_index) else {
                continue;
            };
            if !instance.surfaces_visible {
                continue;
            }
            let Some(batch) = instance.asset.draw_batches.get(draw.batch_index) else {
                continue;
            };
            state.set_vertex_buffer(render_pass, &instance.asset.vertex_buffer);
            let index_buffer = if draw.static_indices {
                instance
                    .asset
                    .static_transparent_index_buffer
                    .as_ref()
                    .unwrap_or(&instance.transparent_index_buffer)
            } else {
                &instance.transparent_index_buffer
            };
            state.set_index_buffer(render_pass, index_buffer);
            let dithered = options.dither_depth_prepass && batch.uses_dither_depth_prepass();
            let refract =
                refraction_pass.filter(|_| refraction::uses_screen_refraction(batch, options));
            state.set_bind_group0(
                render_pass,
                refract.map_or(&self.frame.camera_bind_group, |r| &r.camera_bind_group),
            );
            let pipe_key = TransparentPipeCacheKey {
                layout: batch.layout,
                cull_backfaces: !batch.render_backfaces(),
                dithered,
                refract: refract.is_some(),
                pass: batch.pass(),
                shader_family: batch.prepared_material.shader_family,
                oit: oit::eligible(batch, options),
            };
            let pipeline = if last_pipe_key == Some(pipe_key) {
                last_pipeline.unwrap()
            } else {
                let resolved = if refract.is_some() {
                    self.pipelines
                        .refraction_pipelines
                        .pipeline_for(batch, dithered, sample_count)
                } else {
                    let key = Self::transparent_pipeline_key(batch, options, dithered, sample_count);
                    &self.pipelines.model_pipelines[&key]
                };
                last_pipe_key = Some(pipe_key);
                last_pipeline = Some(resolved);
                resolved
            };
            let sorted_indices = draw.index_start..draw.index_start + draw.index_count;
            pipeline.draw_cached(
                render_pass,
                state,
                (draw.instance_index, instance),
                batch,
                Some(sorted_indices),
                auras,
                dissolves,
                capture,
            );
        }
    }
    fn draw_additive<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        state: &mut PassStateCache<'a>,
        view: &SceneView<'a>,
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        let SceneView {
            instances,
            lods,
            auras,
            dissolves,
            options,
            ..
        } = *view;
        let sample_count = self.gpu.msaa_samples;
        for (index, &instance) in instances.iter().enumerate() {
            if !instance.surfaces_visible
                || instance.asset.index_buffer.size() == 0
                || instance.asset.vertex_buffer.size() == 0
            {
                continue;
            }
            state.set_vertex_buffer(render_pass, &instance.asset.vertex_buffer);
            state.set_index_buffer(render_pass, &instance.asset.index_buffer);
            for batch in instance
                .batches_for_lod(&lods[index])
                .filter(|batch| batch.pass().uses_additive_pipeline())
            {
                let dedicated = lightshaft_uses_dedicated_pipeline(options.debug_mode);
                let pipeline = &self.pipelines.model_pipelines[&ModelPipelineKey::Surface {
                    layout: batch.layout,
                    debug: options.debug_mode != ModelDebugMode::Final,
                    blend: ModelPipelineBlend::Additive,
                    lightshaft: dedicated,
                    cull_backfaces: !batch.render_backfaces(),
                    sample_count,
                }];
                pipeline.draw_cached(
                    render_pass,
                    state,
                    (index, instance),
                    batch,
                    None,
                    auras,
                    dissolves,
                    capture,
                );
            }
        }
    }
}
