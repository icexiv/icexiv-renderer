use std::collections::HashMap;

use super::{InstanceId, Scene};
use crate::assets::Assets;
use crate::render::model::{ModelCacheKey, flatten_model_with_options_and_skeleton};
use crate::scene::SceneError;
use crate::scene::timeline::surfaces::{SurfaceHost, SurfaceModels};

impl Scene {
    pub(super) fn surface_host(&self, id: InstanceId) -> SurfaceHost {
        let Some(entity) = self.entity(id) else {
            return SurfaceHost::default();
        };
        let weapon = self
            .resident_mounts(id)
            .is_some_and(|m| m.model_skin_targets.weapon.is_some());
        let actor = entity
            .parent
            .and_then(|id| self.entity(id))
            .filter(|parent| weapon && parent.actor.is_some())
            .unwrap_or(entity);
        let targets = self
            .resident_mounts(actor.id)
            .map(|m| m.model_skin_targets.clone())
            .unwrap_or_default();
        let mut host = SurfaceHost {
            targets,
            models: [vec![actor.id], vec![actor.id], vec![actor.id], Vec::new()],
            summons: Vec::new(),
        };
        for child in self
            .entities
            .iter()
            .filter(|child| child.parent == Some(actor.id))
        {
            let path = self
                .resident_mounts(child.id)
                .and_then(|m| m.model_skin_targets.weapon.as_ref());
            if let Some(path) = path {
                if let Some(summon_id) = child.summon_id {
                    if summon_id == 0
                        && let Some(window) = child.window
                    {
                        host.summons.push((window, path.clone(), child.id));
                    }
                    continue;
                }
                if let Some(slot) = match child.anchor_bone.as_deref() {
                    Some("n_buki_r") => {
                        host.targets.weapon = Some(path.clone());
                        Some(1)
                    }
                    Some("n_buki_l") => {
                        host.targets.off_hand = Some(path.clone());
                        Some(2)
                    }
                    _ => None,
                } {
                    host.models[slot] = vec![child.id];
                }
            } else if child.assembly_piece {
                // Standalone assembly pieces are child entities with their
                // own palettes. Filter actual surfaces by the owner's MDL paths.
                host.models[0].push(child.id);
            }
        }
        host.summons.sort_by(|a, b| a.0[0].total_cmp(&b.0[0]));
        host
    }

    pub(super) fn refresh_action_surfaces(
        &mut self,
        assets: &Assets,
        owner: InstanceId,
    ) -> Result<(), SceneError> {
        let action = &self.actions[&owner];
        if !action.player.uses_model_surfaces()
            || action
                .surfaces
                .as_ref()
                .is_some_and(|p| p.revision == self.surface_revision)
        {
            return Ok(());
        }
        let hosts: HashMap<_, _> = action
            .player
            .host_selectors()
            .map(|selector| {
                let host = action
                    .host(owner, selector)
                    .map(|id| self.surface_host(id))
                    .unwrap_or_default();
                (selector, host)
            })
            .collect();
        let mut keys = HashMap::new();
        for host in hosts.values() {
            for id in host
                .models
                .iter()
                .flatten()
                .chain(host.summons.iter().map(|s| &s.2))
            {
                if let Some(entity) = self.entity(*id) {
                    keys.entry(*id).or_insert_with(|| ModelCacheKey {
                        asset: entity.model,
                        skeleton: entity.skeleton,
                        prepared: entity.prepared_options.clone(),
                    });
                }
            }
        }
        let action = self.actions.get_mut(&owner).unwrap();
        if let Some(plan) = action.surfaces.as_mut()
            && plan.hosts == hosts
            && plan.model_keys == keys
        {
            plan.revision = self.surface_revision;
            return Ok(());
        }
        let mut models = HashMap::new();
        for (&id, key) in &keys {
            let flattened = flatten_model_with_options_and_skeleton(
                assets.model(key.asset)?,
                key.prepared.clone(),
                None,
            );
            let mut surfaces = SurfaceModels::default();
            for batch in flattened.draw_batches {
                if batch.accepts_aura_target(&batch.model_path) {
                    surfaces.aura.insert(batch.model_path.clone());
                }
                if batch.accepts_dissolve_target(&batch.model_path) {
                    surfaces.dissolve.insert(batch.model_path);
                }
            }
            models.insert(id, surfaces);
        }
        action.surfaces = Some(action.player.prepare_scene_surfaces(
            self.surface_revision,
            hosts,
            keys,
            &models,
            action.surfaces.as_ref(),
        ));
        Ok(())
    }
}
