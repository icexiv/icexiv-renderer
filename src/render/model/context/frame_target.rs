use super::*;

#[derive(Default, Debug)]
pub(crate) struct FrameExecutionStats {
    /// Logical stages in submission order. A physical pass can combine adjacent stages.
    pub passes: Vec<&'static str>,
    pub render_passes: usize,
    /// New snapshot, depth, lens and particle groups, excluding persistent target setup.
    pub new_bind_groups: usize,
    pub history_copy_bytes: u64,
    pub temporal_copy_bytes: u64,
    pub scene_resolves: usize,
    pub fur_copy_bytes: u64,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum Handle {
    View(wgpu::TextureView),
    Sampler(wgpu::Sampler),
    Buffer(wgpu::Buffer),
}

// wgpu handles identify resource generations, even when the size is unchanged.
// Only keep groups used in the last frame, so replacing a particle system
// cannot retain its instance buffer indefinitely.
pub(super) struct GenerationCache<K, V> {
    groups: HashMap<K, (V, bool)>,
    created: usize,
}
impl<K, V> Default for GenerationCache<K, V> {
    fn default() -> Self {
        Self {
            groups: HashMap::new(),
            created: 0,
        }
    }
}
impl<K: Eq + std::hash::Hash, V: Clone> GenerationCache<K, V> {
    fn get(&mut self, key: K, create: impl FnOnce() -> V) -> V {
        let entry = self.groups.entry(key).or_insert_with(|| {
            self.created += 1;
            (create(), true)
        });
        entry.1 = true;
        entry.0.clone()
    }
    pub fn finish(&mut self) -> usize {
        self.groups.retain(|_, (_, used)| std::mem::take(used));
        std::mem::take(&mut self.created)
    }
}
pub(super) type BindingCache =
    GenerationCache<(wgpu::BindGroupLayout, Vec<(u32, Handle)>), wgpu::BindGroup>;
impl BindingCache {
    pub fn bind(
        &mut self,
        device: &wgpu::Device,
        desc: &wgpu::BindGroupDescriptor<'_>,
    ) -> wgpu::BindGroup {
        let handles = desc
            .entries
            .iter()
            .map(|e| {
                (
                    e.binding,
                    match &e.resource {
                        wgpu::BindingResource::TextureView(v) => Handle::View((*v).clone()),
                        wgpu::BindingResource::Sampler(s) => Handle::Sampler((*s).clone()),
                        wgpu::BindingResource::Buffer(b) => {
                            debug_assert!(b.offset == 0 && b.size.is_none());
                            Handle::Buffer(b.buffer.clone())
                        }
                        _ => unreachable!("frame targets only bind individual resources"),
                    },
                )
            })
            .collect();
        self.get((desc.layout.clone(), handles), || {
            device.create_bind_group(desc)
        })
    }
}

#[test]
fn binding_cache_tracks_resource_generations() {
    let mut cache = GenerationCache::default();
    assert_eq!(cache.get((1, 2), || 10), 10);
    assert_eq!(cache.finish(), 1);
    assert_eq!(cache.get((1, 2), || panic!("unchanged")), 10);
    assert_eq!(cache.finish(), 0);
    assert_eq!(cache.get((1, 3), || 11), 11);
    assert_eq!(cache.finish(), 1);
    assert!(!cache.groups.contains_key(&(1, 2)));
}

pub(in crate::render::model) struct FrameEncoder {
    pub raw: wgpu::CommandEncoder,
    pub stats: FrameExecutionStats,
    pub(super) cache: BindingCache,
}
impl FrameEncoder {
    pub fn begin_render_pass<'a>(
        &'a mut self,
        desc: &wgpu::RenderPassDescriptor<'_>,
    ) -> wgpu::RenderPass<'a> {
        self.stats.render_passes += 1;
        self.raw.begin_render_pass(desc)
    }
}

pub(super) struct FrameTarget<'a> {
    pub post: &'a PostProcessState,
    pub depth: &'a wgpu::TextureView,
    pub output: &'a wgpu::TextureView,
    pub clear: wgpu::Color,
}

