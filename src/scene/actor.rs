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
use partial::PartialRig;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActorPiece {
    pub model_main: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_sub: Option<String>,
    pub equip_slot_category: u32,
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
                    equip_slot_category: p.equip_slot_category,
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
    let palette = crate::assets::character_palette_from_cmp(&cmp);
    let mut appearance = crate::assets::appearance_colors_from_palette(customize, &palette);
    // Use the shader parameter palettes (`skin`, `hair.main`) rather than the
    // darker UI color-picker swatches (`skin_interface`, `hair_interface`).
    let group = customize.palette_group_index();
    if group < 32 {
        let group_base = 18 + group * 5;
        if let Ok(skin) = cmp.palette_color(group_base, usize::from(customize.skintone)) {
            appearance.skin = [
                f32::from(skin[0]) / 255.0,
                f32::from(skin[1]) / 255.0,
                f32::from(skin[2]) / 255.0,
                f32::from(skin[3]) / 255.0,
            ];
        }
        let hair_color_index = (group_base + 1) * 256 + usize::from(customize.hair_tone) * 2;
        if let Ok(hair) = cmp.color(hair_color_index) {
            appearance.main = [
                f32::from(hair[0]) / 255.0,
                f32::from(hair[1]) / 255.0,
                f32::from(hair[2]) / 255.0,
                f32::from(hair[3]) / 255.0,
            ];
        }
    }
    Ok(Some(appearance))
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
        Ok(Self {
            visor: super::visor::load(source, &data.model).await?,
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
        })
    }

    /// Resident VFX owned by the equipped pieces (read by native acceptance).
    pub fn vfx_mounts(&self) -> &ModelVfxAttachments {
        &self.vfx_mounts
    }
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
        let path = mesh.path.split('#').next().unwrap_or("");
        let mut candidates = Vec::new();
        if let Some(rest) = path.strip_prefix("chara/equipment/e")
            && let Some((set, file)) = rest.split_once("/model/")
            && let Ok(set) = set.parse()
            && let Some(kind @ ("met" | "top")) =
                file.strip_suffix(".mdl").and_then(|s| s.rsplit('_').next())
            && let Some(owner) = crate::assets::race_code_from_character_model_path(path)
            && let Some(Some(p)) = templates.lookup(source, kind, owner, set).await?
        {
            candidates.push(p);
        }
        if let Some((root, rest)) = path.split_once("/obj/")
            && let Some(race) = root.strip_prefix("chara/human/")
            && let Some(owner) = crate::assets::race_code_from_character_model_path(path)
        {
            let mut parts = rest.split('/');
            if let (Some(kind @ ("face" | "hair" | "zear" | "tail")), Some(id)) =
                (parts.next(), parts.next())
            {
                if kind == "zear" {
                    candidates.extend(face_partial.clone());
                }
                let id_path = |id: &str| format!("{root}/skeleton/{kind}/{id}/skl_{race}{id}.sklb");
                let template = if let Some(set) = id.get(1..).and_then(|s| s.parse().ok()) {
                    templates.lookup(source, kind, owner, set).await?
                } else { None };
                if let Some(template) = template
                {
                    candidates.extend(template);
                } else {
                    candidates.push(id_path(id));
                    // Hair model numbers and extra-skeleton numbers may differ.
                    for extra in table.bone_names.iter().flatten().filter_map(|name| {
                        name.strip_prefix("j_ex_").and_then(|s| s.split('_').next())
                    }) {
                        if extra.len() == 5
                            && extra.as_bytes()[0].is_ascii_alphabetic()
                            && extra.bytes().next() == id.bytes().next()
                            && extra[1..].bytes().all(|b| b.is_ascii_digit())
                            && !candidates.contains(&id_path(extra))
                        {
                            candidates.push(id_path(extra));
                        }
                    }
                }
            }
        }
        for p in &candidates {
            if !cache.contains_key(p) {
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
        }
        if !candidates.is_empty() {
            let assigned = partials_by_model.entry(path.to_owned()).or_insert_with(Vec::new);
            for candidate in &candidates {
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
            let mut matches = candidates
                .iter()
                .filter_map(|p| cache[p].as_ref()?.bone_index(name).map(|i| (p, i)));
            if let Some((p, i)) = matches.next() {
                ensure!(
                    matches.next().is_none(),
                    "ambiguous partial rig for {name} in {path}"
                );
                *name = partial::key(p, i);
                continue;
            }
            ensure!(
                base.bone_index(name).is_some(),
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
