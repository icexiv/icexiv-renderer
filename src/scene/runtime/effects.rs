//! Resident AVFX playback belongs to its scene entity. Advance uses the same
//! per-document simulation and model layout as the GPU preview.
use std::collections::HashMap;
use std::sync::Arc;

use crate::assets::avfx::{VfxCameraViewSnapshot, VfxMeshInstance, VfxQuad};
use crate::assets::vfx::ModelVfxAttachments;
use crate::assets::{AssetId, Assets};
use crate::diagnostics::DiagnosticEvent;
use crate::render::{ModelRenderContext, PreparedModelOptions, ModelVfxPlayback};

use super::{Entity, InstanceId, Scene, SceneError};

pub(super) struct Resident {
    mounts: Arc<ModelVfxAttachments>,
    enabled: bool,
    frame: Option<ResidentFrame>,
}

pub(crate) struct ResidentFrame {
    pub(crate) targets: crate::assets::ModelVfxModelTargets,
    pub(crate) models: [Vec<InstanceId>; 4],
    pub(crate) surface_version: u64,
    surface_keys: HashMap<InstanceId, crate::render::model::ModelCacheKey>,
    checked_revision: u64,
    pub(crate) mounts: Arc<ModelVfxAttachments>,
    pub(crate) playback: ModelVfxPlayback,
    pub(crate) offsets: HashMap<String, [f32; 3]>,
    pub(crate) time: f32,
    model: AssetId,
    options: PreparedModelOptions,
    origin_tick: u64,
}

impl Scene {
    pub(super) fn reset_residents(&mut self) {
        for resident in self.residents.values_mut() {
            resident.frame = None;
        }
    }

    /// Replace one entity's resident mounts, starting fresh on its next scene
    /// evaluation. Pass an empty group to remove the associated playback.
    pub fn set_resident_mounts(
        &mut self,
        id: InstanceId,
        mut mounts: ModelVfxAttachments,
    ) -> Result<(), SceneError> {
        let entity = self.entity(id).ok_or_else(|| unknown_entity(id))?;
        let name = entity.name.clone().unwrap_or_else(|| id.0.to_string());
        for warning in &mounts.diagnostics {
            self.diagnostics
                .push(DiagnosticEvent::from_avfx_warning(warning, Some(&name)));
        }
        for attachment in &mut mounts.attachments {
            for warning in attachment
                .data
                .diagnostics
                .iter()
                .chain(&attachment.data.file.warnings)
            {
                self.diagnostics.push(
                    DiagnosticEvent::from_avfx_warning(warning, Some(&name))
                        .with_path(&attachment.data.avfx_path),
                );
            }
            crate::scene::particles::prepare_forward_depth(&mut attachment.data.file);
        }
        if mounts.attachments.is_empty() && mounts.model_skin_targets == Default::default() {
            self.residents.remove(&id);
        } else {
            let enabled = self.residents.get(&id).is_none_or(|r| r.enabled);
            self.residents.insert(
                id,
                Resident {
                    mounts: Arc::new(mounts),
                    enabled,
                    frame: None,
                },
            );
        }
        self.surface_revision += 1;
        self.revision += 1;
        Ok(())
    }

    /// Loaded resident data and surface targets, including models with no emitted effects.
    pub fn resident_mounts(&self, id: InstanceId) -> Option<&ModelVfxAttachments> {
        self.residents.get(&id).map(|r| r.mounts.as_ref())
    }

    /// Supply the complete host camera used by AVFX camera binders at birth and each step.
    pub fn set_camera_view(&mut self, view: VfxCameraViewSnapshot) -> Result<(), SceneError> {
        view.validate()
            .map_err(|reason| SceneError::InvalidCamera { reason })?;
        self.camera_view = view;
        self.revision += 1;
        Ok(())
    }

    pub fn resident_enabled(&self, id: InstanceId) -> bool {
        self.residents.get(&id).is_some_and(|r| r.enabled)
    }

    pub fn set_resident_enabled(
        &mut self,
        id: InstanceId,
        enabled: bool,
    ) -> Result<(), SceneError> {
        self.entity(id).ok_or_else(|| unknown_entity(id))?;
        if let Some(resident) = self.residents.get_mut(&id) {
            resident.enabled = enabled;
            self.revision += 1;
        }
        Ok(())
    }

    /// Discard just this entity's document history. Other active documents keep their clocks.
    pub fn replay_resident(&mut self, id: InstanceId) -> Result<(), SceneError> {
        self.entity(id).ok_or_else(|| unknown_entity(id))?;
        if let Some(resident) = self.residents.get_mut(&id) {
            resident.frame = None;
            self.revision += 1;
        }
        Ok(())
    }

    /// CPU draw packets from the latest evaluated frame for a visible, enabled resident.
    pub fn resident_particles(&self, id: InstanceId) -> Option<(&[VfxQuad], &[VfxMeshInstance])> {
        let entity = self.entity(id)?;
        let frame = self.resident_frame(entity)?;
        Some((frame.playback.quads(), frame.playback.meshes()))
    }

