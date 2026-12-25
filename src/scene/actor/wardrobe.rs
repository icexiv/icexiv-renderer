//! Incremental per-slot wardrobe state for a live dressed actor.
//!
//! Keeps the actor's decoded base body, base skeleton, shared material arrays,
//! small metadata tables (EQP/EST/PBD/GMP/SKLB/PHYB/EID/MDL), and each equipped
//! slot's decoded raw piece in memory so [`ActorWardrobe::set_slot_async`] can
//! equip, replace, or remove a single slot while reusing all unchanged assets
//! and achieving bit-for-bit visual parity with a full [`ActorAssets::load_async`].

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use anyhow::{Context, Result, ensure};

use crate::assets::chara::assemble::CharacterCustomize;
use crate::assets::character_make::CharacterAppearanceColors;
use crate::assets::loaders::{
    DressedCharacterLoadRequest, DressedEquipmentPiece, RawActorBody, RawEquipmentPiece,
    SharedMaterialArrayCache, StainingTemplates, load_raw_actor_body_async,
    load_raw_equipment_piece_async, load_staining_templates_all_async,
    merge_raw_dressed_model_async, restain_materials_with_templates,
};
use crate::assets::resource::{
    AssetRequest, AssetResponse, AsyncResource, Resource, ResourceError, SyncResource,
    block_on_ready,
};
use crate::assets::{ModelSkeleton, ModelVfxAttachments};

use super::{ActorAssets, appearance_from_resource, bind_partial_rigs, partial};

/// Maximum number of small metadata files cached in memory per live actor.
const MAX_METADATA_CACHE_ENTRIES: usize = 256;
/// Maximum size of a single cached metadata file (16 MiB).
const MAX_METADATA_ENTRY_BYTES: usize = 16 << 20;

/// Small in-memory caching wrapper over an [`AsyncResource`] used during
/// incremental actor assembly so unchanged metadata files (EST, SKLB, PHYB,
/// PBD, EID, GMP, IMC, EQDP, MDL headers) are never fetched twice.
struct CachedMetadataResource<'a, R> {
    inner: &'a R,
    cache: &'a RefCell<HashMap<String, Option<Vec<u8>>>>,
}

fn should_cache_metadata_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".sklb")
        || lower.ends_with(".est")
        || lower.ends_with(".phyb")
        || lower.ends_with(".pbd")
        || lower.ends_with(".eid")
        || lower.ends_with(".gmp")
        || lower.ends_with(".eqp")
        || lower.ends_with(".eqdp")
        || lower.ends_with(".imc")
        || lower.ends_with(".stm")
        || lower.ends_with(".cmp")
        || lower.ends_with(".mdl")
}

