use super::*;

type Group = Option<wgpu::BindGroup>;
pub(super) struct ParticleBindings {
    pub scene: Group,
    pub material: Vec<Group>,
    decals: Vec<(Group, Group)>,
    source: Group,
    soft: Group,
}

impl ModelRenderContext {
    pub(super) fn particle_bindings(
        &self,
        cache: &mut BindingCache,
        plan: &FramePlan,
        batches: &[&VfxParticles],
        depth_view: &wgpu::TextureView,
    ) -> ParticleBindings {
        let post = self.targets.post_process.as_ref().unwrap();
        // Merged Vfx(Soft) passes can also contain Regular items in draw_order.
        let needs_scene = plan.active(Phase::Vfx(VfxDrawSegment::Regular))
            || plan.active(Phase::Vfx(VfxDrawSegment::Soft))
            || plan.active(Phase::Mask)
            || (plan.active(Phase::Mirror) && !batches.is_empty());
        let has_water_decals = plan.active(Phase::WaterDepth);
        let has_soft_vfx = plan.active(Phase::SoftDepth);
        let scene_entries = || {
            use wgpu::BindingResource::{Sampler, TextureView};
            let mut binding = 2;
            [
                TextureView(post.screen_input()),
                TextureView(post.history_input()),
                TextureView(&self.gpu.vfx_reflection_cube_view),
                Sampler(&self.gpu.vfx_reflection_sampler),
                TextureView(&self.gpu.vfx_portrait_view),
                Sampler(&self.gpu.vfx_portrait_sampler),
            ]
            .map(|resource| {
                let entry = wgpu::BindGroupEntry { binding, resource };
                binding += 1;
                entry
            })
        };
        let scene_copy_bind_group = needs_scene.then(|| {
            cache.bind(
                &self.gpu.device,
                &wgpu::BindGroupDescriptor {
                    label: Some("model vfx scene-copy bind group"),
                    layout: &self.gpu.vfx_scene_bind_group_layout,
                    entries: &scene_entries(),
                },
            )
        });
        let mut decal_group = |particles: &VfxParticles,
                               receiver_depth: &wgpu::TextureView,
                               scene_depth: &wgpu::TextureView| {
            let [
                screen,
                history,
                cube,
                cube_sampler,
                portrait,
                portrait_sampler,
            ] = scene_entries();
            cache.bind(
                &self.gpu.device,
                &wgpu::BindGroupDescriptor {
                    label: Some("model vfx decal projection bind group"),
                    layout: &self.gpu.vfx_decal_bind_group_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: particles.decal_instance_buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(receiver_depth),
                        },
                        screen,
                        history,
                        cube,
                        cube_sampler,
                        portrait,
                        portrait_sampler,
                        wgpu::BindGroupEntry {
                            binding: 8,
                            resource: wgpu::BindingResource::TextureView(scene_depth),
                        },
                    ],
                },
            )
        };
        let decal_groups: Vec<_> = batches
            .iter()
            .map(|b| {
                let scene = b
                    .decal_draw_ranges
                    .iter()
                    .any(|r| matches!(r.depth_type, 0 | 2))
                    .then(|| decal_group(b, depth_view, depth_view));
                let water = (has_water_decals
                    && b.decal_draw_ranges
                        .iter()
                        .any(|r| matches!(r.depth_type, 1 | 2)))
                .then(|| {
                    decal_group(
                        b,
                        &self.targets.water_receiver.as_ref().unwrap().depth,
                        depth_view,
                    )
                });
                (scene, water)
            })
            .collect();

        let material_pass = self
            .targets
            .material_decals
            .as_ref()
            .filter(|_| plan.active(Phase::DecalSeed));
        let material_groups: Vec<_> = batches
            .iter()
            .map(|b| {
                material_pass
                    .filter(|_| {
                        b.decal_draw_ranges
                            .iter()
                            .any(VfxDecalDrawRange::draws_into_main_gbuffer)
                    })
                    .map(|pass| decal_group(b, &pass.depth, &pass.depth))
            })
            .collect();

        let mut create_depth_bind_group =
            |layout: &wgpu::BindGroupLayout,
             binding: u32,
             sampled_depth: &wgpu::TextureView,
             label| {
                let [
                    screen,
                    history,
                    cube,
                    cube_sampler,
                    portrait,
                    portrait_sampler,
                ] = scene_entries();
                cache.bind(
                    &self.gpu.device,
                    &wgpu::BindGroupDescriptor {
                        label: Some(label),
                        layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding,
                                resource: wgpu::BindingResource::TextureView(sampled_depth),
                            },
                            screen,
                            history,
                            cube,
                            cube_sampler,
                            portrait,
                            portrait_sampler,
                        ],
                    },
                )
            };
        let soft_depth_view = has_soft_vfx.then(|| {
            post.soft_depth_view
                .as_ref()
                .expect("soft depth target is initialized")
        });
        let source_depth_bind_group = soft_depth_view.map(|_| {
            create_depth_bind_group(
                &self.gpu.vfx_depth_copy_bind_group_layout,
                if self.gpu.msaa_samples > 1 { 1 } else { 0 },
                depth_view,
                "model VFX source depth bind group",
            )
        });
        let soft_depth_bind_group = soft_depth_view.map(|view| {
            create_depth_bind_group(
                &self.gpu.vfx_soft_depth_bind_group_layout,
                0,
                view,
                "model VFX soft-particle depth bind group",
            )
        });

        ParticleBindings {
            scene: scene_copy_bind_group,
            material: material_groups,
            decals: decal_groups,
            source: source_depth_bind_group,
            soft: soft_depth_bind_group,
        }
    }
    pub(super) fn draw_particles(
        &self,
        encoder: &mut FrameEncoder,
        target: &FrameTarget,
        plan: &FramePlan,
        groups: &ParticleBindings,
        batches: &[&VfxParticles],
        draws: &[(usize, VfxDrawItem)],
    ) {
        let decal_groups = &groups.decals;
        let soft_depth_view = target.post.soft_depth_view.as_ref();
        let source_depth_bind_group = &groups.source;
        let soft_depth_bind_group = &groups.soft;
        for node in &plan.nodes {
            let std::ops::Range { start, end } = node.range.clone();
            match node.phase {
                Phase::Snapshot => target.snapshot_scene(encoder, target.post.snapshot()),
                Phase::SoftDepth => {
                    let mut depth_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("model VFX soft depth snapshot pass"),
                        color_attachments: &[],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: soft_depth_view.expect("soft segment requires a depth snapshot"),
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(1.0),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        occlusion_query_set: None,
                        timestamp_writes: None,
                        multiview_mask: None,
                    });
                    depth_pass.set_pipeline(
                        self.pipelines
                            .vfx_depth_copy_pipeline
                            .as_ref()
                            .expect("vfx depth copy pipeline prepared"),
                    );
                    depth_pass.set_bind_group(0, &self.frame.vfx_camera, &[]);
                    depth_pass.set_bind_group(1, &batches[draws[start].0].bind_groups[0], &[]);
                    depth_pass.set_bind_group(
                        2,
                        source_depth_bind_group
                            .as_ref()
                            .expect("soft segment requires source depth binding"),
                        &[],
                    );
                    depth_pass.draw(0..3, 0..1);
                }

                Phase::Vfx(segment) => {
                    let mut render_pass =
                        target.begin_scene_pass(encoder, node.phase, node.resolve);
                    if segment == VfxDrawSegment::Decal {
                        render_pass.set_bind_group(0, &self.frame.vfx_camera, &[]);
                        render_pass
                            .set_vertex_buffer(0, self.gpu.vfx_decal_vertex_buffer.slice(..));
                        render_pass.set_index_buffer(
                            self.gpu.vfx_decal_index_buffer.slice(..),
                            wgpu::IndexFormat::Uint16,
                        );
                        for &(i, item) in &draws[start..end] {
                            let vfx = batches[i];
                            let camera = self
                                .frame
                                .light_cameras
                                .group(i, vfx, item.draw_order())
                                .unwrap_or(&self.frame.vfx_camera);
                            render_pass.set_bind_group(0, camera, &[]);
                            let VfxDrawItem::Decal(range, receiver) = item else {
                                unreachable!("decal segment contains ordinary geometry");
                            };
                            let group = match receiver {
                                DecalReceiver::Material => {
                                    unreachable!("material decals precede lighting")
                                }
                                DecalReceiver::Scene => &decal_groups[i].0,
                                DecalReceiver::Water => &decal_groups[i].1,
                            };
                            render_pass.set_bind_group(
                                2,
                                group.as_ref().expect("decal receiver prepared"),
                                &[],
                            );
                            render_pass.set_pipeline(
                                self.pipelines
                                    .vfx_decal_pipelines
                                    .get(&range.blend_mode)
                                    .expect("vfx decal pipeline prepared"),
                            );
                            render_pass.set_bind_group(1, &vfx.bind_groups[range.group], &[]);
                            render_pass.draw_indexed(
                                0..VFX_DECAL_CUBE_INDICES.len() as u32,
                                0,
                                range.start..range.start + range.count,
                            );
                        }
                    } else {
                        render_pass.set_bind_group(0, &self.frame.vfx_camera, &[]);
                        let mut bound_soft: Option<bool> = None;
                        for &(i, item) in &draws[start..end] {
                            let is_soft = item.segment() == VfxDrawSegment::Soft;
                            if bound_soft != Some(is_soft) {
                                render_pass.set_bind_group(
                                    2,
                                    if is_soft {
                                        soft_depth_bind_group
                                            .as_ref()
                                            .expect("soft segment requires a depth-sampling binding")
                                    } else {
                                        groups.scene.as_ref().unwrap()
                                    },
                                    &[],
                                );
                                bound_soft = Some(is_soft);
                            }
                            self.draw_vfx_item(&mut render_pass, i, batches[i], item, None);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    pub(super) fn draw_parallel_mask(
        &self,
        encoder: &mut FrameEncoder,
        target: &wgpu::TextureView,
        scene_textures: &wgpu::BindGroup,
        batch: &VfxParticles,
        range: VfxDrawRange,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("AVFX parallel blur mask"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &self.frame.vfx_camera, &[]);
        pass.set_bind_group(1, &batch.bind_groups[range.group], &[]);
        pass.set_bind_group(2, scene_textures, &[]);
        pass.set_vertex_buffer(0, batch.instance_slice());
        for &cull in parallel_mask_cull_indices(&range) {
            pass.set_pipeline(
                &self.pipelines.parallel_mask_pipelines
                    [&(range.blend_mode, cull, range.screen_copy)],
            );
            pass.draw(0..6, range.start..range.start + 1);
        }
    }

    pub(super) fn draw_vfx_item<'pass>(
        &'pass self,
        render_pass: &mut wgpu::RenderPass<'pass>,
        index: usize,
        vfx: &'pass VfxParticles,
        item: VfxDrawItem,
        mirror_camera: Option<&wgpu::BindGroup>,
    ) {
        let camera = mirror_camera
            .or_else(|| {
                self.frame
                    .light_cameras
                    .group(index, vfx, item.draw_order())
            })
            .unwrap_or(&self.frame.vfx_camera);
        render_pass.set_bind_group(0, camera, &[]);
        match item {
            VfxDrawItem::Quad(range) => {
                render_pass.set_vertex_buffer(0, vfx.instance_slice());
                render_pass.set_bind_group(1, &vfx.bind_groups[range.group], &[]);
                if range.line_list {
                    let pipeline = self.vfx_pipeline(
                        VfxSoftPipelineKey {
                            geometry: VfxSoftGeometry::Line,
                            blend_mode: range.blend_mode,
                            cull_index: 0,
                            depth_mode: range.depth_mode,
                        },
                        range.soft_particle,
                        mirror_camera.is_some(),
                    );
                    render_pass.set_pipeline(pipeline);
                    render_pass.draw(
                        0..range.vertex_count,
                        range.start..range.start + range.count,
                    );
                } else {
                    let pipeline = |cull_index| {
                        self.vfx_pipeline(
                            VfxSoftPipelineKey {
                                geometry: VfxSoftGeometry::Quad,
                                blend_mode: range.blend_mode,
                                cull_index,
                                depth_mode: range.depth_mode,
                            },
                            range.soft_particle,
                            mirror_camera.is_some(),
                        )
                    };
                    if range.double_group.is_some() {
                        for cull_index in [1, 2] {
                            render_pass.set_pipeline(pipeline(cull_index));
                            render_pass.draw(
                                0..range.vertex_count,
                                range.start..range.start + range.count,
                            );
                        }
                    } else {
                        render_pass.set_pipeline(pipeline(vfx_cull_index(range.cull_mode)));
                        render_pass.draw(
                            0..range.vertex_count,
                            range.start..range.start + range.count,
                        );
                    }
                }
            }
            VfxDrawItem::Polyline(range) => {
                let pipeline = self.vfx_pipeline(
                    VfxSoftPipelineKey {
                        geometry: VfxSoftGeometry::Polyline,
                        blend_mode: range.blend_mode,
                        cull_index: vfx_cull_index(range.cull_mode),
                        depth_mode: range.depth_mode,
                    },
                    range.soft_particle,
                    mirror_camera.is_some(),
                );
                render_pass.set_pipeline(pipeline);
                render_pass.set_bind_group(1, &vfx.bind_groups[range.group], &[]);
                render_pass.draw(range.start..range.start + range.count, 0..1);
            }
            VfxDrawItem::Mesh(range) => {
                let Some(gpu_mesh) = vfx.meshes.get(range.mesh) else {
                    return;
                };
                if gpu_mesh.index_count == 0 {
                    return;
                }
                if let Some(target) = range.morph_mesh {
                    let Some(second) = vfx.meshes.get(target) else {
                        return;
                    };
                    render_pass.set_vertex_buffer(1, second.vertex_buffer.slice(..));
                }
                render_pass.set_vertex_buffer(0, gpu_mesh.vertex_buffer.slice(..));
                render_pass
                    .set_index_buffer(gpu_mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                render_pass.set_bind_group(1, &vfx.bind_groups[range.group], &[]);
                let pipeline = |cull_index| {
                    self.vfx_pipeline(
                        VfxSoftPipelineKey {
                            geometry: VfxSoftGeometry::Mesh {
                                morph: range.morph_mesh.is_some(),
                            },
                            blend_mode: range.blend_mode,
                            cull_index,
                            depth_mode: range.depth_mode,
                        },
                        range.soft_particle,
                        mirror_camera.is_some(),
                    )
                };
                if range.cull_mode == 3 {
                    for instance in range.start..range.start + range.count {
                        for cull_index in [1, 2] {
                            render_pass.set_pipeline(pipeline(cull_index));
                            render_pass.draw_indexed(
                                0..gpu_mesh.index_count,
                                0,
                                instance..instance + 1,
                            );
                        }
                    }
                } else {
                    render_pass.set_pipeline(pipeline(vfx_cull_index(range.cull_mode)));
                    render_pass.draw_indexed(
                        0..gpu_mesh.index_count,
                        0,
                        range.start..range.start + range.count,
                    );
                }
            }
            VfxDrawItem::Decal(..) => unreachable!("decal requires a depth-sampling pass"),
        }
    }
}