impl FrameTarget<'_> {
    pub fn begin_scene_pass<'a>(
        &self,
        encoder: &'a mut FrameEncoder,
        first: Phase,
        resolve: bool,
    ) -> wgpu::RenderPass<'a> {
        let (color, resolved) = self.post.scene_color_target();
        let clear = first == Phase::Opaque;
        let glare = !matches!(first, Phase::Vfx(_));
        let resolve_target = resolved.filter(|_| resolve);
        encoder.stats.scene_resolves += usize::from(resolve_target.is_some());
        let attachments = [
            Some(wgpu::RenderPassColorAttachment {
                view: color,
                resolve_target,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: if clear {
                        wgpu::LoadOp::Clear(self.clear)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            }),
            glare.then(|| {
                self.post.glare_attachment(if clear {
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
                } else {
                    wgpu::LoadOp::Load
                })
            }),
        ];
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(first.label()),
            color_attachments: &attachments[..1 + usize::from(glare)],
            depth_stencil_attachment: (!matches!(
                first,
                Phase::Vfx(VfxDrawSegment::Decal) | Phase::Diffusion
            ))
            .then_some(wgpu::RenderPassDepthStencilAttachment {
                view: self.depth,
                depth_ops: (first != Phase::Fog).then_some(wgpu::Operations {
                    load: if clear {
                        wgpu::LoadOp::Clear(1.)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        })
    }

    pub fn snapshot_scene(&self, encoder: &mut FrameEncoder, dst: &wgpu::Texture) {
        let src = &self.post.scene_texture;
        encoder
            .raw
            .copy_texture_to_texture(src.as_image_copy(), dst.as_image_copy(), src.size());
    }
    pub fn initialize_history(&self, encoder: &mut FrameEncoder) {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("initialize VFX history"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: self.post.history(),
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
    }
    // Work backwards from the scene texture consumed by bloom and inspection.
    // A two-pass lens chain can use both targets directly, with no snapshot.
    pub fn lens_pair(
        &self,
        encoder: &mut FrameEncoder,
        index: usize,
        count: usize,
    ) -> (&wgpu::TextureView, &wgpu::TextureView) {
        let p = self.post;
        if index == 0 && count % 2 == 1 {
            self.snapshot_scene(encoder, p.snapshot());
        }
        if (count - index) % 2 == 0 {
            (&p.scene_view, p.screen_input())
        } else {
            (p.screen_input(), &p.scene_view)
        }
    }
    pub fn post_process_write<'a>(
        &self,
        encoder: &'a mut FrameEncoder,
        label: &str,
        output: &wgpu::TextureView,
        clear: wgpu::Color,
    ) -> wgpu::RenderPass<'a> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(label),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: output,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        })
    }
    pub fn finish_post(
        &self,
        encoder: &mut FrameEncoder,
        blur: Option<&wgpu::RenderPipeline>,
        compose: Option<&wgpu::RenderPipeline>,
        grade: Option<(
            &grading::GradeTargets,
            &grading::GradePipelines,
            wgpu::TextureFormat,
        )>,
    ) {
        let p = self.post;
        if let Some(groups) = &p.blur_groups {
            for (label, group, output) in [
                ("bloom horizontal", &groups[0], &p.blur_a_view),
                ("bloom vertical", &groups[1], &p.blur_b_view),
            ] {
                let mut pass = self.post_process_write(encoder, label, output, wgpu::Color::BLACK);
                pass.set_pipeline(blur.unwrap());
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        {
            let group = if let Some(stars) = &p.stars {
                stars.draw(self, encoder);
                &stars.compose
            } else {
                &p.compose_bind_group
            };
            let mut pass =
                self.post_process_write(encoder, "compose", self.output, wgpu::Color::BLACK);
            if let Some((grade, pipelines, format)) = grade {
                grade.bind(&mut pass, pipelines, format);
            } else {
                pass.set_pipeline(compose.unwrap());
            }
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}
