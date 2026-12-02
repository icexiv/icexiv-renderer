mod noise;
use super::*;
use icexiv_avfx::{AvfxParticleTexture, VfxTextureRgba, sim::VfxDissolveInstance};

pub(crate) struct PreparedDissolve {
    pub attachment_index: usize,
    pub particle_index: usize,
    pub target_list_index: Option<usize>,
    pub(crate) summon_index: Option<usize>,
    pub slot_bit: u8,
    priority: u8,
    texture_indices: [i32; 2],
    pub gpu: crate::render::model::VfxDissolveResource,
}

impl PreparedDissolve {
    pub fn upload(
        &self,
        ctx: &ModelRenderContext,
        instance: &VfxDissolveInstance,
        offset: [f32; 3],
    ) -> bool {
        if self.particle_index != instance.particle_index
            || self.target_list_index != usize::try_from(instance.target_selector).ok()
            || self.slot_bit & instance.registered_target_slots == 0
            || self.texture_indices != instance.texture_indices
        {
            return false;
        }
        let mut rows = instance.parameters;
        for axis in 0..3 {
            rows[12][axis] -=
                rows[9][axis] * offset[0] + rows[10][axis] * offset[1] + rows[11][axis] * offset[2];
        }
        self.gpu
            .update(ctx.queue(), &rows, self.priority, instance.creation_order);
        true
    }
}

/// TC1 controls both maps' sampler even when its selected resource is null.
/// Disabling the stage selects the effect manager's procedural texture and sampler.
fn resolve_textures<'a>(
    tc1: Option<&AvfxParticleTexture>,
    indices: [i32; 2],
    textures: &'a [Option<VfxTextureRgba>],
) -> ([Option<&'a VfxTextureRgba>; 2], [i32; 2], i32) {
    let mut inputs = indices.map(|index| {
        usize::try_from(index)
            .ok()
            .and_then(|index| textures.get(index))
            .and_then(Option::as_ref)
    });
    if let Some(tc1) = tc1 {
        (
            inputs,
            [tc1.texture_border_u, tc1.texture_border_v],
            tc1.texture_filter,
        )
    } else {
        inputs[0] = Some(noise::builtin_noise());
        (inputs, [0, 0], 2)
    }
}

impl ModelRenderContext {
    pub(crate) fn prepare_dissolves(
        &self,
        attachment_index: usize,
        name: &str,
        file: &crate::assets::AvfxFile,
        textures: &[Option<crate::assets::VfxTextureRgba>],
        host: &ModelSkinHost<'_>,
        diagnostics: &mut Vec<String>,
    ) -> Vec<PreparedDissolve> {
        let mut result = Vec::new();
        for (particle_index, particle) in file.particles.iter().enumerate() {
            let AvfxParticleData::Dissolve(data) = &particle.data else {
                continue;
            };
            let tc1 = particle.texture_color1.as_ref().filter(|t| t.enabled);
            let td = particle.texture_distortion.as_ref().filter(|t| t.enabled);
            let distortion = td.map_or(-1, |t| t.texture_index);
            let mut source_indexes = tc1.map_or_else(
                || vec![-1],
                |t| {
                    let animated = [&t.tex_n, &t.tex_n_random]
                        .into_iter()
                        .flatten()
                        .any(|curve| !curve.keys.is_empty());
                    if t.tc1_builtin_source().is_none() && animated && !t.texture_list.is_empty() {
                        t.texture_list
                            .iter()
                            .take(t.texture_list.len() & 255)
                            .map(|i| i32::from(*i as u8 as i8))
                            .collect()
                    } else {
                        vec![t.tc1_static_texture()]
                    }
                },
            );
            source_indexes.sort_unstable();
            source_indexes.dedup();
            let mut slots = 0;
            for (slot_bit, path) in host.targets.model_skin_target_paths(data.dissolve_target) {
                let Some(owner) = host.models[slot_bit.trailing_zeros() as usize]
                    .iter()
                    .find(|m| m.accepts_dissolve_target(path))
                else {
                    continue;
                };
                slots |= slot_bit;
                for &index in &source_indexes {
                    let (inputs, borders, filter) =
                        resolve_textures(tc1, [index, distortion], textures);
                    match self.create_dissolve_resource(
                        owner,
                        path,
                        if slot_bit == 1 {
                            data.dissolve_target as u32 & 0x3e0
                        } else {
                            0
                        },
                        inputs,
                        borders,
                        filter,
                    ) {
                        Ok(gpu) => result.push(PreparedDissolve {
                            attachment_index,
                            particle_index,
                            target_list_index: None,
                    summon_index: None,
                            slot_bit,
                            priority: file.global.a_pri as u8,
                            texture_indices: [index, distortion],
                            gpu,
                        }),
                        Err(error) => diagnostics.push(format!(
                            "{name} Ptcl[{particle_index}] Dissolve {path}: {error}"
                        )),
                    }
                }
            }
            let missing = (data.dissolve_target as u32 & 31) & !u32::from(slots);
            if missing != 0 || slots == 0 {
                diagnostics.push(format!("{name} Ptcl[{particle_index}] Dissolve DTT={} has unresolved model target bits {missing:#x}",data.dissolve_target));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_tc1_uses_manager_noise_and_enabled_null_tc1_keeps_its_sampler() {
        let textures = [None, Some(VfxTextureRgba::default())];
        let (maps, borders, filter) = resolve_textures(None, [-1, -1], &textures);
        assert!(std::ptr::eq(maps[0].unwrap(), noise::builtin_noise()));
        assert!(maps[1].is_none());
        assert_eq!((borders, filter), ([0, 0], 2));

        let tc1 = AvfxParticleTexture {
            enabled: true,
            texture_border_u: 1,
            texture_border_v: 2,
            texture_filter: 4,
            ..Default::default()
        };
        for missing in [-1, 0, 2] {
            let (maps, borders, filter) = resolve_textures(Some(&tc1), [missing, 1], &textures);
            assert!(maps[0].is_none());
            assert!(std::ptr::eq(
                maps[1].unwrap(),
                textures[1].as_ref().unwrap()
            ));
            assert_eq!((borders, filter), ([1, 2], 4));
        }
    }
}
