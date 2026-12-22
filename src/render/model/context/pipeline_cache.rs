use super::*;
impl ModelRenderContext {
    pub(super) fn model_shader(
        &self,
        layout: MaterialLayoutKind,
        debug: bool,
    ) -> &wgpu::ShaderModule {
        self.pipelines.model_shaders[&layout][usize::from(debug)].get_or_init(|| {
            let device = &self.gpu.device;
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(&format!("{layout:?} debug={debug}")),
                source: wgpu::ShaderSource::Wgsl(layout.source(debug).into()),
            })
        })
    }

    pub(super) fn ensure_post_shader(&mut self) {
        if self.pipelines.post_shader.is_none() {
            self.pipelines.post_shader = Some(self.gpu.device.create_shader_module(
                wgpu::ShaderModuleDescriptor {
                    label: Some("model postprocess shader"),
                    source: wgpu::ShaderSource::Wgsl(
                        include_str!(concat!(env!("OUT_DIR"), "/postprocess.wgsl")).into(),
                    ),
                },
            ));
        }
    }

    pub(super) fn ensure_model_pipeline(&mut self, key: ModelPipelineKey) {
        if self.pipelines.model_pipelines.contains_key(&key) {
            return;
        }
        let (layout, debug) = match key {
            ModelPipelineKey::Surface { layout, debug, .. } => (layout, debug),
            ModelPipelineKey::Outline { layout, .. } => (layout, false),
        };
        let shader = self.model_shader(layout, debug);
        let pipeline = match key {
            ModelPipelineKey::Surface {
                blend,
                lightshaft,
                layout: _,
                debug: _,
                cull_backfaces,
                sample_count,
            } => {
                if lightshaft {
                    create_model_pipeline_with_fragment_entry(
                        &self.gpu.device,
                        shader,
                        &self.gpu.model_pipeline_layout[&layout],
                        key.label(),
                        blend,
                        "fs_lightshaft",
                        cull_backfaces,
                        sample_count,
                    )
                } else {
                    create_model_pipeline(
                        &self.gpu.device,
                        shader,
                        &self.gpu.model_pipeline_layout[&layout],
                        key.label(),
                        blend,
                        cull_backfaces,
                        sample_count,
                    )
                }
            }
            ModelPipelineKey::Outline {
                layout: _,
                sample_count,
            } => create_outline_pipeline(
                &self.gpu.device,
                shader,
                &self.gpu.model_pipeline_layout[&layout],
                key.label(),
                sample_count,
            ),
        };
        self.pipelines.model_pipelines.insert(key, pipeline);
    }

    pub(super) fn ensure_sky_pipeline(&mut self, options: ModelRenderOptions) {
        let textured = self.sky_layers(options).is_some();
        let samples = self.gpu.msaa_samples;
        if self
            .pipelines
            .sky_pipelines
            .contains_key(&(samples, textured))
        {
            return;
        }
        let shader = self
            .pipelines
            .sky_shader
            .get_or_insert_with(|| {
                self.gpu
                    .device
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some("environment sky"),
                        source: wgpu::ShaderSource::Wgsl(
                            include_str!(concat!(env!("OUT_DIR"), "/sky.wgsl")).into(),
                        ),
                    })
            })
            .clone();
        let pipeline = create_sky_pipeline(
            &self.gpu.device,
            &shader,
            &self.gpu.camera_layout,
            self.sky_layers(options).map(|s| &s.layout),
            samples,
        );
        self.pipelines
            .sky_pipelines
            .insert((samples, textured), pipeline);
    }

    pub(super) fn ensure_blur_pipeline(&mut self) {
        if self.pipelines.blur_pipeline.is_some() {
            return;
        }
        self.ensure_post_shader();
        let post_shader = self
            .pipelines
            .post_shader
            .as_ref()
            .expect("post shader initialized");
        self.pipelines.blur_pipeline = Some(create_post_pipeline(
            &self.gpu.device,
            post_shader,
            &self.gpu.post_pipeline_layout,
            "model-bloom-pass pipeline",
            "blur_fs",
            POST_FORMAT,
        ));
    }

    pub(super) fn ensure_compose_pipeline(&mut self) {
        let format = self.gpu.format;
        if self.pipelines.compose_pipelines.contains_key(&format) {
            return;
        }
        self.ensure_post_shader();
        let post_shader = self
            .pipelines
            .post_shader
            .as_ref()
            .expect("post shader initialized");
        let pipeline = create_post_pipeline(
            &self.gpu.device,
            post_shader,
            &self.gpu.post_pipeline_layout,
            "model compose pipeline",
            "compose_fs",
            format,
        );
        self.pipelines.compose_pipelines.insert(format, pipeline);
    }

    pub(super) fn ensure_scene_effect_pipeline(&mut self) {
        if self.pipelines.scene_effect_pipeline.is_some() {
            return;
        }
        self.ensure_post_shader();
        let post_shader = self
            .pipelines
            .post_shader
            .as_ref()
            .expect("post shader initialized");
        self.pipelines.scene_effect_pipeline = Some(create_post_pipeline(
            &self.gpu.device,
            post_shader,
            &self.gpu.post_pipeline_layout,
            "AVFX screen effect",
            "scene_effect_fs",
            POST_FORMAT,
        ));
    }

    pub(super) fn transparent_pipeline_key(
        batch: &DrawBatch,
        options: ModelRenderOptions,
        dithered: bool,
        sample_count: u32,
    ) -> ModelPipelineKey {
        let cull_backfaces = !batch.render_backfaces();
        let blend = if oit::eligible(batch, options) {
            ModelPipelineBlend::Weighted
        } else if batch.pass() == PreparedRenderPass::Glass {
            if batch.uses_additive_glass_pipeline(options.glass_blend_mode) {
                ModelPipelineBlend::Additive
            } else if dithered {
                ModelPipelineBlend::DitherAlpha
            } else {
                ModelPipelineBlend::Alpha
            }
        } else if batch.prepared_material.shader_family == MaterialShaderFamily::CharacterOcclusion
        {
            ModelPipelineBlend::Multiply
        } else if dithered {
            ModelPipelineBlend::DitherAlpha
        } else {
            ModelPipelineBlend::Alpha
        };
        ModelPipelineKey::Surface {
            layout: batch.layout,
            debug: options.debug_mode != ModelDebugMode::Final,
            blend,
            lightshaft: false,
            cull_backfaces,
            sample_count,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_scene_pipelines(
        &mut self,
        instances: &[&ModelInstance],
        lods: &[FrameLod],
        sorted_transparent: &SortedSceneTransparentDraws,
        options: ModelRenderOptions,
        scatter: bool,
        has_material_decals: bool,
        has_refraction: bool,
        has_filters: bool,
        grade_enabled: bool,
    ) {
        let sample_count = self.gpu.msaa_samples;
        if options.weather.is_some() && options.background_color.is_none() {
            self.ensure_sky_pipeline(options);
        }
        let dedicated_lightshaft = lightshaft_uses_dedicated_pipeline(options.debug_mode);
        for (index, &instance) in instances.iter().enumerate() {
            if !instance.surfaces_visible
                || instance.asset.index_buffer.size() == 0
                || instance.asset.vertex_buffer.size() == 0
            {
                continue;
            }
            for batch in instance.batches_for_lod(&lods[index]) {
                let cull_backfaces = !batch.render_backfaces();
                if options.debug_mode == ModelDebugMode::Final && batch.uses_outline_pass() {
                    self.ensure_model_pipeline(ModelPipelineKey::Outline {
                        layout: batch.layout,
                        sample_count,
                    });
                }
                match batch.pass() {
                    _ if batch.solid_pass().is_some() => {
                        if !(scatter && sss::active(batch, options).any()
                            || has_material_decals && receives_material_decals(batch))
                        {
                            self.ensure_model_pipeline(ModelPipelineKey::Surface {
                                layout: batch.layout,
                                debug: options.debug_mode != ModelDebugMode::Final,
                                blend: ModelPipelineBlend::Opaque,
                                lightshaft: false,
                                cull_backfaces,
                                sample_count,
                            });
                        }
                    }
                    pass if pass.uses_additive_pipeline() => {
                        self.ensure_model_pipeline(ModelPipelineKey::Surface {
                            layout: batch.layout,
                            debug: options.debug_mode != ModelDebugMode::Final,
                            blend: ModelPipelineBlend::Additive,
                            lightshaft: dedicated_lightshaft,
                            cull_backfaces,
                            sample_count,
                        });
                    }
                    _ => {}
                }
                if options.dither_depth_prepass && batch.uses_dither_depth_prepass() {
                    self.ensure_model_pipeline(ModelPipelineKey::Surface {
                        layout: batch.layout,
                        debug: options.debug_mode != ModelDebugMode::Final,
                        blend: ModelPipelineBlend::DitherDepth,
                        lightshaft: false,
                        cull_backfaces,
                        sample_count,
                    });
                }
            }
        }
        for draw in &sorted_transparent.draws {
            let Some(instance) = instances.get(draw.instance_index) else {
                continue;
            };
            if !instance.surfaces_visible {
                continue;
            }
            let Some(batch) = instance.asset.draw_batches.get(draw.batch_index) else {
                continue;
            };
            let dithered = options.dither_depth_prepass && batch.uses_dither_depth_prepass();
            if has_refraction && refraction::uses_screen_refraction(batch, options) {
                let shader = self.model_shader(batch.layout, false).clone();
                self.targets
                    .refraction
                    .as_mut()
                    .expect("refraction pass initialized")
                    .ensure_pipeline(&self.gpu.device, &shader, batch, dithered, sample_count);
            } else {
                let key = Self::transparent_pipeline_key(batch, options, dithered, sample_count);
                self.ensure_model_pipeline(key);
            }
        }
        if has_filters {
            self.ensure_scene_effect_pipeline();
        }
        if options.bloom_strength() > 0. {
            self.ensure_blur_pipeline();
        }
        if !grade_enabled {
            self.ensure_compose_pipeline();
        }
    }

    pub(super) fn ensure_vfx_shader(&mut self) {
        if self.pipelines.vfx_shader.is_none() {
            self.pipelines.vfx_shader = Some(self.gpu.device.create_shader_module(
                wgpu::ShaderModuleDescriptor {
                    label: Some("model vfx particle shader"),
                    source: wgpu::ShaderSource::Wgsl(
                        include_str!(concat!(env!("OUT_DIR"), "/vfx.wgsl")).into(),
                    ),
                },
            ));
        }
    }

    pub(super) fn ensure_vfx_depth_copy_pipeline(&mut self) {
        if self.pipelines.vfx_depth_copy_pipeline.is_some() {
            return;
        }
        self.ensure_vfx_shader();
        let vfx_shader = self.pipelines.vfx_shader.as_ref().unwrap();
        self.pipelines.vfx_depth_copy_pipeline = Some(self.gpu.device.create_render_pipeline(
            &wgpu::RenderPipelineDescriptor {
                label: Some("model VFX soft depth snapshot pipeline"),
                layout: Some(&self.gpu.vfx_soft_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: vfx_shader,
                    entry_point: Some("vs_depth_copy"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: vfx_shader,
                    entry_point: Some(if self.gpu.msaa_samples > 1 {
                        "fs_depth_copy_4x"
                    } else {
                        "fs_depth_copy_1x"
                    }),
                    targets: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth24Plus,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: self.gpu.msaa_samples,
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            },
        ));
    }

    pub(super) fn prepare_vfx_pipelines(&mut self, vfx: &VfxParticles, mirror: bool) {
        let mut standard = Vec::new();
        let mut soft = Vec::new();
        let mut decals = Vec::new();

        for range in &vfx.draw_ranges {
            let geometry = if range.line_list {
                VfxSoftGeometry::Line
            } else {
                VfxSoftGeometry::Quad
            };
            let single_cull = if range.line_list {
                0
            } else {
                vfx_cull_index(range.cull_mode)
            };
            let culls: &[usize] = if !range.line_list && range.double_group.is_some() {
                &[1, 2]
            } else {
                std::slice::from_ref(&single_cull)
            };
            let target = if range.soft_particle {
                &mut soft
            } else {
                &mut standard
            };
            for &cull_index in culls {
                target.push(VfxSoftPipelineKey {
                    geometry,
                    blend_mode: range.blend_mode,
                    cull_index,
                    depth_mode: range.depth_mode,
                });
            }
        }
        for range in &vfx.polyline_draw_ranges {
            let target = if range.soft_particle {
                &mut soft
            } else {
                &mut standard
            };
            target.push(VfxSoftPipelineKey {
                geometry: VfxSoftGeometry::Polyline,
                blend_mode: range.blend_mode,
                cull_index: vfx_cull_index(range.cull_mode),
                depth_mode: range.depth_mode,
            });
        }
        for range in &vfx.mesh_draw_ranges {
            let single_cull = vfx_cull_index(range.cull_mode);
            let culls: &[usize] = if range.cull_mode == 3 {
                &[1, 2]
            } else {
                std::slice::from_ref(&single_cull)
            };
            let target = if range.soft_particle {
                &mut soft
            } else {
                &mut standard
            };
            for &cull_index in culls {
                target.push(VfxSoftPipelineKey {
                    geometry: VfxSoftGeometry::Mesh {
                        morph: range.morph_mesh.is_some(),
                    },
                    blend_mode: range.blend_mode,
                    cull_index,
                    depth_mode: range.depth_mode,
                });
            }
        }
        for range in &vfx.decal_draw_ranges {
            decals.push(range.blend_mode);
        }

        if !standard.is_empty() || !soft.is_empty() {
            self.ensure_vfx_shader();
        }
        if mirror {
            for &key in standard.iter().chain(&soft) {
                if !self.pipelines.mirror_vfx.contains_key(&key) {
                    let pipeline = self.create_vfx_pipeline_for_key(key, false, true);
                    self.pipelines.mirror_vfx.insert(key, pipeline);
                }
            }
        }
        for key in standard {
            if !self.pipelines.vfx_pipelines.contains_key(&key) {
                let pipeline = self.create_vfx_pipeline_for_key(key, false, false);
                self.pipelines.vfx_pipelines.insert(key, pipeline);
            }
        }
        for key in soft {
            if !self.pipelines.vfx_soft_pipelines.contains_key(&key) {
                let pipeline = self.create_vfx_pipeline_for_key(key, true, false);
                self.pipelines.vfx_soft_pipelines.insert(key, pipeline);
            }
        }
        if !decals.is_empty() {
            if self.pipelines.vfx_decal_shader.is_none() {
                let src = if self.gpu.msaa_samples > 1 {
                    include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_4x.wgsl"))
                } else {
                    include_str!(concat!(env!("OUT_DIR"), "/vfx_decal_1x.wgsl"))
                };
                self.pipelines.vfx_decal_shader = Some(self.gpu.device.create_shader_module(
                    wgpu::ShaderModuleDescriptor {
                        label: Some("model vfx decal shader"),
                        source: wgpu::ShaderSource::Wgsl(src.into()),
                    },
                ));
            }
            for blend_mode in decals {
                if !self.pipelines.vfx_decal_pipelines.contains_key(&blend_mode) {
                    let shader = self.pipelines.vfx_decal_shader.as_ref().unwrap();
                    let pipeline =
                        self.gpu
                            .device
                            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                                label: Some(&format!("model vfx decal pipeline ({blend_mode:?})")),
                                layout: Some(&self.gpu.vfx_decal_pipeline_layout),
                                vertex: wgpu::VertexState {
                                    module: shader,
                                    entry_point: Some("vs_decal"),
                                    buffers: &[GpuVfxDecalVertex::LAYOUT],
                                    compilation_options: wgpu::PipelineCompilationOptions::default(
                                    ),
                                },
                                fragment: Some(wgpu::FragmentState {
                                    module: shader,
                                    entry_point: Some(blend_mode.decal_fragment_entry()),
                                    targets: &[Some(wgpu::ColorTargetState {
                                        format: POST_FORMAT,
                                        blend: blend_mode.blend_state(),
                                        write_mask: wgpu::ColorWrites::ALL,
                                    })],
                                    compilation_options: wgpu::PipelineCompilationOptions::default(
                                    ),
                                }),
                                primitive: wgpu::PrimitiveState {
                                    topology: wgpu::PrimitiveTopology::TriangleList,
                                    cull_mode: Some(wgpu::Face::Back),
                                    ..Default::default()
                                },
                                depth_stencil: None,
                                multisample: wgpu::MultisampleState {
                                    count: self.gpu.msaa_samples,
                                    ..Default::default()
                                },
                                multiview_mask: None,
                                cache: None,
                            });
                    self.pipelines
                        .vfx_decal_pipelines
                        .insert(blend_mode, pipeline);
                }
            }
        }
    }

    pub(super) fn prepare_parallel_mask_pipeline(
        &mut self,
        mode: VfxBlendMode,
        cull: usize,
        screen_copy: bool,
    ) {
        if self
            .pipelines
            .parallel_mask_pipelines
            .contains_key(&(mode, cull, screen_copy))
        {
            return;
        }
        self.ensure_vfx_shader();
        let shader = self.pipelines.vfx_shader.as_ref().unwrap();
        let mut blend = mode.blend_state();
        if let Some(blend) = &mut blend {
            // 0x1403881bf: stage > 8 accumulates source alpha. Add and
            // Screen preserve the existing alpha (0x140388138/162).
            blend.alpha = if screen_copy || matches!(mode, VfxBlendMode::Add | VfxBlendMode::Screen)
            {
                wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Zero,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Add,
                }
            } else {
                wgpu::BlendComponent::OVER
            };
        }
        let pipeline = self
            .gpu
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("AVFX parallel blur mask Quad"),
                layout: Some(&self.gpu.vfx_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_parallel_mask"),
                    buffers: &[GpuVfxQuad::LAYOUT],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(mode.fragment_entry()),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: POST_FORMAT,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode: match cull {
                        1 => Some(wgpu::Face::Front),
                        2 => Some(wgpu::Face::Back),
                        _ => None,
                    },
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            });
        self.pipelines
            .parallel_mask_pipelines
            .insert((mode, cull, screen_copy), pipeline);
    }

    pub(super) fn create_vfx_pipeline_for_key(
        &self,
        key: VfxSoftPipelineKey,
        soft: bool,
        mirror: bool,
    ) -> wgpu::RenderPipeline {
        let quad_buffers = [GpuVfxQuad::LAYOUT];
        let mesh_buffers = [GpuVfxMeshVertex::LAYOUT, GpuVfxMeshVertex::MORPH_LAYOUT];
        let (vertex_entry, buffers, topology) = match key.geometry {
            VfxSoftGeometry::Quad => (
                "vs_main",
                &quad_buffers[..],
                wgpu::PrimitiveTopology::TriangleList,
            ),
            VfxSoftGeometry::Line => (
                "vs_main",
                &quad_buffers[..],
                wgpu::PrimitiveTopology::LineList,
            ),
            VfxSoftGeometry::Polyline => (
                "vs_polyline",
                &[][..],
                wgpu::PrimitiveTopology::TriangleList,
            ),
            VfxSoftGeometry::Mesh { morph } => (
                if morph { "vs_morph_mesh" } else { "vs_mesh" },
                &mesh_buffers[..if morph { 2 } else { 1 }],
                wgpu::PrimitiveTopology::TriangleList,
            ),
        };
        let cull_mode = match key.cull_index {
            1 => Some(wgpu::Face::Front),
            2 => Some(wgpu::Face::Back),
            _ => None,
        };
        let vfx_shader = self
            .pipelines
            .vfx_shader
            .as_ref()
            .expect("vfx shader initialized");
        self.gpu
            .device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(&format!(
                    "model VFX {}pipeline {key:?}",
                    if soft { "soft " } else { "" }
                )),
                layout: Some(if soft {
                    &self.gpu.vfx_soft_pipeline_layout
                } else {
                    &self.gpu.vfx_pipeline_layout
                }),
                vertex: wgpu::VertexState {
                    module: vfx_shader,
                    entry_point: Some(vertex_entry),
                    buffers,
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: vfx_shader,
                    entry_point: Some(if soft {
                        key.blend_mode
                            .soft_fragment_entry(self.gpu.msaa_samples > 1)
                    } else {
                        key.blend_mode.fragment_entry()
                    }),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: POST_FORMAT,
                        blend: key.blend_mode.blend_state(),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology,
                    front_face: if mirror {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: Some(vfx_depth_state(key.depth_mode)),
                multisample: wgpu::MultisampleState {
                    count: if mirror { 1 } else { self.gpu.msaa_samples },
                    ..Default::default()
                },
                multiview_mask: None,
                cache: None,
            })
    }

    pub(super) fn vfx_pipeline(
        &self,
        key: VfxSoftPipelineKey,
        soft: bool,
        mirror: bool,
    ) -> &wgpu::RenderPipeline {
        let map = if mirror {
            &self.pipelines.mirror_vfx
        } else if soft {
            &self.pipelines.vfx_soft_pipelines
        } else {
            &self.pipelines.vfx_pipelines
        };
        map.get(&key)
            .expect("VFX pipelines are prepared before rendering")
    }
}
