//! GPU resources and per-frame upload for one action timeline.
use crate::assets::{VfxMeshInstance, VfxQuad};
use crate::render::model::VfxParticleStyle;
use crate::scene::timeline::ActionPlayer;

#[derive(Default)]
pub(crate) struct ActionAuraHost<'a> {
    pub targets: crate::assets::WeaponVfxModelTargets,
    pub models: [Vec<&'a crate::render::ModelInstance>; 4],
    pub summons: Vec<ActionSummon<'a>>,
}

pub(crate) struct ActionSummon<'a> {
    pub window: [f64; 2],
    pub path: &'a str,
    pub meshes: Vec<&'a crate::render::ModelInstance>,
}

impl ActionAuraHost<'_> {
    pub(crate) fn surfaces(&self) -> crate::render::model::ModelSkinHost<'_> {
        crate::render::model::ModelSkinHost {
            targets: &self.targets,
            models: self.models.each_ref().map(Vec::as_slice),
        }
    }
}

#[derive(Default)]
pub(crate) struct ActionGpuBatch {
    pub(crate) diagnostics: Vec<crate::diagnostics::DiagnosticEvent>,
    pub(crate) batch: Option<crate::render::VfxParticles>,
    pub(crate) aura_resources: Vec<Vec<crate::render::WeaponVfxAuraResource>>,
    active_auras: Vec<(usize, usize)>,
    pub(crate) dissolve_resources: Vec<Vec<crate::render::model::PreparedDissolve>>,
    active_dissolves: Vec<(usize, usize)>,
    quads: Vec<VfxQuad>,
    meshes: Vec<VfxMeshInstance>,
    quad_tone: Vec<bool>,
    mesh_tone: Vec<bool>,
    quad_styles: Vec<VfxParticleStyle>,
    mesh_styles: Vec<VfxParticleStyle>,
    quad_color: Vec<[f32; 4]>,
    mesh_color: Vec<[f32; 4]>,
}

impl ActionGpuBatch {
    pub(crate) fn active_dissolves(
        &self,
    ) -> impl Iterator<Item = &crate::render::model::VfxDissolveResource> {
        self.active_dissolves
            .iter()
            .map(|&(cue, index)| &self.dissolve_resources[cue][index].gpu)
    }
    pub(crate) fn active_auras(
        &self,
    ) -> impl Iterator<Item = &crate::render::WeaponVfxAuraResource> {
        self.active_auras
            .iter()
            .map(|&(c, r)| &self.aura_resources[c][r])
    }
    pub(crate) fn upload(
        &mut self,
        ctx: &crate::render::ModelRenderContext,
        action: &ActionPlayer,
        serial_base: usize,
    ) {
        let c = self;
        let Some(batch) = &mut c.batch else {
            return;
        };
        c.active_dissolves.clear();
        action.visit_dissolves(|cue, packet| {
            for (i, resource) in c.dissolve_resources[cue].iter().enumerate() {
                if action.summon_matches(cue, resource.target_list_index, resource.summon_index)
                    && resource.upload(ctx, packet, [0.; 3])
                {
                    c.active_dissolves.push((cue, i));
                }
            }
        });
        c.active_auras.clear();
        action.visit_auras(|cue, instance| {
            for (idx, resource) in c.aura_resources[cue].iter().enumerate() {
                if action.summon_matches(cue, resource.target_list_index, resource.summon_index)
                    && resource.particle_index == instance.particle_index
                    && resource.target_list_index
                        == instance
                            .aura_target_selector
                            .and_then(|v| usize::try_from(v).ok())
                    && instance
                        .aura_registered_target_slots
                        .is_some_and(|mask| mask & resource.slot_bit != 0)
                {
                    resource.upload_instance(ctx, &instance);
                    c.active_auras.push((cue, idx));
                }
            }
        });
        let capacity = batch.capacity();
        c.quads.clear();
        c.meshes.clear();
        c.quad_tone.clear();
        c.mesh_tone.clear();
        c.quad_styles.clear();
        c.mesh_styles.clear();
        c.quad_color.clear();
        c.mesh_color.clear();
        batch.clear_document_ranges();
        batch.scene_effects.clear();
        action.sample_scene_effects(batch, serial_base);
        let mut order_base = 0u64;
        let mut particle_base = 0;
        action.visit_packets(
            |position, sko, serial, definitions, qs, ms, materials, camera, color| {
                let max_order = qs
                    .iter()
                    .filter_map(|q| q.draw_order)
                    .chain(ms.iter().filter_map(|m| m.draw_order))
                    .max();
                let q_count = qs.len().min(capacity - c.quads.len());
                let m_count = ms.len().min(capacity - c.meshes.len());
                c.quad_color.extend(std::iter::repeat_n(color, q_count));
                c.mesh_color.extend(std::iter::repeat_n(color, m_count));
                c.quads.extend(qs.drain(..q_count).map(|mut q| {
                    let (tone, style) =
                        materials.sample(q.particle_index, q.position, position, camera);
                    c.quad_tone.push(tone);
                    c.quad_styles.push(style);
                    q.draw_order = q.draw_order.map(|order| order.saturating_add(order_base));
                    q.particle_index += particle_base;
                    q
                }));
                c.meshes.extend(ms[..m_count].iter().copied().map(|mut m| {
                    let (tone, style) =
                        materials.sample(m.particle_index, m.position, position, camera);
                    c.mesh_tone.push(tone);
                    c.mesh_styles.push(style);
                    m.draw_order = m.draw_order.map(|order| order.saturating_add(order_base));
                    m.particle_index += particle_base;
                    m
                }));
                if let Some(last) = max_order {
                    let end = order_base.saturating_add(last).saturating_add(1);
                    batch.register_document_range(
                        order_base..end,
                        position,
                        sko,
                        (serial_base + serial + 1) as u32,
                    );
                    // The gap stops a consecutive GPU draw run from merging two Documents.
                    order_base = end.saturating_add(1);
                }
                particle_base += definitions;
            },
        );
        batch.update_documents_with_styles(
            ctx,
            &c.quads,
            &c.quad_tone,
            &c.quad_color,
            &c.quad_styles,
        );
        batch.update_mesh_documents_with_styles(
            ctx,
            &c.meshes,
            &c.mesh_tone,
            &c.mesh_color,
            &c.mesh_styles,
        );
    }
}