impl<R: AsyncResource> AsyncResource for CachedMetadataResource<'_, R> {
    async fn read<'a>(&'a self, path: &'a str) -> std::result::Result<Vec<u8>, ResourceError> {
        if let Some(cached) = self.cache.borrow().get(path) {
            return match cached {
                Some(bytes) => Ok(bytes.clone()),
                None => Err(ResourceError::FileNotFound {
                    path: path.to_owned(),
                }),
            };
        }
        let res = self.inner.read(path).await;
        if should_cache_metadata_path(path) {
            let mut cache = self.cache.borrow_mut();
            if cache.len() < MAX_METADATA_CACHE_ENTRIES {
                match &res {
                    Ok(bytes) if bytes.len() <= MAX_METADATA_ENTRY_BYTES => {
                        cache.insert(path.to_owned(), Some(bytes.clone()));
                    }
                    Err(ResourceError::FileNotFound { .. }) => {
                        cache.insert(path.to_owned(), None);
                    }
                    _ => {}
                }
            }
        }
        res
    }

    async fn read_batch<'a>(
        &'a self,
        requests: &'a [AssetRequest],
    ) -> Vec<std::result::Result<AssetResponse, ResourceError>> {
        let mut results: Vec<Option<Result<AssetResponse, ResourceError>>> =
            Vec::with_capacity(requests.len());
        let mut missing_indices = Vec::new();
        let mut missing_requests = Vec::new();

        {
            let cache = self.cache.borrow();
            for (index, req) in requests.iter().enumerate() {
                if let Some(cached) = cache.get(&req.path) {
                    let resp = match cached {
                        Some(bytes) => AssetResponse::Found(bytes.clone()),
                        None => AssetResponse::NotFound,
                    };
                    results.push(Some(Ok(resp)));
                } else {
                    results.push(None);
                    missing_indices.push(index);
                    missing_requests.push(req.clone());
                }
            }
        }

        if !missing_requests.is_empty() {
            let fetched = self.inner.read_batch(&missing_requests).await;
            let mut cache = self.cache.borrow_mut();
            for ((index, req), resp) in missing_indices
                .into_iter()
                .zip(missing_requests.into_iter())
                .zip(fetched.into_iter())
            {
                if let Ok(ref ok) = resp
                    && should_cache_metadata_path(&req.path)
                    && cache.len() < MAX_METADATA_CACHE_ENTRIES
                {
                    match ok {
                        AssetResponse::Found(bytes) if bytes.len() <= MAX_METADATA_ENTRY_BYTES => {
                            cache.insert(req.path, Some(bytes.clone()));
                        }
                        AssetResponse::NotFound => {
                            cache.insert(req.path, None);
                        }
                        _ => {}
                    }
                }
                results[index] = Some(resp);
            }
        }

        results.into_iter().map(Option::unwrap).collect()
    }
}

/// Reusable per-actor wardrobe state backing single-slot hot swaps
/// (`setActorEquipmentSlot`) and synchronized in-place dye edits
/// (`setEquipmentStain`).
pub struct ActorWardrobe {
    customize: CharacterCustomize,
    name: String,
    appearance: Option<CharacterAppearanceColors>,
    body: RawActorBody,
    skeleton: ModelSkeleton,
    slots: BTreeMap<u32, RawEquipmentPiece>,
    slot_vfx_mounts: BTreeMap<u32, ModelVfxAttachments>,
    shared_arrays: SharedMaterialArrayCache,
    staining_templates: Option<StainingTemplates>,
    metadata_cache: RefCell<HashMap<String, Option<Vec<u8>>>>,
}

impl ActorWardrobe {
    pub fn load<R: Resource>(
        source: &mut R,
        request: &DressedCharacterLoadRequest,
    ) -> Result<(Self, ActorAssets)> {
        block_on_ready(Self::load_async(&SyncResource::new(source), request))
    }

    pub async fn load_async<R: AsyncResource>(
        source: &R,
        request: &DressedCharacterLoadRequest,
    ) -> Result<(Self, ActorAssets)> {
        let mut seen_slots = HashSet::new();
        for piece in &request.equipment {
            ensure!(
                crate::assets::equipment_slot_info(piece.equip_slot_category).is_some()
                    && seen_slots.insert(piece.equip_slot_category),
                "unsupported or repeated dressed-actor slot {}",
                piece.equip_slot_category
            );
        }

        let metadata_cache = RefCell::new(HashMap::new());
        let cached = CachedMetadataResource {
            inner: source,
            cache: &metadata_cache,
        };

        let appearance = if let Some(appearance) = request.appearance {
            Some(appearance)
        } else {
            appearance_from_resource(&cached, &request.customize).await?
        };

        let body = load_raw_actor_body_async(
            &cached,
            &request.customize,
            &request.name,
            appearance.as_ref(),
        )
        .await?;
        let skeleton = body
            .skeleton
            .clone()
            .context("actor base SKLB not loaded")?;

        let any_stains = request
            .equipment
            .iter()
            .any(|p| p.stain_ids.iter().any(|&s| s != 0));
        let staining_templates = if any_stains {
            Some(load_staining_templates_all_async(&cached).await)
        } else {
            None
        };
        let disabled = StainingTemplates::from_load_results(
            Err(String::new()),
            Err(String::new()),
        );
        let active_staining = staining_templates.as_ref().unwrap_or(&disabled);

        let actor_eid = crate::assets::character_skeleton_path(request.customize.race_code())
            .replace("/skl_", "/eid_")
            .replace(".sklb", ".eid");

        let mut slots = BTreeMap::new();
        let mut slot_vfx_mounts = BTreeMap::new();
        for piece in &request.equipment {
            let raw = load_raw_equipment_piece_async(
                &cached,
                piece,
                request.customize.race_code(),
                appearance.as_ref(),
                active_staining,
                body.eqp_table.as_ref(),
            )
            .await
            .with_context(|| {
                format!(
                    "could not load requested actor equipment {} (slot {})",
                    piece.model_main, piece.equip_slot_category
                )
            })?;
            let mounts = load_slot_vfx_mounts(&cached, &raw, &skeleton, &actor_eid).await;
            slots.insert(piece.equip_slot_category, raw);
            if !mounts.attachments.is_empty() || !mounts.diagnostics.is_empty() {
                slot_vfx_mounts.insert(piece.equip_slot_category, mounts);
            }
        }

        let mut wardrobe = Self {
            customize: request.customize,
            name: request.name.clone(),
            appearance,
            body,
            skeleton,
            slots,
            slot_vfx_mounts,
            shared_arrays: SharedMaterialArrayCache::default(),
            staining_templates,
            metadata_cache,
        };
        let assets = wardrobe.assemble_async(source).await?;
        Ok((wardrobe, assets))
    }