    fn resident_frame(&self, entity: &Entity) -> Option<&ResidentFrame> {
        let resident = self.residents.get(&entity.id)?;
        resident.frame.as_ref().filter(|f| {
            entity.visible
                && resident.enabled
                && entity.model == f.model
                && entity.prepared_options == f.options
        })
    }

    pub(crate) fn resident_frames(&self) -> impl Iterator<Item = (InstanceId, &ResidentFrame)> {
        self.entities
            .iter()
            .filter_map(|entity| Some((entity.id, self.resident_frame(entity)?)))
    }

    pub(super) fn advance_residents(&mut self, assets: &Assets) -> Result<(), SceneError> {
        // Entity order is the simulation order for the shared document RNG.
        for entity in &self.entities {
            let Some(resident) = self.residents.get(&entity.id) else {
                continue;
            };
            if !entity.visible || !resident.enabled || resident.mounts.attachments.is_empty() {
                continue;
            }
            let rebuild = resident.frame.as_ref().is_none_or(|frame| {
                frame.model != entity.model || frame.options != entity.prepared_options
            });
            let host = (rebuild
                || resident.frame.as_ref().unwrap().checked_revision != self.surface_revision)
                .then(|| self.surface_host(entity.id));
            let failure = |reason| SceneError::Resident {
                entity: entity
                    .name
                    .clone()
                    .unwrap_or_else(|| entity.id.0.to_string()),
                reason,
            };
            let resident = self.residents.get_mut(&entity.id).unwrap();
            if let Some(host) = host {
                let mut keys = HashMap::new();
                for id in std::iter::once(&entity.id).chain(host.models.iter().flatten()) {
                    let e = &self.entities[self.indices[id]];
                    keys.entry(*id)
                        .or_insert_with(|| crate::render::model::ModelCacheKey {
                            asset: e.model,
                            prepared: e.prepared_options.clone(),
                            skeleton: e.skeleton,
                        });
                }
                let changed = rebuild
                    || resident.frame.as_ref().is_none_or(|frame| {
                        frame.targets != host.targets
                            || frame.models != host.models
                            || frame.surface_keys != keys
                    });
                if changed {
                    let mut geometry = HashMap::new();
                    let mut offsets = HashMap::new();
                    for (&id, key) in &keys {
                        let layout = crate::render::model::flatten_model_with_options_and_skeleton(
                            assets.model(key.asset)?,
                            key.prepared.clone(),
                            None,
                        );
                        let piece = &self.entities[self.indices[&id]];
                        if id == entity.id
                            || (piece.assembly_piece && piece.parent == Some(entity.id))
                        {
                            offsets.extend(layout.mdl_preview_offsets);
                        }
                        geometry.insert(id, layout.draw_batches);
                    }
                    if rebuild {
                        let playback = ModelVfxPlayback::for_scene(
                            &resident.mounts,
                            &offsets,
                            self.camera_view,
                            self.particles.streams.clone(),
                        )
                        .map_err(failure)?;
                        resident.frame = Some(ResidentFrame {
                            mounts: resident.mounts.clone(),
                            playback,
                            offsets: Default::default(),
                            time: 0.,
                            model: entity.model,
                            options: entity.prepared_options.clone(),
                            origin_tick: self.clock.tick,
                            checked_revision: self.surface_revision,
                            surface_version: 0,
                            targets: Default::default(),
                            models: Default::default(),
                            surface_keys: Default::default(),
                        });
                    }
                    static NEXT_SURFACES: std::sync::atomic::AtomicU64 =
                        std::sync::atomic::AtomicU64::new(1);
                    let frame = resident.frame.as_mut().unwrap();
                    frame.offsets = offsets;
                    frame.surface_version =
                        NEXT_SURFACES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let notes = frame
                        .playback
                        .bind_scene_surfaces(
                            &resident.mounts,
                            &host.targets,
                            |bit, path, aura| {
                                host.models[bit.trailing_zeros() as usize].iter().any(|id| {
                                    geometry[id].iter().any(|batch| {
                                        if aura {
                                            batch.accepts_aura_target(path)
                                        } else {
                                            batch.accepts_dissolve_target(path)
                                        }
                                    })
                                })
                            },
                            frame.surface_version as u32,
                        )
                        .map_err(failure)?;
                    frame.targets = host.targets;
                    frame.models = host.models;
                    frame.surface_keys = keys;
                    for note in notes {
                        self.diagnostics.push(DiagnosticEvent::from_avfx_warning(
                            note,
                            entity.name.as_deref(),
                        ));
                    }
                }
                resident.frame.as_mut().unwrap().checked_revision = self.surface_revision;
            }
            let frame = resident.frame.as_mut().unwrap();
            frame.time = (self.clock.tick - frame.origin_tick) as f32 / 60.;
            let offset = |path: &str| frame.offsets.get(path).copied();
            frame
                .playback
                .set_instance_pose(entity.pose.as_ref(), entity.world_transform)
                .map_err(failure)?;
            frame
                .playback
                .set_camera_view(self.camera_view, offset)
                .map_err(failure)?;
            frame.playback.sample(
                frame.time,
                ModelRenderContext::VFX_PARTICLE_CAPACITY,
                offset,
            );
            frame.playback.retain_scene_auras(frame.time);
        }
        Ok(())
    }
}

