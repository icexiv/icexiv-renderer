//! Per-cue surface registration happens before Document birth. A renderer
//! materializes the resulting plan against its own instance palettes.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

use super::{ActionPlayer, Asset, BindTarget, Cue, SummonWindow};
use crate::assets::{AvfxParticleData, WeaponVfxModelTargets};
use crate::render::model::{ModelSkinHost, PreparedDissolve, prepare_file_aura_inputs};
use crate::render::{ModelInstance, ModelRenderContext, WeaponVfxAuraInput, WeaponVfxAuraResource};
use crate::scene::InstanceId;

#[derive(Clone, Default, PartialEq)]
pub(crate) struct SurfaceHost {
    pub targets: WeaponVfxModelTargets,
    /// Each slot can contain multiple pieces of a composite model.
    pub models: [Vec<InstanceId>; 4],
    pub summons: Vec<([f64; 2], String, InstanceId)>,
}

#[derive(Default, PartialEq)]
pub(in crate::scene) struct SurfaceModels {
    pub aura: HashSet<String>,
    pub dissolve: HashSet<String>,
}

struct Pass {
    targets: WeaponVfxModelTargets,
    models: [Vec<InstanceId>; 4],
    inputs: Vec<WeaponVfxAuraInput>,
    endpoint: usize,
    summon: Option<usize>,
}

pub(crate) struct ActionSurfacePlan {
    pub(crate) generation: u64,
    pub(in crate::scene) revision: u64,
    passes: Vec<Vec<Pass>>,
    pub(in crate::scene) hosts: HashMap<BindTarget, SurfaceHost>,
    pub(in crate::scene) model_keys: HashMap<InstanceId, crate::render::model::ModelCacheKey>,
}

static NEXT_PLAN: AtomicU64 = AtomicU64::new(1);

impl Asset {
    pub(super) fn uses_summon_surface(&self) -> bool {
        self.file.particles.iter().any(|p| match &p.data {
            AvfxParticleData::ModelSkin(data) => data.aura_target & 8 != 0,
            AvfxParticleData::Dissolve(data) => data.dissolve_target & 8 != 0,
            _ => false,
        })
    }

    pub(super) fn supports_surface_endpoint(&self, endpoint: usize) -> bool {
        endpoint == 0
            || self.file.binders.iter().any(|b| {
                matches!(b.binder_type, 0 | 1 | 2 | 4)
                    && b.properties_start
                        .as_ref()
                        .is_some_and(|p| p.bind_point_type & 3 == 1)
            })
    }
}

impl Cue {
    pub(super) fn register_surface(
        &mut self,
        endpoint: usize,
        bit: u8,
        particle: usize,
        summon: Option<usize>,
    ) -> Option<usize> {
        self.aura_slots[endpoint] |= bit;
        if !self.aura_particles.contains(&particle) {
            self.aura_particles.push(particle);
        }
        if bit == 8
            && let Some(index) = summon
        {
            self.summons[endpoint][index].compatible = true;
            return Some(index);
        }
        None
    }
}

impl ActionPlayer {
    pub(in crate::scene) fn uses_model_surfaces(&self) -> bool {
        self.assets.iter().any(|a| a.aura_textures.is_some())
    }