    pub fn customize(&self) -> &CharacterCustomize {
        &self.customize
    }

    pub fn skeleton(&self) -> &ModelSkeleton {
        &self.skeleton
    }

    pub fn current_equipment(&self) -> Vec<DressedEquipmentPiece> {
        self.slots.values().map(|raw| raw.piece.clone()).collect()
    }

    pub fn staining_templates(&self) -> Option<&StainingTemplates> {
        self.staining_templates.as_ref()
    }

    pub fn seed_staining_templates(&mut self, templates: StainingTemplates) {
        if self.staining_templates.is_none() {
            self.staining_templates = Some(templates);
        }
    }

    /// Keep cached slot materials in sync after an in-place [`Scene::set_equipment_stain`]
    /// so subsequent slot swaps on other slots preserve the newly applied dye.
    pub fn update_slot_stain(
        &mut self,
        slot: u32,
        stain_ids: [u8; 2],
        staining: &StainingTemplates,
    ) -> bool {
        let Some(raw) = self.slots.get_mut(&slot) else {
            return false;
        };
        raw.piece.stain_ids = stain_ids;
        restain_materials_with_templates(&mut raw.materials, stain_ids, staining);
        self.staining_templates = Some(staining.clone());
        true
    }

    /// Synchronously equip, replace, or unequip a single equipment slot.
    pub fn set_slot<R: Resource>(
        &mut self,
        source: &mut R,
        slot: u32,
        piece: Option<DressedEquipmentPiece>,
    ) -> Result<ActorAssets> {
        block_on_ready(self.set_slot_async(&SyncResource::new(source), slot, piece))
    }

