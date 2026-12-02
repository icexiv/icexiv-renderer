use std::collections::BTreeMap;

use crate::parser::{AvfxFile, AvfxParticleSimple, ParticleType};

/// Allocation images keyed by particle definition and staged instance ID.
/// Each image contains CrC consecutive 80-byte slots before model prefill.
/// Instance IDs survive Document replacement and restart on playback reset.
#[derive(Clone, Debug, Default, serde::Deserialize)]
#[serde(transparent)]
pub struct VfxSimpleSlotCaptures(pub BTreeMap<usize, BTreeMap<u64, Vec<u8>>>);

impl VfxSimpleSlotCaptures {
    pub fn validate(&self, file: &AvfxFile) -> Result<(), String> {
        for (&index, allocations) in &self.0 {
            let particle = file
                .particles
                .get(index)
                .filter(|p| {
                    p.simple_anim_enable
                        && matches!(
                            p.particle_type,
                            Some(ParticleType::Powder | ParticleType::Line)
                        )
                })
                .ok_or_else(|| format!("Ptcl[{index}]: expected a Smpl Powder or Line capture"))?;
            let simple = particle
                .simple
                .as_ref()
                .ok_or_else(|| format!("Ptcl[{index}]: missing Smpl definition"))?;
            let size = (simple.create_count as i16).max(0) as usize * SLOT_SIZE;
            let absent_model = |raw| super::document_model_index(raw, file.models.len()).is_none();
            let missing_source = absent_model(simple.injection_model_index);
            let uses_position = simple.injection_position_type as i8 == 1 && missing_source;
            let uses_normal = simple.injection_direction_type as i8 == 5
                && (simple.velocity_min != 0. || simple.velocity_max != 0.)
                && missing_source;
            let uses_binding = simple.injection_vertex_bind_model_index as i8 != -1
                && absent_model(simple.injection_vertex_bind_model_index);
            if allocations.is_empty() {
                return Err(format!("Ptcl[{index}]: empty Smpl capture list"));
            }
            for (instance, bytes) in allocations {
                if bytes.len() != size {
                    return Err(format!(
                        "Ptcl[{index}]: Smpl instance {instance} contains {} bytes, expected {size}",
                        bytes.len()
                    ));
                }
                for (i, raw) in bytes.chunks_exact(SLOT_SIZE).enumerate() {
                    let slot = CapturedSlot(raw);
                    let head = super::powder::block_first_slot(simple, i as u64) == i as u64;
                    if (uses_position && !slot.position(simple).into_iter().all(f32::is_finite))
                        || (uses_normal && head && !slot.normal().into_iter().all(f32::is_finite))
                        || (uses_binding && !slot.binding().into_iter().all(f32::is_finite))
                    {
                        return Err(format!(
                            "Ptcl[{index}]: Smpl instance {instance} slot {i} contains nonfinite retained geometry"
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}

const SLOT_SIZE: usize = 80;

/// The initializer reads each slot's packed point separately when IJMN did
/// not write it. Velocity, unlike position, is copied from the block head.
pub(super) struct CapturedSlot<'a>(&'a [u8]);

impl<'a> CapturedSlot<'a> {
    pub(super) fn at(allocation: &'a [u8], index: usize) -> Self {
        Self(&allocation[index * SLOT_SIZE..(index + 1) * SLOT_SIZE])
    }

    fn scalar(&self, offset: usize) -> f32 {
        f32::from_le_bytes(self.0[offset..offset + 4].try_into().unwrap())
    }

    pub(super) fn normal(&self) -> [f32; 3] {
        std::array::from_fn(|axis| self.scalar(0x1c + 4 * axis))
    }

    pub(super) fn position(&self, simple: &AvfxParticleSimple) -> [f32; 3] {
        let magnitude = self.scalar(0x2c);
        if simple.injection_vertex_bind_model_index as i8 == -1 {
            std::array::from_fn(|axis| {
                let offset = 0x44 + axis * 2;
                let word = i16::from_le_bytes([self.0[offset], self.0[offset + 1]]);
                f32::from(word) / 32000.0 * magnitude
            })
        } else {
            std::array::from_fn(|axis| f32::from(self.0[0x44 + axis] as i8) / 100.0 * magnitude)
        }
    }

    pub(super) fn binding(&self) -> [f32; 3] {
        let magnitude = self.scalar(0x30);
        std::array::from_fn(|axis| f32::from(self.0[0x47 + axis] as i8) / 100.0 * magnitude)
    }
}