fn unknown_entity(id: InstanceId) -> SceneError {
    SceneError::UnknownEntity {
        id: id.0.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::ModelAsset;
    use crate::assets::model::ModelMesh;
    use crate::assets::vfx::{ModelVfxAttachment, ModelVfxData};
    use crate::scene::EntitySpec;

    fn model() -> ModelAsset {
        ModelAsset {
            meshes: vec![ModelMesh {
                lod: Default::default(),
                path: "weapon.mdl#0".into(),
                part_index: 0,
                mesh_category: None,
                submesh: None,
                shape_influences: vec![],
                shape_targets: vec![],
                material_index: 0,
                material_slot: 0,
                material_name: String::new(),
                color: [1.; 3],
                bone_table: None,
                vertices: vec![],
                indices: vec![],
            }],
            ..Default::default()
        }
    }

    fn mounts() -> ModelVfxAttachments {
        ModelVfxAttachments {
            attachments: vec![ModelVfxAttachment {
                model_path: "weapon.mdl".into(),
                data: ModelVfxData {
                    file: crate::scene::particles::tests::document(),
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn residents_sample_without_gpu_and_replay_per_entity() {
        let mut assets = Assets::new();
        let model = assets.insert_model(model());
        let mut scene = Scene::new();
        let first = scene
            .add_entity(EntitySpec {
                model,
                ..Default::default()
            })
            .unwrap();
        let second = scene
            .add_entity(EntitySpec {
                model,
                parent: Some(first),
                ..Default::default()
            })
            .unwrap();
        for id in [first, second] {
            scene.set_resident_mounts(id, mounts()).unwrap();
        }
        scene.step_ticks(&assets, 2).unwrap();
        let (quads, meshes) = scene.resident_particles(first).unwrap();
        assert_eq!((quads.len(), meshes.len()), (1, 0));
        assert_eq!(quads[0].depth_offset, -0.125);
        scene.replay_resident(first).unwrap();
        scene.advance(&assets, 0.).unwrap();
        let times: Vec<_> = scene
            .resident_frames()
            .map(|(id, frame)| (id, frame.time))
            .collect();
        assert_eq!(times, [(first, 0.), (second, 2. / 60.)]);

        scene.set_resident_enabled(second, false).unwrap();
        assert!(scene.resident_particles(second).is_none());
        scene.set_visible(first, false).unwrap();
        assert_eq!(scene.resident_frames().count(), 0);
        scene.remove_entity(first).unwrap();
        assert!(scene.resident_mounts(second).is_none());
        assert!(scene.replay_resident(first).is_err());
    }

    #[test]
    fn assembly_residents_resolve_the_emitting_piece() {
        let mut assets = Assets::new();
        let piece_model = assets.insert_model(model());
        let mut root_model = model();
        root_model.meshes[0].path = "body.mdl#0".into();
        let root_model = assets.insert_model(root_model);
        let mut scene = Scene::new();
        let root = scene
            .add_entity(EntitySpec {
                model: root_model,
                ..Default::default()
            })
            .unwrap();
        let piece = scene
            .add_entity(EntitySpec {
                parent: Some(root),
                model: piece_model,
                ..Default::default()
            })
            .unwrap();
        scene.entity_mut(piece).unwrap().assembly_piece = true;
        scene.set_resident_mounts(root, mounts()).unwrap();
        scene.step_ticks(&assets, 2).unwrap();
        assert_eq!(scene.resident_particles(root).unwrap().0.len(), 1);
        assert_eq!(
            scene.resident_frames().next().unwrap().1.offsets["weapon.mdl"],
            [0.; 3]
        );
    }

    #[test]
    fn batched_steps_match_individual_steps_for_shared_random_stream() {
        let mut assets = Assets::new();
        let model = assets.insert_model(model());
        let run = |steps: &[u32]| {
            let mut scene = Scene::new();
            let id = scene
                .add_entity(EntitySpec {
                    model,
                    ..Default::default()
                })
                .unwrap();
            scene.set_resident_mounts(id, mounts()).unwrap();
            for &ticks in steps {
                scene.step_ticks(&assets, ticks).unwrap();
            }
            scene.resident_particles(id).unwrap().0[0].color
        };
        assert_eq!(run(&[4]), run(&[1, 1, 1, 1]));
    }
}
