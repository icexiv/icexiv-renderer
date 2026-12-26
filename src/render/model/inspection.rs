use super::*;
use std::ops::Range;
use std::sync::Arc;

/// One indexed surface draw, in submission order, after sorting and culling.
pub struct SurfaceDraw {
    pub instance: usize,
    pub batch: usize,
    pub lod: u8,
    pub indices: Range<u32>,
    pub sorted: bool,
    pub pipeline: Arc<PipelineInspection>,
}

pub(crate) fn draw_batch_index(instance: &ModelInstance, batch: &DrawBatch) -> usize {
    let base = instance.asset.draw_batches.as_ptr() as usize;
    let ptr = batch as *const DrawBatch as usize;
    let stride = std::mem::size_of::<DrawBatch>();
    if ptr >= base {
        let idx = (ptr - base) / stride;
        if idx < instance.asset.draw_batches.len()
            && std::ptr::eq(&instance.asset.draw_batches[idx], batch)
        {
            return idx;
        }
    }
    batch.material_bind_group_index
}

impl SurfacePipeline {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn draw_cached<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        state: &mut PassStateCache<'a>,
        (index, instance): (usize, &'a ModelInstance),
        batch: &DrawBatch,
        sorted: Option<Range<u32>>,
        auras: &'a [&'a ModelVfxAuraResource],
        dissolves: &'a [&'a VfxDissolveResource],
        capture: &mut Option<Vec<SurfaceDraw>>,
    ) {
        let is_sorted = sorted.is_some();
        let indices =
            sorted.unwrap_or_else(|| batch.index_start..batch.index_start + batch.index_count);
        state.set_pipeline(pass, &self.gpu);
        if draw_model_batch_range_cached(
            pass,
            state,
            &instance.joint_bind_group,
            &instance.asset.material_bind_groups,
            &instance.asset.surface_overlay_bind_groups,
            auras,
            dissolves,
            batch,
            indices.clone(),
        ) && let Some(draws) = capture
        {
            draws.push(SurfaceDraw {
                instance: index,
                lod: batch.lod,
                batch: draw_batch_index(instance, batch),
                indices,
                sorted: is_sorted,
                pipeline: self.state.clone(),
            });
        }
    }
}

/// Single-sample color outputs of the most recent scene submission. Borrow
/// these after `render_scene`; resizing replaces the underlying attachments.
pub struct FrameAttachments<'a> {
    pub scene: &'a wgpu::TextureView,
    pub bloom_horizontal: &'a wgpu::TextureView,
    pub bloom_vertical: &'a wgpu::TextureView,
    pub view_projection: [[f32; 4]; 4],
    pub bloom_pipeline: &'a PipelineInspection,
    pub compose_pipeline: &'a PipelineInspection,
}

impl ModelRenderContext {
    /// Opt in to retaining the most recent frame's indexed surface draws.
    pub fn capture_surface_draws(&mut self, enabled: bool) {
        self.frame.surface_draws = enabled.then(Vec::new);
    }
    pub(crate) fn captures_surface_draws(&self) -> bool {
        self.frame.surface_draws.is_some()
    }
    pub fn surface_draws(&self) -> &[SurfaceDraw] {
        self.frame.surface_draws.as_deref().unwrap_or_default()
    }
    pub fn frame_attachments(&self) -> Option<FrameAttachments<'_>> {
        let post = self.targets.post_process.as_ref()?;
        let bloom = self.pipelines.blur_pipeline.as_ref()?;
        let compose = self
            .pipelines
            .compose_pipelines
            .get(&self.gpu.format)
            .or_else(|| {
                self.targets.grade.as_ref().and_then(|g| {
                    self.pipelines
                        .grade_pipelines
                        .surface_pipeline(g.mode(), self.gpu.format)
                })
            })?;
        Some(FrameAttachments {
            scene: &post.scene_view,
            bloom_horizontal: &post.blur_a_view,
            bloom_vertical: &post.blur_b_view,
            view_projection: self.frame.view_projection,
            bloom_pipeline: &bloom.state,
            compose_pipeline: &compose.state,
        })
    }
}

/// Source index range before camera-dependent transparent sorting.
pub struct BatchInspection<'a> {
    pub lod: u8,
    pub indices: Range<u32>,
    pub material_slot: usize,
    pub material: &'a PreparedMaterial,
    pub dither_depth: bool,
    pub outline: bool,
}

impl ModelInstance {
    pub fn batches(&self) -> impl ExactSizeIterator<Item = BatchInspection<'_>> {
        self.asset.draw_batches.iter().map(|b| BatchInspection {
            lod: b.lod,
            indices: b.index_start..b.index_start + b.index_count,
            material_slot: b.material_slot,
            material: &b.prepared_material,
            dither_depth: b.uses_dither_depth_prepass(),
            outline: b.uses_outline_pass(),
        })
    }

    /// Allocated vertex, index, sorted transparent index and joint buffer sizes.
    pub fn buffer_sizes(&self) -> [u64; 4] {
        [
            self.asset.vertex_buffer.size(),
            self.asset.index_buffer.size(),
            self.transparent_index_buffer.size(),
            self.joint_buffer.size(),
        ]
    }
}