    /// Equip, replace, or unequip (`None`) a single equipment slot, reusing the
    /// actor's loaded base skeleton, body/face/hair, all unchanged equipment
    /// slots, shared material arrays, and cached metadata tables.
    pub async fn set_slot_async<R: AsyncResource>(
        &mut self,
        source: &R,
        slot: u32,
        piece: Option<DressedEquipmentPiece>,
    ) -> Result<ActorAssets> {
        ensure!(
            crate::assets::equipment_slot_info(slot).is_some(),
            "unsupported dressed-actor slot {slot}"
        );
        let cached = CachedMetadataResource {
            inner: source,
            cache: &self.metadata_cache,
        };
        match piece {
            None => {
                self.slots.remove(&slot);
                self.slot_vfx_mounts.remove(&slot);
            }
            Some(mut next_piece) => {
                next_piece.equip_slot_category = slot;
                if next_piece.stain_ids.iter().any(|&s| s != 0)
                    && self.staining_templates.is_none()
                {
                    self.staining_templates =
                        Some(load_staining_templates_all_async(&cached).await);
                }
                let disabled = StainingTemplates::from_load_results(
                    Err(String::new()),
                    Err(String::new()),
                );
                let staining = self.staining_templates.as_ref().unwrap_or(&disabled);
                let raw = load_raw_equipment_piece_async(
                    &cached,
                    &next_piece,
                    self.customize.race_code(),
                    self.appearance.as_ref(),
                    staining,
                    self.body.eqp_table.as_ref(),
                )
                .await
                .with_context(|| {
                    format!(
                        "could not load requested actor equipment {} (slot {slot})",
                        next_piece.model_main
                    )
                })?;
                let actor_eid =
                    crate::assets::character_skeleton_path(self.customize.race_code())
                        .replace("/skl_", "/eid_")
                        .replace(".sklb", ".eid");
                let mounts = load_slot_vfx_mounts(&cached, &raw, &self.skeleton, &actor_eid).await;
                self.slots.insert(slot, raw);
                if mounts.attachments.is_empty() && mounts.diagnostics.is_empty() {
                    self.slot_vfx_mounts.remove(&slot);
                } else {
                    self.slot_vfx_mounts.insert(slot, mounts);
                }
            }
        }
        // Evict stale MDL bytes from metadata_cache if it nears cap, keeping core tables.
        self.prune_metadata_cache();
        self.assemble_async(source).await
    }