    pub(in crate::scene) fn prepare_scene_surfaces(
        &mut self,
        revision: u64,
        hosts: HashMap<BindTarget, SurfaceHost>,
        model_keys: HashMap<InstanceId, crate::render::model::ModelCacheKey>,
        models: &HashMap<InstanceId, SurfaceModels>,
        previous: Option<&ActionSurfacePlan>,
    ) -> ActionSurfacePlan {
        let generation = NEXT_PLAN.fetch_add(1, Ordering::Relaxed);
        self.diagnostics
            .retain(|note| !note.contains("ModelSkin targets client model-surface"));
        let mut passes = Vec::with_capacity(self.cues.len());
        for cue in &mut self.cues {
            let mut cue_passes = Vec::new();
            let asset = &self.assets[cue.asset];
            if let Some(textures) = &asset.aura_textures {
                cue.aura_slots = [0; 2];
                cue.summons = Default::default();
                // Even an initially empty slot has a character-list provider.
                // A gear swap can introduce a compatible model during a live cue.
                cue.aura_particles = asset
                    .file
                    .particles
                    .iter()
                    .enumerate()
                    .filter_map(|(i, p)| {
                        matches!(
                            p.data,
                            AvfxParticleData::Dissolve(_) | AvfxParticleData::ModelSkin(_)
                        )
                        .then_some(i)
                    })
                    .collect();
                for (ep, host) in cue.hosts.into_iter().take(1 + cue.target_count).enumerate() {
                    if !asset.supports_surface_endpoint(ep) {
                        continue;
                    }
                    let selector = self.hosts[host].selector;
                    let Some(owner) = hosts.get(&selector) else {
                        continue;
                    };
                    if previous.is_some_and(|plan| {
                        plan.hosts.get(&selector) != Some(owner)
                            || owner
                                .models
                                .iter()
                                .flatten()
                                .any(|id| plan.model_keys.get(id) != model_keys.get(id))
                    }) {
                        cue.surface_generation[ep] =
                            cue.surface_generation[ep].wrapping_add(1).max(1);
                    }
                    let summons = if asset.uses_summon_surface() {
                        &owner.summons[..]
                    } else {
                        &[]
                    };
                    for index in 0..summons.len().max(1) {
                        let mut slots = owner.models.clone();
                        let mut targets = owner.targets.clone();
                        let summon = summons.get(index).map(|(interval, path, id)| {
                            cue.summons[ep].push(SummonWindow {
                                interval: *interval,
                                compatible: false,
                            });
                            slots[3] = vec![*id];
                            targets.summon = Some(path.clone());
                            index
                        });
                        let accepts = |slot: u8, path: &str, aura: bool| {
                            slots[slot.trailing_zeros() as usize].iter().any(|id| {
                                models.get(id).is_some_and(|model| {
                                    if aura {
                                        model.aura.contains(path)
                                    } else {
                                        model.dissolve.contains(path)
                                    }
                                })
                            })
                        };
                        let (mut inputs, mut notes) = prepare_file_aura_inputs(
                            cue.asset,
                            &self.events[cue.event].avfx,
                            &asset.file,
                            textures,
                            &targets,
                            |slot, path| accepts(slot, path, true),
                        );
                        inputs.retain(|input| index == 0 || input.slot_bit == 8);
                        for input in &inputs {
                            cue.register_surface(ep, input.slot_bit, input.particle_index, summon);
                        }
                        for (i, p) in asset.file.particles.iter().enumerate() {
                            if let AvfxParticleData::Dissolve(d) = &p.data {
                                let mut compatible = 0;
                                for (slot, path) in
                                    targets.model_skin_target_paths(d.dissolve_target)
                                {
                                    if accepts(slot, path, false) {
                                        compatible |= u32::from(slot);
                                        if index == 0 || slot == 8 {
                                            cue.register_surface(ep, slot, i, summon);
                                        }
                                    }
                                }
                                let missing = (d.dissolve_target as u32 & 31) & !compatible;
                                if missing != 0 || compatible == 0 {
                                    notes.push(format!("{} Ptcl[{i}] Dissolve DTT={} has unresolved model target bits {missing:#x}", self.events[cue.event].avfx, d.dissolve_target));
                                }
                            }
                        }
                        for note in notes {
                            let note = format!("occurrence {} endpoint {ep}: {note}", cue.event);
                            if !self.diagnostics.contains(&note) {
                                self.diagnostics.push(note);
                            }
                        }
                        cue_passes.push(Pass {
                            targets,
                            models: slots,
                            inputs,
                            endpoint: ep,
                            summon,
                        });
                    }
                }
            }
            passes.push(cue_passes);
        }
        self.update_summon_transitions();
        ActionSurfacePlan {
            generation,
            revision,
            hosts,
            model_keys,
            passes,
        }
    }

    pub(super) fn update_summon_transitions(&mut self) {
        self.summon_transitions = self
            .cues
            .iter()
            .flat_map(|cue| {
                cue.summons
                    .iter()
                    .flatten()
                    .flat_map(|s| s.interval)
                    .filter(move |&t| t > cue.start)
            })
            .collect();
        self.summon_transitions.sort_by(f64::total_cmp);
        self.summon_transitions.dedup();
        self.initial_diagnostics = self.diagnostics.len();
    }

    pub(crate) fn upload_scene_surfaces<'a>(
        &self,
        plan: &ActionSurfacePlan,
        ctx: &ModelRenderContext,
        diagnostics: &mut Vec<String>,
        instance: impl Fn(InstanceId) -> Option<&'a ModelInstance>,
    ) -> (Vec<Vec<WeaponVfxAuraResource>>, Vec<Vec<PreparedDissolve>>) {
        let mut uploaded = Default::default();
        self.cues
            .iter()
            .zip(&plan.passes)
            .map(|(cue, passes)| {
                let mut auras = Vec::new();
                let mut dissolves = Vec::new();
                let asset = &self.assets[cue.asset];
                let Some(textures) = asset.aura_textures.as_ref() else {
                    return (auras, dissolves);
                };
                let path = self.events[cue.event].avfx.as_str();
                for pass in passes {
                    let slots = pass.models.each_ref().map(|ids| {
                        ids.iter()
                            .filter_map(|&id| instance(id))
                            .collect::<Vec<_>>()
                    });
                    let host = ModelSkinHost {
                        targets: &pass.targets,
                        models: slots.each_ref().map(Vec::as_slice),
                    };
                    let mut notes = Vec::new();
                    let target = |slot: u8, path: &str| {
                        host.models[slot.trailing_zeros() as usize]
                            .iter()
                            .copied()
                            .find(|model| model.accepts_aura_target(path))
                    };
                    for mut r in ctx.upload_aura_inputs(
                        &mut uploaded,
                        pass.inputs.clone(),
                        target,
                        |_| path,
                        &mut notes,
                    ) {
                        r.target_list_index = pass.endpoint.checked_sub(1);
                        r.summon_index = pass.summon.filter(|_| r.slot_bit == 8);
                        auras.push(r);
                    }
                    let gpu = ctx.prepare_dissolves(
                        cue.asset,
                        path,
                        &asset.file,
                        textures,
                        &host,
                        &mut notes,
                    );
                    for mut r in gpu
                        .into_iter()
                        .filter(|r| pass.summon.unwrap_or(0) == 0 || r.slot_bit == 8)
                    {
                        r.target_list_index = pass.endpoint.checked_sub(1);
                        r.summon_index = pass.summon.filter(|_| r.slot_bit == 8);
                        dissolves.push(r);
                    }
                    diagnostics.extend(notes.into_iter().map(|note| {
                        format!(
                            "occurrence {} endpoint {}: {note}",
                            cue.event, pass.endpoint
                        )
                    }));
                }
                (auras, dissolves)
            })
            .unzip()
    }
}
