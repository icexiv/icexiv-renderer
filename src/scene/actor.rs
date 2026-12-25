//! Dressed character model, base skeleton, and race-specific partial rigs.
use anyhow::{Context, Result, ensure};
use crate::assets::{
    BoneTransform, DressedCharacterLoadRequest, ModelSkeleton, SkeletonPose, LoadedModel,
    ModelVfxAttachments,
};
use glam::Quat;
use crate::render::PreparedModelOptions;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
mod est;
pub mod face;
pub(super) mod partial;
mod wardrobe;
use partial::PartialRig;
pub use wardrobe::ActorWardrobe;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActorPiece {
    pub model_main: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_sub: Option<String>,
    pub equip_slot_category: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_variant: Option<crate::scene::protocol::EquipmentSlotVariant>,
    #[serde(default)]
    pub item_id: u32,
    #[serde(default)]
    pub stain_ids: [u8; 2],
}

#[derive(Serialize, Deserialize)]
pub struct ActorRequest {
    pub customize: [u8; 26],
    #[serde(default)]
    pub equipment: Vec<ActorPiece>,
}
impl ActorRequest {
    pub fn dressed(&self) -> Result<DressedCharacterLoadRequest> {
        ensure!(
            self.equipment.len() <= 16,
            "too many actor equipment pieces"
        );
        let customize =
            crate::assets::CharacterCustomize::from_bytes(&self.customize).map_err(anyhow::Error::msg)?;
        customize.validate().map_err(anyhow::Error::msg)?;
        let equipment = self
            .equipment
            .iter()
            .map(|p| {
                Ok(crate::assets::DressedEquipmentPiece {
                    model_main: p.model_main.parse().context("invalid packed modelMain")?,
                    model_sub: p
                        .model_sub
                        .as_deref()
                        .unwrap_or("0")
                        .parse()
                        .context("invalid packed modelSub")?,
                    item_id: p.item_id,
                    item_name: String::new(),
                    equip_slot_category: match p.slot_variant {
                        Some(crate::scene::protocol::EquipmentSlotVariant::Rir) => {
                            crate::assets::model::EQUIP_SLOT_CATEGORY_RING_RIGHT
                        }
                        Some(crate::scene::protocol::EquipmentSlotVariant::Ril) => {
                            crate::assets::model::EQUIP_SLOT_CATEGORY_RING_LEFT
                        }
                        Some(crate::scene::protocol::EquipmentSlotVariant::Facewear) => {
                            crate::assets::model::EQUIP_SLOT_CATEGORY_FACEWEAR
                        }
                        None => p.equip_slot_category,
                    },
                    stain_ids: p.stain_ids,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(DressedCharacterLoadRequest::new(customize, "actor").with_equipment(equipment))
    }
}

pub const MAX_FILES: usize = 1024;
pub const MAX_FILE_BYTES: usize = 64 << 20;
pub const MAX_BUNDLE_BYTES: usize = 128 << 20;

pub struct ActorAssets {
    pub(super) visor: Option<crate::assets::formats::gmp::Gimmick>,
    pub race_id: Option<u8>,
    pub model: LoadedModel,
    pub skeleton: ModelSkeleton,
    pub options: PreparedModelOptions,
    pub(super) physics: super::physics::Physics,
    pub(super) partials: Vec<PartialRig>,
    pub(super) damage_bounds: super::damage_circle::DamageCircleRig,
    pub(super) bind_points: Vec<crate::assets::avfx::VfxBindPoint>,
    pub(super) vfx_mounts: ModelVfxAttachments,
    pub equipment_material_ranges: Vec<crate::assets::EquipmentMaterialRange>,
    pub(crate) texture_ids: Option<Vec<crate::assets::AssetId>>,
}

#[inline(never)]
async fn appearance_from_resource<R: crate::assets::AsyncResource>(
    source: &R,
    customize: &crate::assets::CharacterCustomize,
) -> Result<Option<crate::assets::CharacterAppearanceColors>> {
    let Some(bytes) = source.read_optional("chara/xls/charamake/human.cmp").await? else {
        return Ok(None);
    };
    let Ok(cmp) = icexiv_data::cmp::Cmp::parse(&bytes) else { return Ok(None) };
    Ok(Some(crate::assets::appearance_colors_from_cmp(
        customize, &cmp,
    )))
}

impl ActorAssets {
    pub fn load<R: crate::assets::Resource>(
        source: &mut R,
        request: &DressedCharacterLoadRequest,
    ) -> Result<Self> {
        crate::assets::resource::block_on_ready(Self::load_async(&crate::assets::SyncResource::new(source), request))
    }

    pub async fn load_async<R: crate::assets::AsyncResource>(
        source: &R,
        request: &DressedCharacterLoadRequest,
    ) -> Result<Self> {
        let mut slots = HashSet::new();
        for piece in &request.equipment {
            ensure!(
                crate::assets::equipment_slot_info(piece.equip_slot_category).is_some()
                    && slots.insert(piece.equip_slot_category),
                "unsupported or repeated dressed-actor slot {}",
                piece.equip_slot_category
            );
        }
        let resolved;
        let request = if request.appearance.is_none()
            && let Some(appearance) = appearance_from_resource(source, &request.customize).await?
        {
            resolved = request.clone().with_appearance(appearance);
            &resolved
        } else {
            request
        };
        let (mut data, skeleton) =
            crate::assets::load_dressed_model(source, request, crate::assets::DressedBindSpace::Model).await?;
        for piece in &request.equipment {
            ensure!(
                data.equipment_material_ranges
                    .iter()
                    .any(|r| r.item_id == piece.item_id
                        && r.equip_slot_category == piece.equip_slot_category),
                "could not load requested actor equipment {} (slot {})",
                piece.model_main,
                piece.equip_slot_category
            );
        }
        let skeleton = skeleton.context("actor base SKLB not loaded")?;
        let (partials, partials_by_model) = bind_partial_rigs(
            source,
            &mut data.model,
            &skeleton,
            request.customize.race_code(),
        ).await?;
        let mut deforms = HashMap::new();
        for rig in &partials {
            for (i, transform) in rig.model_to_actor.iter().enumerate() {
                deforms.insert(partial::key(&rig.path, i), transform.to_cols_array());
            }
        }
        crate::assets::bake_assembly_race_deforms_from_async_resource(
            source, &mut data.model.meshes, request.customize.race_code(),
            &skeleton, &request.name, &deforms,
        ).await?;
        data.model.bounds = crate::assets::calculate_model_bounds(&data.model.meshes);
        let visible = crate::assets::character_enabled_attribute_names(&request.customize, &data.model);
        let mut damage_bounds = super::damage_circle::DamageCircleRig::default();
        let mut next_joint = skeleton.bone_count();
        let partial_offsets: HashMap<_, _> = partials.iter().map(|rig| {
            let offset = next_joint;
            next_joint += rig.skeleton.bone_count();
            (rig.path.as_str(), (offset, &rig.skeleton))
        }).collect();
        let actor_eid = crate::assets::character_skeleton_path(request.customize.race_code())
            .replace("/skl_", "/eid_")
            .replace(".sklb", ".eid");
        let mut bind_points = match source.read(&actor_eid).await {
            Ok(raw) => super::eid::points(&raw).with_context(|| actor_eid.clone())?,
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let mut seen_points: HashSet<_> = bind_points.iter().map(|p| p.id).collect();
        for path in data.model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
            let bytes = source.read(path).await?;
            damage_bounds.append(&bytes, |name| {
                partials_by_model.get(path).into_iter().flatten().find_map(|candidate| {
                    let (offset, rig) = partial_offsets.get(candidate.as_str())?;
                    Some(offset + rig.bone_index(name)?)
                }).or_else(|| skeleton.bone_index(name))
            }).with_context(|| path.clone())?;
            for pt in super::pose::mdl_points(&bytes)? {
                if seen_points.insert(pt.id) {
                    bind_points.push(pt);
                }
            }
        }
        // Resident gear VFX belong to the dressed actor's skeleton/EID, not to
        // the individual equipment MDL. Load each requested piece's IMC variant
        // and merge its mounts into the actor.
        let mut vfx_mounts = ModelVfxAttachments::default();
        vfx_mounts.model_skin_targets.body.extend(data.model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")).cloned());
        for piece in &request.equipment {
            let Some(slot) = crate::assets::equipment_slot_info(piece.equip_slot_category) else {
                continue;
            };
            let packed = crate::assets::PackedEquipmentModelId::from_raw(piece.model_main);
            if packed.set_id == 0 {
                continue;
            }
            let needle = format!(
                "/{}{:04}/",
                if slot.is_accessory { 'a' } else { 'e' },
                packed.set_id
            );
            let paths: Vec<String> = data
                .model
                .loaded_paths
                .iter()
                .filter(|path| path.ends_with(".mdl") && path.contains(&needle))
                .cloned()
                .collect();
            match super::item_vfx::load_equipment_attachments_with_eid(
                source,
                &paths,
                packed.variant_id,
                Some(&skeleton),
                Some(&actor_eid),
            ).await {
                Ok(Some(next)) => {
                    vfx_mounts.attachments.extend(next.attachments);
                    vfx_mounts.diagnostics.extend(next.diagnostics);
                }
                Ok(None) => {}
                Err(error) => vfx_mounts.diagnostics.push(format!("{error:#}")),
            }
        }
        // Probe helmet /visor exclusively from slot 3 (headgear), never from
        // independent 7.0 facewear (slot 100) which also uses `_met.mdl` paths.
        let visor = if let Some(head_piece) = request
            .equipment
            .iter()
            .find(|p| p.equip_slot_category == crate::assets::model::EQUIP_SLOT_CATEGORY_HEAD)
        {
            let set = crate::assets::PackedEquipmentModelId::from_raw(head_piece.model_main).set_id;
            if set != 0 {
                super::visor::load_set(source, set).await?
            } else {
                None
            }
        } else {
            None
        };
        Ok(Self {
            visor,
            model: data.model,
            physics: super::physics::Physics::load(
                source, crate::assets::character_skeleton_path(request.customize.race_code()),
                &skeleton, &partials,
            ).await?,
            skeleton,
            partials,
            damage_bounds,
            bind_points,
            vfx_mounts,
            race_id: Some(request.customize.race),
            options: PreparedModelOptions::default()
                .with_component_preview_layout(false)
                .with_enabled_attribute_names(visible),
            equipment_material_ranges: data.equipment_material_ranges,
            texture_ids: None,
        })
    }

    /// Resident VFX owned by the equipped pieces (read by native acceptance).
    pub fn vfx_mounts(&self) -> &ModelVfxAttachments {
        &self.vfx_mounts
    }
}

/// Load any uncached partial SKLB candidate paths into `cache` and record their
/// SKLB connection bone indices when present.
async fn ensure_partial_candidates_loaded<R: crate::assets::AsyncResource>(
    source: &R,
    candidates: &[String],
    cache: &mut HashMap<String, Option<ModelSkeleton>>,
    connections: &mut HashMap<String, usize>,
) -> Result<()> {
    for p in candidates {
        if cache.contains_key(p) {
            continue;
        }
        let partial = match source.read(p).await {
            Ok(bytes) => {
                if matches!(bytes.get(..8), Some(b"blks0031" | b"blks1031"))
                    && let Some(index) = bytes.get(16..18)
                {
                    connections.insert(
                        p.clone(),
                        usize::from(u16::from_le_bytes(index.try_into()?)),
                    );
                }
                Some(
                    crate::assets::load_skeleton_from_sklb_bytes(&bytes)
                        .with_context(|| p.clone())?,
                )
            }
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => None,
            Err(e) => return Err(e.into()),
        };
        cache.insert(p.clone(), partial);
    }
    Ok(())
}

fn match_partial_joint(
    candidates: &[String],
    cache: &HashMap<String, Option<ModelSkeleton>>,
    name: &str,
    path: &str,
) -> Result<Option<String>> {
    let mut matches = candidates
        .iter()
        .filter_map(|p| cache.get(p)?.as_ref()?.bone_index(name).map(|i| (p, i)));
    let Some((p, i)) = matches.next() else {
        return Ok(None);
    };
    ensure!(
        matches.next().is_none(),
        "ambiguous partial rig for {name} in {path}"
    );
    Ok(Some(partial::key(p, i)))
}

/// Safe base-skeleton anchor when an extra joint has no matching partial SKLB
/// in retail SqPack or the active VFS snapshot (for example non-EST headgear,
/// Viera/Hrothgar hats without a race-specific partial SKLB, or legacy hair/face
/// bones). Keeps vertices rigidly attached to their anatomical parent bone
/// instead of aborting the whole actor scene.
fn fallback_actor_joint(name: &str, path: &str, base: &ModelSkeleton) -> Option<&'static str> {
    let preferred: &[&str] = if name.starts_with("j_ex_met_")
        || name.starts_with("j_ex_h")
        || name.starts_with("j_f_")
        || name.starts_with("j_zer")
        || path.ends_with("_met.mdl")
        || path.ends_with("_fac.mdl")
        || path.ends_with("_hir.mdl")
        || path.ends_with("_zer.mdl")
    {
        &["j_kao", "j_kubi", "n_root"]
    } else if name.starts_with("j_ex_top_") || path.ends_with("_top.mdl") {
        &["j_sebo_c", "j_sebo_b", "j_sebo_a", "j_kosi", "n_root"]
    } else if name.starts_with("j_ex_glv_") || path.ends_with("_glv.mdl") {
        if name.ends_with("_l") {
            &["j_te_l", "j_ude_b_l", "j_sebo_c", "n_root"]
        } else if name.ends_with("_r") {
            &["j_te_r", "j_ude_b_r", "j_sebo_c", "n_root"]
        } else {
            &["j_sebo_c", "n_root"]
        }
    } else if name.starts_with("j_ex_dwn_")
        || name.starts_with("n_sippo_")
        || path.ends_with("_dwn.mdl")
        || path.ends_with("_til.mdl")
    {
        &["j_kosi", "n_root"]
    } else if name.starts_with("j_ex_sho_") || path.ends_with("_sho.mdl") {
        if name.ends_with("_l") {
            &["j_asi_d_l", "j_asi_c_l", "j_kosi", "n_root"]
        } else if name.ends_with("_r") {
            &["j_asi_d_r", "j_asi_c_r", "j_kosi", "n_root"]
        } else {
            &["j_kosi", "n_root"]
        }
    } else if name.starts_with("j_ex_") {
        &["n_root"]
    } else {
        return None;
    };
    preferred
        .iter()
        .copied()
        .find(|bone| base.bone_index(bone).is_some())
}

/// Qualify partial bone names by source SKLB. Base-only mesh names remain
/// unchanged, even when a face or hair contains an identically named joint.
pub(super) async fn bind_partial_rigs<R: crate::assets::AsyncResource>(
    source: &R,
    model: &mut LoadedModel,
    base: &ModelSkeleton,
    actor_race: u16,
) -> Result<(Vec<PartialRig>, HashMap<String, Vec<String>>)> {
    let mut cache: HashMap<String, Option<ModelSkeleton>> = HashMap::new();
    let mut templates = est::Templates::default();
    // Viera ear meshes are weighted to the equipped face partial, not a
    // separate "zear" SKLB. Resolve the actual face set through EST.
    let mut face_partial = None;
    for p in &model.loaded_paths {
        if p.ends_with("_fac.mdl")
            && let Some(owner) = crate::assets::race_code_from_character_model_path(p)
            && let Some((_, suffix)) = p.split_once("/obj/face/f")
            && let Some(set) = suffix.split('/').next().and_then(|v| v.parse().ok())
        {
            face_partial = templates.lookup(source, "face", owner, set).await?.flatten();
            break;
        }
    }
    let mut connections = HashMap::new();
    let mut partials_by_model = HashMap::new();
    for mesh in &mut model.meshes {
        let Some(table) = &mut mesh.bone_table else {
            continue;
        };
        let mut used = vec![false; table.bone_names.len()];
        for v in &mesh.vertices {
            if let (Some(w), Some(b)) = (v.blend_weights, v.blend_indices) {
                for i in 0..usize::from(w.count).min(8) {
                    if w.values[i] > 0. {
                        *used
                            .get_mut(usize::from(b.values[i]))
                            .context("actor vertex outside bone palette")? = true;
                    }
                }
            }
        }
        let has_non_base_weighted = table.bone_names.iter().enumerate().any(|(slot, name)| {
            used[slot]
                && name
                    .as_deref()
                    .is_some_and(|n| base.bone_index(n).is_none())
        });
        let path = mesh.path.split('#').next().unwrap_or("");
        let mut candidates = Vec::new();
        let mut push_unique = |candidate: String| {
            if !candidates.contains(&candidate) {
                candidates.push(candidate);
            }
        };
        if let Some(rest) = path.strip_prefix("chara/equipment/e")
            && let Some((set, file)) = rest.split_once("/model/")
            && let Ok(set) = set.parse()
            && let Some(kind @ ("met" | "top")) =
                file.strip_suffix(".mdl").and_then(|s| s.rsplit('_').next())
            && let Some(owner) = crate::assets::race_code_from_character_model_path(path)
        {
            if let Some(Some(p)) = templates.lookup(source, kind, owner, set).await? {
                push_unique(p);
            } else if has_non_base_weighted {
                // Some retail equipment pieces (for example Estinien's c0501e9105_met)
                // ship a direct partial SKLB without an entry in extra_met.est/extra_top.est.
                let prefix = if kind == "met" { 'm' } else { 't' };
                push_unique(format!(
                    "chara/human/c{owner:04}/skeleton/{kind}/{prefix}{set:04}/skl_c{owner:04}{prefix}{set:04}.sklb"
                ));
            }
        }
        let mut human_part_context: Option<(&str, &str, &str, &str)> = None;
        if let Some((root, rest)) = path.split_once("/obj/")
            && let Some(race) = root.strip_prefix("chara/human/")
            && let Some(owner) = crate::assets::race_code_from_character_model_path(path)
        {
            let mut parts = rest.split('/');
            if let (Some(kind @ ("face" | "hair" | "zear" | "tail")), Some(id)) =
                (parts.next(), parts.next())
            {
                human_part_context = Some((root, race, kind, id));
                if kind == "zear"
                    && let Some(fp) = &face_partial
                {
                    push_unique(fp.clone());
                }
                let id_path = |id: &str| format!("{root}/skeleton/{kind}/{id}/skl_{race}{id}.sklb");
                let template = if let Some(set) = id.get(1..).and_then(|s| s.parse().ok()) {
                    templates.lookup(source, kind, owner, set).await?
                } else {
                    None
                };
                if let Some(Some(p)) = template {
                    push_unique(p);
                } else {
                    push_unique(id_path(id));
                }
            }
        }
        ensure_partial_candidates_loaded(source, &candidates, &mut cache, &mut connections).await?;
        let mut extra_candidates = Vec::new();
        // Hair model numbers and extra-skeleton numbers may differ, or a single
        // hair mesh may reference joints from a secondary partial SKLB beyond
        // its primary EST entry (e.g. c0501h0214 -> h0127, c0801h0204 -> h0167).
        if let Some((root, race, kind, id)) = human_part_context {
            let id_path = |id: &str| format!("{root}/skeleton/{kind}/{id}/skl_{race}{id}.sklb");
            for (slot, name) in table.bone_names.iter().enumerate() {
                if !used[slot] {
                    continue;
                }
                let Some(name) = name.as_deref() else {
                    continue;
                };
                if base.bone_index(name).is_some()
                    || candidates.iter().any(|p| {
                        cache
                            .get(p)
                            .and_then(Option::as_ref)
                            .is_some_and(|sk| sk.bone_index(name).is_some())
                    })
                {
                    continue;
                }
                if let Some(extra) = name.strip_prefix("j_ex_").and_then(|s| s.split('_').next())
                    && extra.len() == 5
                    && extra.as_bytes()[0].is_ascii_alphabetic()
                    && extra.bytes().next() == id.bytes().next()
                    && extra[1..].bytes().all(|b| b.is_ascii_digit())
                {
                    let candidate = id_path(extra);
                    if !candidates.contains(&candidate) && !extra_candidates.contains(&candidate) {
                        extra_candidates.push(candidate);
                    }
                }
            }
            if !extra_candidates.is_empty() {
                ensure_partial_candidates_loaded(
                    source,
                    &extra_candidates,
                    &mut cache,
                    &mut connections,
                )
                .await?;
            }
        }
        if !candidates.is_empty() || !extra_candidates.is_empty() {
            let assigned = partials_by_model.entry(path.to_owned()).or_insert_with(Vec::new);
            for candidate in candidates.iter().chain(extra_candidates.iter()) {
                if !assigned.contains(candidate) {
                    assigned.push(candidate.clone());
                }
            }
        }
        for (slot, name) in table.bone_names.iter_mut().enumerate() {
            if !used[slot] {
                *name = None;
                continue;
            }
            let name = name.as_mut().context("weighted actor joint lacks name")?;
            if let Some(qualified) = match_partial_joint(&candidates, &cache, name, path)? {
                *name = qualified;
                continue;
            }
            if base.bone_index(name).is_some() {
                continue;
            }
            if let Some(qualified) = match_partial_joint(&extra_candidates, &cache, name, path)? {
                *name = qualified;
                continue;
            }
            // Some retail MDLs retain Maya effector/control helper names (`e_*`, `c_*`)
            // whose corresponding `j_*` joint lives in the partial or base skeleton.
            if let Some(suffix) = name.strip_prefix("e_").or_else(|| name.strip_prefix("c_")) {
                let alias = format!("j_{suffix}");
                if let Some(qualified) = match_partial_joint(&candidates, &cache, &alias, path)? {
                    *name = qualified;
                    continue;
                }
                if base.bone_index(&alias).is_some() {
                    *name = alias;
                    continue;
                }
                if let Some(qualified) =
                    match_partial_joint(&extra_candidates, &cache, &alias, path)?
                {
                    *name = qualified;
                    continue;
                }
            }
            if let Some(anchor) = fallback_actor_joint(name, path, base) {
                *name = anchor.to_owned();
                continue;
            }
            anyhow::bail!(
                "unsupported weighted actor joint {name} in {path}: matching partial SKLB required"
            );
        }
    }
    let joints: HashSet<_> = model
        .meshes
        .iter()
        .filter_map(|m| m.bone_table.as_ref())
        .flat_map(|t| t.bone_names.iter().flatten())
        .collect();
    ensure!(
        joints.len() <= 256,
        "actor exceeds the scene's 256-joint skin palette"
    );
    let mut rigs = vec![];
    for (path, sk) in cache {
        if let Some(sk) = sk
            && (0..sk.bone_count()).any(|i| joints.contains(&partial::key(&path, i)))
        {
            let connection = connections.get(&path).copied();
            let donor = crate::assets::race_code_from_character_model_path(&path) != Some(actor_race);
            rigs.push(PartialRig::new(path, sk, base, connection, donor)?);
        }
    }
    rigs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((rigs, partials_by_model))
}

pub(super) fn decode_actor_locals(sk: &ModelSkeleton, trs: &[f32]) -> Result<SkeletonPose> {
    ensure!(trs.len() == 10 * sk.bone_count(), "wrong actor pose length");
    let mut pose = SkeletonPose::new(sk.bone_count());
    for (i, row) in trs.chunks_exact(10).enumerate() {
        let q = Quat::from_slice(&row[3..]);
        ensure!(
            row.iter().all(|v| v.is_finite())
                && q.length_squared().is_finite()
                && q.length_squared() > f32::EPSILON,
            "invalid actor transform"
        );
        pose.set_transform(
            i,
            BoneTransform {
                translation: row[..3].try_into()?,
                rotation: q.normalize().to_array(),
                scale: row[7..].try_into()?,
            },
        )?;
    }
    if let Some(scaling) = sk.body_scaling {
        pose.apply_body_scaling(sk, &scaling);
    }
    Ok(pose)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::{
        BoneTransform, LoadedModel, ModelBoneTable, ModelMesh, ModelVertex,
        model::{ModelBlendIndices, ModelBlendWeights, ModelMeshLod},
        resource::{MemoryResource, Resource, ResourceError, SyncResource},
    };
    use std::sync::Mutex;

    struct RecordingResource {
        inner: Mutex<MemoryResource>,
        reads: Mutex<Vec<String>>,
    }

    impl RecordingResource {
        fn new(files: HashMap<String, Vec<u8>>) -> Self {
            Self {
                inner: Mutex::new(MemoryResource::new(files)),
                reads: Mutex::new(Vec::new()),
            }
        }

        fn reads(&self) -> Vec<String> {
            self.reads.lock().unwrap().clone()
        }
    }

    impl Resource for &RecordingResource {
        fn read(&mut self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
            self.reads.lock().unwrap().push(path.to_owned());
            self.inner.lock().unwrap().read(path)
        }

        fn exists(&mut self, path: &str) -> bool {
            self.inner.lock().unwrap().exists(path)
        }
    }

    fn base_skeleton() -> ModelSkeleton {
        let names = [
            "n_root",
            "j_kosi",
            "j_sebo_a",
            "j_sebo_b",
            "j_sebo_c",
            "j_kubi",
            "j_kao",
            "j_ago",
            "j_mimi_l",
            "j_mimi_r",
            "j_kami_f_l",
            "j_kami_f_r",
            "j_buki_kosi_l",
            "j_ude_b_l",
            "j_ude_b_r",
            "j_te_l",
            "j_te_r",
            "j_asi_c_l",
            "j_asi_c_r",
            "j_asi_d_l",
            "j_asi_d_r",
        ];
        ModelSkeleton {
            bone_names: names.iter().map(|s| (*s).to_owned()).collect(),
            parent_indices: (0..names.len())
                .map(|i| if i == 0 { -1 } else { 0 })
                .collect(),
            rest_pose: vec![BoneTransform::IDENTITY; names.len()],
            body_scaling: None,
        }
    }

    fn weighted_mesh(path: &str, bones: &[&str]) -> LoadedModel {
        let vertices = (0..bones.len())
            .map(|i| ModelVertex {
                position: [0.; 3],
                normal: [0., 1., 0.],
                uv0: [0.; 2],
                uv1: [0.; 2],
                uv2: [0.; 2],
                uv3: [0.; 2],
                texcoord2: None,
                texcoord5: None,
                bitangent: [1., 0., 0., 1.],
                normal1: None,
                bitangent1: None,
                color: [1.; 4],
                color1: None,
                flow0: None,
                flow1: None,
                blend_weights: Some(ModelBlendWeights {
                    values: [1., 0., 0., 0., 0., 0., 0., 0.],
                    count: 4,
                }),
                blend_indices: Some(ModelBlendIndices {
                    values: [i as u8, 0, 0, 0, 0, 0, 0, 0],
                    count: 4,
                }),
            })
            .collect();
        let mesh = ModelMesh {
            lod: ModelMeshLod::default(),
            path: path.to_owned(),
            part_index: 0,
            mesh_category: None,
            material_index: 0,
            material_slot: 0,
            material_name: String::new(),
            color: [1.; 3],
            vertices,
            indices: vec![],
            submesh: None,
            shape_influences: vec![],
            bone_table: Some(ModelBoneTable {
                index: 0,
                bone_count: bones.len() as u32,
                bone_indices: (0..bones.len() as u16).collect(),
                bone_names: bones.iter().map(|s| Some((*s).to_owned())).collect(),
            }),
            shape_targets: vec![],
        };
        let mut model = crate::scene::empty_model_data();
        model.meshes = vec![mesh];
        model.loaded_paths = vec![path.to_owned()];
        model
    }

    fn est_bytes(entries: &[(u16, u16, u16)]) -> Vec<u8> {
        let mut sorted: Vec<(u32, u16)> = entries
            .iter()
            .map(|&(race, set, id)| (((race as u32) << 16) | set as u32, id))
            .collect();
        sorted.sort_by_key(|&(k, _)| k);
        let mut out = Vec::with_capacity(4 + 6 * sorted.len());
        out.extend_from_slice(&(sorted.len() as u32).to_le_bytes());
        for &(k, _) in &sorted {
            out.extend_from_slice(&k.to_le_bytes());
        }
        for &(_, v) in &sorted {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    #[test]
    fn non_est_helmet_probes_direct_sklb_and_falls_back_to_head_when_missing() {
        let recorder = RecordingResource::new(HashMap::from([(
            "chara/xls/charadb/extra_met.est".into(),
            est_bytes(&[]),
        )]));
        let source = SyncResource::new(&recorder);
        let base = base_skeleton();
        let mut model = weighted_mesh(
            "chara/equipment/e9105/model/c0501e9105_met.mdl",
            &["j_kao", "j_ex_met_va", "j_ex_met_vb"],
        );
        let (rigs, _) =
            crate::assets::resource::block_on_ready(bind_partial_rigs(&source, &mut model, &base, 501))
                .expect("missing direct partial SKLB should fall back cleanly");
        assert!(rigs.is_empty());
        assert!(
            recorder
                .reads()
                .iter()
                .any(|p| p == "chara/human/c0501/skeleton/met/m9105/skl_c0501m9105.sklb"),
            "expected direct partial SKLB probe, got {:?}",
            recorder.reads()
        );
        let names = &model.meshes[0].bone_table.as_ref().unwrap().bone_names;
        assert_eq!(
            names,
            &vec![
                Some("j_kao".to_owned()),
                Some("j_kao".to_owned()),
                Some("j_kao".to_owned()),
            ]
        );
    }

    #[test]
    fn base_only_equipment_without_est_makes_no_speculative_sklb_probe() {
        let recorder = RecordingResource::new(HashMap::from([(
            "chara/xls/charadb/extra_met.est".into(),
            est_bytes(&[]),
        )]));
        let source = SyncResource::new(&recorder);
        let base = base_skeleton();
        let mut model = weighted_mesh(
            "chara/equipment/e0001/model/c0101e0001_met.mdl",
            &["j_kao", "j_kubi"],
        );
        let (rigs, _) =
            crate::assets::resource::block_on_ready(bind_partial_rigs(&source, &mut model, &base, 101))
                .unwrap();
        assert!(rigs.is_empty());
        assert!(
            !recorder.reads().iter().any(|p| p.ends_with(".sklb")),
            "unexpected speculative SKLB probe: {:?}",
            recorder.reads()
        );
    }

    #[test]
    fn hair_probes_direct_id_when_missing_from_est_and_secondary_extra_sklb() {
        // 1. Hair absent from EST must still probe its own id_path (previously dead code).
        let rec1 = RecordingResource::new(HashMap::from([(
            "chara/xls/charadb/hairSkeletonTemplate.est".into(),
            est_bytes(&[]),
        )]));
        let src1 = SyncResource::new(&rec1);
        let base = base_skeleton();
        let mut m1 = weighted_mesh(
            "chara/human/c0101/obj/hair/h0103/model/c0101h0103_hir.mdl",
            &["j_kao", "j_ex_h002_ke_f"],
        );
        crate::assets::resource::block_on_ready(bind_partial_rigs(&src1, &mut m1, &base, 101))
            .unwrap();
        assert!(
            rec1.reads()
                .iter()
                .any(|p| p == "chara/human/c0101/skeleton/hair/h0103/skl_c0101h0103.sklb"),
            "missing direct hair SKLB probe: {:?}",
            rec1.reads()
        );

        // 2. Hair with an EST entry that references a second extra skeleton (h0167) must probe both.
        let rec2 = RecordingResource::new(HashMap::from([(
            "chara/xls/charadb/hairSkeletonTemplate.est".into(),
            est_bytes(&[(801, 204, 2)]),
        )]));
        let src2 = SyncResource::new(&rec2);
        let mut m2 = weighted_mesh(
            "chara/human/c0801/obj/hair/h0204/model/c0801h0204_hir.mdl",
            &["j_kao", "j_ex_h0167_ke_b"],
        );
        crate::assets::resource::block_on_ready(bind_partial_rigs(&src2, &mut m2, &base, 801))
            .unwrap();
        let reads = rec2.reads();
        assert!(reads.iter().any(|p| p == "chara/human/c0801/skeleton/hair/h0002/skl_c0801h0002.sklb"));
        assert!(reads.iter().any(|p| p == "chara/human/c0801/skeleton/hair/h0167/skl_c0801h0167.sklb"));
    }

    #[test]
    fn maya_effector_control_aliases_and_slot_fallbacks_resolve_cleanly() {
        let base = base_skeleton();
        let source = SyncResource::new(MemoryResource::new(HashMap::new()));
        let cases: &[(&str, &[&str], &[&str])] = &[
            (
                "chara/equipment/e0495/model/c0301e0495_top.mdl",
                &["e_buki_kosi_l", "j_ex_top_a"],
                &["j_buki_kosi_l", "j_sebo_c"],
            ),
            (
                "chara/equipment/e0880/model/c1401e0880_met.mdl",
                &["c_kami_f_r", "c_mimi_l", "e_kao"],
                &["j_kami_f_r", "j_mimi_l", "j_kao"],
            ),
            (
                "chara/human/c0801/obj/hair/h0123/model/c0801h0123_hir.mdl",
                &["skeleton"],
                &["j_kao"],
            ),
            (
                "chara/equipment/e0001/model/c0101e0001_glv.mdl",
                &["j_ex_glv_a_l", "j_ex_glv_a_r"],
                &["j_te_l", "j_te_r"],
            ),
            (
                "chara/equipment/e0001/model/c0101e0001_dwn.mdl",
                &["j_ex_dwn_a"],
                &["j_kosi"],
            ),
            (
                "chara/equipment/e0001/model/c0101e0001_sho.mdl",
                &["j_ex_sho_a_l", "j_ex_sho_a_r"],
                &["j_asi_d_l", "j_asi_d_r"],
            ),
        ];
        for &(path, input, expected) in cases {
            let mut model = weighted_mesh(path, input);
            crate::assets::resource::block_on_ready(bind_partial_rigs(
                &source, &mut model, &base, 101,
            ))
            .unwrap_or_else(|e| panic!("{path} failed: {e:#}"));
            let got: Vec<&str> = model.meshes[0]
                .bone_table
                .as_ref()
                .unwrap()
                .bone_names
                .iter()
                .map(|n| n.as_deref().unwrap())
                .collect();
            assert_eq!(got, expected, "mismatch for {path}");
        }

        // Unrecognized non-character path with bogus bone still returns an error.
        let mut bogus = weighted_mesh("custom/unknown_mesh.mdl", &["totally_bogus_joint"]);
        let err = crate::assets::resource::block_on_ready(bind_partial_rigs(
            &source, &mut bogus, &base, 101,
        ))
        .unwrap_err();
        assert!(
            format!("{err:#}").contains("matching partial SKLB required"),
            "unexpected error: {err:#}"
        );
    }

    #[test]
    fn non_not_found_resource_errors_still_propagate() {
        struct BrokenResource;
        impl Resource for BrokenResource {
            fn read(&mut self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
                if path.ends_with(".est") {
                    Ok(est_bytes(&[]))
                } else {
                    Err(ResourceError::Io(std::io::Error::other("disk error")))
                }
            }
            fn exists(&mut self, _path: &str) -> bool {
                false
            }
        }
        let source = SyncResource::new(BrokenResource);
        let base = base_skeleton();
        let mut model = weighted_mesh(
            "chara/equipment/e9105/model/c0501e9105_met.mdl",
            &["j_ex_met_vb"],
        );
        let err = crate::assets::resource::block_on_ready(bind_partial_rigs(
            &source, &mut model, &base, 501,
        ))
        .unwrap_err();
        assert!(format!("{err:#}").contains("disk error"), "got: {err:#}");
    }
}