    fn prune_metadata_cache(&self) {
        let mut cache = self.metadata_cache.borrow_mut();
        if cache.len() <= MAX_METADATA_CACHE_ENTRIES / 2 {
            return;
        }
        let mut active_mdls: HashSet<&str> = self
            .body
            .loaded_paths
            .iter()
            .filter(|p| p.ends_with(".mdl"))
            .map(String::as_str)
            .collect();
        for slot in self.slots.values() {
            for p in slot.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
                active_mdls.insert(p.as_str());
            }
        }
        cache.retain(|path, _| !path.ends_with(".mdl") || active_mdls.contains(path.as_str()));
    }

    async fn assemble_async<R: AsyncResource>(&mut self, source: &R) -> Result<ActorAssets> {
        let cached = CachedMetadataResource {
            inner: source,
            cache: &self.metadata_cache,
        };
        let ordered_pieces: Vec<&RawEquipmentPiece> = self.slots.values().collect();
        let (mut data, texture_ids) = merge_raw_dressed_model_async(
            &cached,
            &self.customize,
            &self.name,
            &self.body,
            &ordered_pieces,
            &mut self.shared_arrays,
        )
        .await?;

        let skeleton = self.skeleton.clone();
        let (partials, partials_by_model) = bind_partial_rigs(
            &cached,
            &mut data.model,
            &skeleton,
            self.customize.race_code(),
        )
        .await?;
        let mut deforms = HashMap::new();
        for rig in &partials {
            for (i, transform) in rig.model_to_actor.iter().enumerate() {
                deforms.insert(partial::key(&rig.path, i), transform.to_cols_array());
            }
        }
        crate::assets::bake_assembly_race_deforms_from_async_resource(
            &cached,
            &mut data.model.meshes,
            self.customize.race_code(),
            &skeleton,
            &self.name,
            &deforms,
        )
        .await?;
        data.model.bounds = crate::assets::calculate_model_bounds(&data.model.meshes);
        let visible =
            crate::assets::character_enabled_attribute_names(&self.customize, &data.model);

        let mut damage_bounds = crate::scene::damage_circle::DamageCircleRig::default();
        let mut next_joint = skeleton.bone_count();
        let partial_offsets: HashMap<_, _> = partials
            .iter()
            .map(|rig| {
                let offset = next_joint;
                next_joint += rig.skeleton.bone_count();
                (rig.path.as_str(), (offset, &rig.skeleton))
            })
            .collect();
        let actor_eid = crate::assets::character_skeleton_path(self.customize.race_code())
            .replace("/skl_", "/eid_")
            .replace(".sklb", ".eid");
        let mut bind_points = match cached.read(&actor_eid).await {
            Ok(raw) => crate::scene::eid::points(&raw).with_context(|| actor_eid.clone())?,
            Err(ResourceError::FileNotFound { .. }) => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let mut seen_points: HashSet<_> = bind_points.iter().map(|p| p.id).collect();
        for path in data.model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
            let bytes = cached.read(path).await?;
            damage_bounds
                .append(&bytes, |name| {
                    partials_by_model
                        .get(path)
                        .into_iter()
                        .flatten()
                        .find_map(|candidate| {
                            let (offset, rig) = partial_offsets.get(candidate.as_str())?;
                            Some(offset + rig.bone_index(name)?)
                        })
                        .or_else(|| skeleton.bone_index(name))
                })
                .with_context(|| path.clone())?;
            for pt in crate::scene::pose::mdl_points(&bytes)? {
                if seen_points.insert(pt.id) {
                    bind_points.push(pt);
                }
            }
        }

        let mut vfx_mounts = ModelVfxAttachments::default();
        vfx_mounts
            .model_skin_targets
            .body
            .extend(data.model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")).cloned());
        for mounts in self.slot_vfx_mounts.values() {
            vfx_mounts.attachments.extend(mounts.attachments.iter().cloned());
            vfx_mounts.diagnostics.extend(mounts.diagnostics.iter().cloned());
        }

        let visor = if let Some(head_slot) =
            self.slots.get(&crate::assets::model::EQUIP_SLOT_CATEGORY_HEAD)
        {
            let set =
                crate::assets::PackedEquipmentModelId::from_raw(head_slot.piece.model_main).set_id;
            if set != 0 {
                crate::scene::visor::load_set(&cached, set).await?
            } else {
                None
            }
        } else {
            None
        };

        let physics = crate::scene::physics::Physics::load(
            &cached,
            crate::assets::character_skeleton_path(self.customize.race_code()),
            &skeleton,
            &partials,
        )
        .await?;

        Ok(ActorAssets {
            visor,
            model: data.model,
            equipment_material_ranges: data.equipment_material_ranges,
            texture_ids: Some(texture_ids),
            physics,
            skeleton,
            partials,
            damage_bounds,
            bind_points,
            vfx_mounts,
            race_id: Some(self.customize.race),
            options: crate::render::PreparedModelOptions::default()
                .with_component_preview_layout(false)
                .with_enabled_attribute_names(visible),
        })
    }
}

async fn load_slot_vfx_mounts<R: AsyncResource>(
    source: &R,
    raw: &RawEquipmentPiece,
    skeleton: &ModelSkeleton,
    actor_eid: &str,
) -> ModelVfxAttachments {
    let mut vfx_mounts = ModelVfxAttachments::default();
    let Some(slot) = crate::assets::equipment_slot_info(raw.piece.equip_slot_category) else {
        return vfx_mounts;
    };
    let packed = crate::assets::PackedEquipmentModelId::from_raw(raw.piece.model_main);
    if packed.set_id == 0 {
        return vfx_mounts;
    }
    let needle = format!(
        "/{}{:04}/",
        if slot.is_accessory { 'a' } else { 'e' },
        packed.set_id
    );
    let paths: Vec<String> = raw
        .loaded_paths
        .iter()
        .filter(|path| path.ends_with(".mdl") && path.contains(&needle))
        .cloned()
        .collect();
    match crate::scene::item_vfx::load_equipment_attachments_with_eid(
        source,
        &paths,
        packed.variant_id,
        Some(skeleton),
        Some(actor_eid),
    )
    .await
    {
        Ok(Some(next)) => {
            vfx_mounts.attachments.extend(next.attachments);
            vfx_mounts.diagnostics.extend(next.diagnostics);
        }
        Ok(None) => {}
        Err(error) => vfx_mounts.diagnostics.push(format!("{error:#}")),
    }
    vfx_mounts
}
