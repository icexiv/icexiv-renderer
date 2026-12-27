//! Resident VFX mounted by non-weapon MDL owners.
//!
//! The weapon loader in `icexiv-data` only understands `chara/weapon/...`. The
//! same IMC → AVFX → bind-point contract also covers equipment, accessories,
//! barding and monster bodies. This module resolves those owners without
//! changing the pinned data crate revision:
//!
//! * the IMC supplying `VfxId` lives beside the owner MDL;
//! * the AVFX lives under the owner's `vfx/eff/` directory;
//! * equipment/accessory bind points come from the character `.eid` table,
//!   monster/demihuman bind points from their own `.eid` table;
//! * a weapon continues to use its MDL ElementId table and weapon SKLB.

use crate::assets::avfx::{AvfxFile, VfxBindPoint, VfxTextureRgba};
use crate::assets::resource::{AsyncResource, Resource};
use crate::assets::{ImcFile, ModelSkeleton, imc_slot_offset, load_skeleton_from_sklb_bytes};
use crate::assets::{ModelVfxAttachment, ModelVfxAttachments, ModelVfxData};
use anyhow::{Context, Result};

use crate::scene::eid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkeletonId {
    Human(u16),
    Monster(u16),
    Demihuman(u16),
}

#[derive(Clone, Debug)]
struct OwnerModel {
    model_path: String,
    imc_path: String,
    avfx_stem: String,
    part: u8,
    variant: u16,
    skeleton: SkeletonId,
    mdl_bind_points: bool,
}

/// Load all resident VFX on a set of loaded equipment/accessory MDLs.
///
/// `variant` is the IMC subset selected by the item's packed model id.
/// `preloaded_skeleton` lets a dressed actor reuse its already assembled
/// skeleton instead of parsing the base SKLB again; the EID table is still read
/// from the resource so equipment bind points follow the character.
pub fn load_equipment_attachments_from_resource<R: Resource>(
    source: &mut R,
    model_paths: &[String],
    variant: u16,
    preloaded_skeleton: Option<&ModelSkeleton>,
) -> Result<Option<ModelVfxAttachments>> {
    crate::assets::resource::block_on_ready(load_equipment_attachments_from_async_resource(
        &crate::assets::SyncResource::new(source),
        model_paths,
        variant,
        preloaded_skeleton,
    ))
}

pub async fn load_equipment_attachments_from_async_resource<R: AsyncResource>(
    source: &R,
    model_paths: &[String],
    variant: u16,
    preloaded_skeleton: Option<&ModelSkeleton>,
) -> Result<Option<ModelVfxAttachments>> {
    load_equipment_attachments_with_eid(source, model_paths, variant, preloaded_skeleton, None)
        .await
}

/// As [`load_equipment_attachments_from_resource`], but a dressed actor can
/// override the character EID path. Try-on races need their own bind-point
/// table; the equipment MDL filename only identifies the preview race.
pub async fn load_equipment_attachments_with_eid<R: AsyncResource>(
    source: &R,
    model_paths: &[String],
    variant: u16,
    preloaded_skeleton: Option<&ModelSkeleton>,
    eid_override: Option<&str>,
) -> Result<Option<ModelVfxAttachments>> {
    let owners = model_paths
        .iter()
        .filter_map(|path| equipment_owner(path, variant))
        .collect::<Vec<_>>();
    load_owners(source, owners, preloaded_skeleton, eid_override).await
}

/// Load resident VFX on monster or demihuman body/equipment MDLs.
pub fn load_chara_attachments_from_resource<R: Resource>(
    source: &mut R,
    model_paths: &[String],
    variant: u16,
    preloaded_skeleton: Option<&ModelSkeleton>,
) -> Result<Option<ModelVfxAttachments>> {
    crate::assets::resource::block_on_ready(load_chara_attachments_from_async_resource(
        &crate::assets::SyncResource::new(source),
        model_paths,
        variant,
        preloaded_skeleton,
    ))
}

pub async fn load_chara_attachments_from_async_resource<R: AsyncResource>(
    source: &R,
    model_paths: &[String],
    variant: u16,
    preloaded_skeleton: Option<&ModelSkeleton>,
) -> Result<Option<ModelVfxAttachments>> {
    let owners = model_paths
        .iter()
        .filter_map(|path| chara_owner(path, variant))
        .collect::<Vec<_>>();
    load_owners(source, owners, preloaded_skeleton, None).await
}

/// Load resident (`is_auto_play == true`) VFX declared by a furniture SGB tree.
pub fn load_furniture_attachments_from_resource<R: Resource>(
    source: &mut R,
    sgb_path: &str,
    primary_model_path: &str,
) -> Result<Option<ModelVfxAttachments>> {
    crate::assets::resource::block_on_ready(load_furniture_attachments_from_async_resource(
        &crate::assets::SyncResource::new(source),
        sgb_path,
        primary_model_path,
    ))
}

pub async fn load_furniture_attachments_from_async_resource<R: AsyncResource>(
    source: &R,
    sgb_path: &str,
    primary_model_path: &str,
) -> Result<Option<ModelVfxAttachments>> {
    let sgb_assets = crate::assets::loaders::collect_furniture_sgb_assets_from_async_resource(
        source, sgb_path,
    )
    .await
    .map_err(|error| anyhow::anyhow!("failed to collect furniture SGB VFX: {error}"))?;
    load_furniture_vfx_instances_from_async_resource(
        source,
        &sgb_assets.vfx_instances,
        primary_model_path,
    )
    .await
}

pub(crate) async fn load_furniture_vfx_instances_from_async_resource<R: AsyncResource>(
    source: &R,
    vfx_instances: &[crate::assets::furniture::FurnitureSgbVfxInstance],
    primary_model_path: &str,
) -> Result<Option<ModelVfxAttachments>> {
    let auto_play: Vec<_> = vfx_instances
        .iter()
        .filter(|vfx| vfx.is_auto_play)
        .collect();
    if auto_play.is_empty() {
        return Ok(None);
    }
    let mut loaded = ModelVfxAttachments::default();
    for vfx in auto_play {
        let bytes = match source.read(&vfx.path).await {
            Ok(bytes) => bytes,
            Err(error) => {
                loaded
                    .diagnostics
                    .push(format!("{}: failed to read furniture AVFX: {error}", vfx.path));
                continue;
            }
        };
        let mut file = match AvfxFile::parse(&bytes) {
            Ok(file) => file,
            Err(error) => {
                loaded.diagnostics.push(format!(
                    "{}: failed to parse furniture AVFX: {error}",
                    vfx.path
                ));
                continue;
            }
        };
        super::diagnostics::retain_scene_gaps(&mut file);
        let mut diagnostics = Vec::new();
        let textures = load_textures(source, &file, &mut diagnostics).await;
        let local_transform =
            (!vfx.local_transform.abs_diff_eq(glam::Mat4::IDENTITY, 1e-6))
                .then_some(vfx.local_transform);
        let color = (vfx.color != [255, 255, 255, 255])
            .then(|| vfx.color.map(|channel| f32::from(channel) / 255.0));
        let speed = ((vfx.speed - 1.0).abs() > 1e-6 && vfx.speed.is_finite() && vfx.speed >= 0.0)
            .then_some(vfx.speed);
        loaded.attachments.push(ModelVfxAttachment {
            model_path: primary_model_path.to_owned(),
            data: ModelVfxData {
                avfx_path: vfx.path.clone(),
                vfx_id: 0,
                bind_points: Vec::new(),
                skeleton: None,
                file,
                textures,
                diagnostics,
            },
            local_transform,
            color,
            speed,
        });
    }
    if !loaded.attachments.is_empty() {
        Ok(Some(loaded))
    } else if loaded.diagnostics.is_empty() {
        Ok(None)
    } else {
        Err(anyhow::anyhow!("{}", loaded.diagnostics.join("\n")))
    }
}

/// Scene actions can bind to a monster or demihuman even when its IMC variant
/// has no resident effect. EID records take precedence over MDL ElementIds.
pub(super) async fn chara_action_bind_points<R: AsyncResource>(
    source: &R,
    mounts: &mut ModelVfxAttachments,
    variant: u16,
) -> Vec<VfxBindPoint> {
    let mut points = Vec::new();
    let mut ids = std::collections::HashSet::new();
    for path in &mounts.model_skin_targets.body {
        let loaded;
        let owner_points =
            if let Some(mount) = mounts.attachments.iter().find(|m| &m.model_path == path) {
                &mount.data.bind_points
            } else if let Some(owner) = chara_owner(path, variant) {
                loaded = load_bind_points(source, &owner, None, &mut mounts.diagnostics).await;
                &loaded
            } else {
                continue;
            };
        points.extend(owner_points.iter().filter(|p| ids.insert(p.id)).cloned());
    }
    points
}

/// Cheap preflight for export: does this equipment/accessory MDL's IMC variant
/// declare a VFX id? Avoids loading materials and geometry when it does not.
pub fn equipment_vfx_id<R: Resource>(
    source: &mut R,
    model_path: &str,
    variant: u16,
) -> Result<Option<u8>> {
    crate::assets::resource::block_on_ready(equipment_vfx_id_async(
        &crate::assets::SyncResource::new(source),
        model_path,
        variant,
    ))
}

pub async fn equipment_vfx_id_async<R: AsyncResource>(
    source: &R,
    model_path: &str,
    variant: u16,
) -> Result<Option<u8>> {
    let Some(owner) = equipment_owner(model_path, variant) else {
        return Ok(None);
    };
    read_vfx_id(source, &owner).await
}

/// Preflight for monster/demihuman body or equipment MDLs.
pub fn chara_vfx_id<R: Resource>(
    source: &mut R,
    model_path: &str,
    variant: u16,
) -> Result<Option<u8>> {
    crate::assets::resource::block_on_ready(chara_vfx_id_async(
        &crate::assets::SyncResource::new(source),
        model_path,
        variant,
    ))
}

pub async fn chara_vfx_id_async<R: AsyncResource>(
    source: &R,
    model_path: &str,
    variant: u16,
) -> Result<Option<u8>> {
    let Some(owner) = chara_owner(model_path, variant) else {
        return Ok(None);
    };
    read_vfx_id(source, &owner).await
}

async fn read_vfx_id<R: AsyncResource>(source: &R, owner: &OwnerModel) -> Result<Option<u8>> {
    let id = read_imc_entry(source, owner)
        .await?
        .map_or(0, |entry| entry.vfx);
    Ok((id != 0).then_some(id))
}

async fn read_imc_entry<R: AsyncResource>(
    source: &R,
    owner: &OwnerModel,
) -> Result<Option<crate::assets::ImcEntry>> {
    let bytes = match source.read(&owner.imc_path).await {
        Ok(bytes) => bytes,
        Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read IMC {}", owner.imc_path));
        }
    };
    let imc = ImcFile::parse(&bytes)
        .with_context(|| format!("failed to parse IMC {}", owner.imc_path))?;
    Ok(imc.entry(owner.variant, usize::from(owner.part)).copied())
}

async fn load_owners<R: AsyncResource>(
    source: &R,
    owners: Vec<OwnerModel>,
    preloaded_skeleton: Option<&ModelSkeleton>,
    eid_override: Option<&str>,
) -> Result<Option<ModelVfxAttachments>> {
    if owners.is_empty() {
        return Ok(None);
    }
    let mut loaded = ModelVfxAttachments::default();
    for owner in owners {
        if !loaded.model_skin_targets.body.contains(&owner.model_path) {
            loaded
                .model_skin_targets
                .body
                .push(owner.model_path.clone());
        }
        let result = load_owner(source, &owner, preloaded_skeleton, eid_override).await;
        match result {
            Ok(Some(data)) => loaded.attachments.push(ModelVfxAttachment {
                model_path: owner.model_path,
                data,
                ..Default::default()
            }),
            Ok(None) => {}
            Err(error) => loaded
                .diagnostics
                .push(format!("{}: {error:#}", owner.model_path)),
        }
    }
    if !loaded.attachments.is_empty() {
        Ok(Some(loaded))
    } else if loaded.diagnostics.is_empty() {
        Ok(None)
    } else {
        // A declared mount that cannot load is a real export finding, not a
        // silent "no effect". Keep other successfully loaded pieces.
        Err(anyhow::anyhow!("{}", loaded.diagnostics.join("\n")))
    }
}

async fn load_owner<R: AsyncResource>(
    source: &R,
    owner: &OwnerModel,
    preloaded_skeleton: Option<&ModelSkeleton>,
    eid_override: Option<&str>,
) -> Result<Option<ModelVfxData>> {
    let imc_bytes = match source.read(&owner.imc_path).await {
        Ok(bytes) => bytes,
        Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read IMC {}", owner.imc_path));
        }
    };
    let imc = ImcFile::parse(&imc_bytes)
        .with_context(|| format!("failed to parse IMC {}", owner.imc_path))?;
    let vfx_id = imc.entry(owner.variant, usize::from(owner.part)).map_or(0, |entry| entry.vfx);
    if vfx_id == 0 {
        return Ok(None);
    }

    let mut diagnostics = Vec::new();
    let mut unavailable = Vec::new();
    let mut loaded_file = None;
    for path in vfx_candidates(&owner.avfx_stem, vfx_id) {
        let bytes = match source.read(&path).await {
            Ok(bytes) => bytes,
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => {
                unavailable.push(format!("AVFX not found: {path}"));
                continue;
            }
            Err(error) => {
                diagnostics.push(format!("failed to read AVFX {path}: {error}"));
                break;
            }
        };
        match AvfxFile::parse(&bytes) {
            Ok(mut file) => {
                super::diagnostics::retain_scene_gaps(&mut file);
                loaded_file = Some((path, file));
                break;
            }
            Err(error) => diagnostics.push(format!("failed to parse AVFX {path}: {error}")),
        }
    }
    let Some((avfx_path, file)) = loaded_file else {
        diagnostics.extend(unavailable);
        return Err(anyhow::anyhow!(
            "failed to load VFX {vfx_id} mounted by {}:\n{}",
            owner.imc_path,
            diagnostics.join("\n")
        ));
    };

    let textures = load_textures(source, &file, &mut diagnostics).await;
    let skeleton = match preloaded_skeleton {
        Some(skeleton) => Some(skeleton.clone()),
        None => load_skeleton(source, owner, &mut diagnostics).await,
    };
    let bind_points = load_bind_points(source, owner, eid_override, &mut diagnostics).await;

    Ok(Some(ModelVfxData {
        avfx_path,
        vfx_id,
        bind_points,
        skeleton,
        file,
        textures,
        diagnostics,
    }))
}

/// Apply the renderer capability filter to an already loaded mount group.
pub fn refine_attachments(mounts: &mut ModelVfxAttachments) {
    for attachment in &mut mounts.attachments {
        super::diagnostics::retain_scene_gaps(&mut attachment.data.file);
    }
}

async fn load_textures<R: AsyncResource>(
    source: &R,
    file: &AvfxFile,
    diagnostics: &mut Vec<String>,
) -> Vec<Option<VfxTextureRgba>> {
    let mut textures = Vec::with_capacity(file.texture_paths.len());
    let requests: Vec<_> = file
        .texture_paths
        .iter()
        .map(crate::assets::AssetRequest::required)
        .collect();
    for (texture_path, response) in file
        .texture_paths
        .iter()
        .zip(source.read_batch(&requests).await)
    {
        let decoded = response
            .map_err(|error| {
                diagnostics.push(format!("failed to read texture {texture_path}: {error}"))
            })
            .ok()
            .and_then(crate::assets::AssetResponse::into_bytes)
            .as_deref()
            .and_then(crate::assets::avfx::decode_atex_rgba);
        match decoded {
            Some(texture) => {
                if !texture.has_complete_source_mips() {
                    diagnostics.push(format!(
                        "texture mip chain incomplete: {texture_path} decoded {}/{} levels",
                        texture.decoded_mip_count(),
                        texture.source_mip_count,
                    ));
                }
                textures.push(Some(texture));
            }
            None => {
                diagnostics.push(format!("texture not decoded: {texture_path}"));
                textures.push(None);
            }
        }
    }
    textures
}

async fn load_skeleton<R: AsyncResource>(
    source: &R,
    owner: &OwnerModel,
    diagnostics: &mut Vec<String>,
) -> Option<ModelSkeleton> {
    let path = skeleton_path(owner.skeleton);
    match source.read(&path).await {
        Ok(bytes) => match load_skeleton_from_sklb_bytes(&bytes) {
            Ok(skeleton) => Some(skeleton),
            Err(error) => {
                diagnostics.push(format!("failed to parse VFX skeleton {path}: {error}"));
                None
            }
        },
        Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => {
            diagnostics.push(format!("VFX owner skeleton unavailable: {path}"));
            None
        }
        Err(error) => {
            diagnostics.push(format!("VFX skeleton read failed: {path}: {error}"));
            None
        }
    }
}

async fn load_bind_points<R: AsyncResource>(
    source: &R,
    owner: &OwnerModel,
    eid_override: Option<&str>,
    diagnostics: &mut Vec<String>,
) -> Vec<VfxBindPoint> {
    let mut points = Vec::new();
    let eid_path = eid_override.map_or_else(|| eid_path(owner.skeleton), str::to_owned);
    match source.read(&eid_path).await {
        Ok(bytes) => match eid::points(&bytes) {
            Ok(mut parsed) => points.append(&mut parsed),
            Err(error) => diagnostics.push(format!("failed to parse EID {eid_path}: {error:#}")),
        },
        Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => {
            diagnostics.push(format!("VFX bind point EID unavailable: {eid_path}"));
        }
        Err(error) => diagnostics.push(format!("VFX EID read failed: {eid_path}: {error}")),
    }

    if owner.mdl_bind_points {
        match source.read(&owner.model_path).await {
            Ok(bytes) => {
                match crate::assets::mdl_metadata::mdl_element_ids_from_mdl_bytes(&bytes) {
                    Ok(ids) => {
                        for id in ids {
                            if points.iter().any(|point| point.id == id.id) {
                                continue;
                            }
                            points.push(VfxBindPoint {
                                id: id.id,
                                parent_bone: id.parent_bone,
                                translate: id.translate,
                                rotate: id.rotate,
                            });
                        }
                    }
                    Err(error) => diagnostics.push(format!(
                        "failed to parse VFX bind points from {}: {error:#}",
                        owner.model_path
                    )),
                }
            }
            Err(error) => diagnostics.push(format!(
                "VFX bind point resource unavailable: {}: {error}",
                owner.model_path
            )),
        }
    }
    points
}

fn equipment_owner(model_path: &str, variant: u16) -> Option<OwnerModel> {
    let (root, file) = model_path.rsplit_once("/model/")?;
    let set_dir = root.rsplit('/').next()?;
    let is_accessory = root.contains("chara/accessory/");
    let prefix = if is_accessory { 'a' } else { 'e' };
    set_dir.strip_prefix(prefix)?.parse::<u16>().ok()?;
    let stem = file.strip_suffix(".mdl")?;
    let part = imc_slot_offset(stem.rsplit('_').next()?)? as u8;
    let race = race_from_stem(stem)?;
    let imc_name = set_dir;
    Some(OwnerModel {
        model_path: model_path.to_owned(),
        imc_path: format!("{root}/{imc_name}.imc"),
        avfx_stem: format!("{root}/vfx/eff/v{prefix}"),
        part,
        variant,
        skeleton: SkeletonId::Human(race),
        mdl_bind_points: true,
    })
}

fn chara_owner(model_path: &str, variant: u16) -> Option<OwnerModel> {
    // LoadedModel.loaded_paths also contains materials and textures. Only
    // MDLs own a skeleton/IMC/AVFX set; treating a .mtrl or .tex as one made
    // bind-point loading try to parse those bytes as an MDL element table.
    if !model_path.ends_with(".mdl") {
        return None;
    }
    if let Some((object_root, _)) = model_path.split_once("/obj/body/") {
        let object_dir = object_root.rsplit('/').next()?;
        let model_id = object_dir.strip_prefix('m')?.parse::<u16>().ok()?;
        let body_dir = model_path.split("/obj/body/").nth(1)?.split('/').next()?;
        body_dir.strip_prefix('b')?.parse::<u16>().ok()?;
        return Some(OwnerModel {
            model_path: model_path.to_owned(),
            imc_path: format!("{object_root}/obj/body/{body_dir}/{body_dir}.imc"),
            avfx_stem: format!("{object_root}/obj/body/{body_dir}/vfx/eff/vm"),
            part: 0,
            variant,
            skeleton: SkeletonId::Monster(model_id),
            mdl_bind_points: true,
        });
    }
    let (root, file) = model_path.rsplit_once("/model/")?;
    let object_root = root.rsplit_once("/obj/")?;
    let obj_root = format!("{}/obj/{}", object_root.0, object_root.1);
    let set_dir = obj_root.rsplit('/').next()?;
    let set_id = set_dir.strip_prefix('e')?.parse::<u16>().ok()?;
    let stem = file.strip_suffix(".mdl")?;
    let part = imc_slot_offset(stem.rsplit('_').next()?)? as u8;
    let chara_dir = model_path
        .split("chara/demihuman/")
        .nth(1)?
        .split('/')
        .next()?;
    let model_id = chara_dir.strip_prefix('d')?.parse::<u16>().ok()?;
    let _ = set_id;
    Some(OwnerModel {
        model_path: model_path.to_owned(),
        imc_path: format!("{obj_root}/{set_dir}.imc"),
        avfx_stem: format!("{obj_root}/vfx/eff/ve"),
        part,
        variant,
        skeleton: SkeletonId::Demihuman(model_id),
        mdl_bind_points: true,
    })
}

fn race_from_stem(stem: &str) -> Option<u16> {
    let rest = stem.strip_prefix('c')?;
    rest.get(..4)?.parse().ok()
}

fn vfx_candidates(stem: &str, vfx_id: u8) -> Vec<String> {
    let mut digits = Vec::new();
    for form in [
        format!("{vfx_id:04}"),
        format!("{vfx_id:03}"),
        format!("{vfx_id:02}"),
        vfx_id.to_string(),
    ] {
        if !digits.contains(&form) {
            digits.push(form);
        }
    }
    digits
        .into_iter()
        .map(|digits| format!("{stem}{digits}.avfx"))
        .collect()
}

fn skeleton_path(id: SkeletonId) -> String {
    match id {
        SkeletonId::Human(race) => {
            format!("chara/human/c{race:04}/skeleton/base/b0001/skl_c{race:04}b0001.sklb")
        }
        SkeletonId::Monster(model) => {
            format!("chara/monster/m{model:04}/skeleton/base/b0001/skl_m{model:04}b0001.sklb")
        }
        SkeletonId::Demihuman(model) => {
            format!("chara/demihuman/d{model:04}/skeleton/base/b0001/skl_d{model:04}b0001.sklb")
        }
    }
}

fn eid_path(id: SkeletonId) -> String {
    match id {
        SkeletonId::Human(race) => {
            format!("chara/human/c{race:04}/skeleton/base/b0001/eid_c{race:04}b0001.eid")
        }
        SkeletonId::Monster(model) => {
            format!("chara/monster/m{model:04}/skeleton/base/b0001/eid_m{model:04}b0001.eid")
        }
        SkeletonId::Demihuman(model) => {
            format!("chara/demihuman/d{model:04}/skeleton/base/b0001/eid_d{model:04}b0001.eid")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equipment_paths_use_set_imc_and_human_skeleton() {
        let owner = equipment_owner("chara/equipment/e0806/model/c0101e0806_top.mdl", 1).unwrap();
        assert_eq!(owner.imc_path, "chara/equipment/e0806/e0806.imc");
        assert_eq!(owner.avfx_stem, "chara/equipment/e0806/vfx/eff/ve");
        assert_eq!(owner.part, 1);
        assert_eq!(owner.skeleton, SkeletonId::Human(101));
        assert_eq!(
            eid_path(owner.skeleton),
            "chara/human/c0101/skeleton/base/b0001/eid_c0101b0001.eid"
        );
    }

    #[test]
    fn accessory_paths_use_accessory_root() {
        let owner = equipment_owner("chara/accessory/a0001/model/c0101a0001_ear.mdl", 2).unwrap();
        assert_eq!(owner.imc_path, "chara/accessory/a0001/a0001.imc");
        assert_eq!(owner.avfx_stem, "chara/accessory/a0001/vfx/eff/va");
        assert_eq!(owner.part, 0);
    }

    #[test]
    fn monster_paths_use_body_imc_and_vm_prefix() {
        let owner =
            chara_owner("chara/monster/m0023/obj/body/b0002/model/m0023b0002.mdl", 1).unwrap();
        assert_eq!(
            owner.imc_path,
            "chara/monster/m0023/obj/body/b0002/b0002.imc"
        );
        assert_eq!(
            owner.avfx_stem,
            "chara/monster/m0023/obj/body/b0002/vfx/eff/vm"
        );
        assert_eq!(owner.skeleton, SkeletonId::Monster(23));
    }

    #[test]
    fn chara_owner_ignores_loaded_materials_and_textures() {
        for path in [
            "chara/monster/m0168/obj/body/b0001/material/v0001/mt_m0168b0001_a.mtrl",
            "chara/monster/m0168/obj/body/b0001/texture/v01_m0168b0001_d.tex",
            "chara/monster/m0168/obj/body/b0001/vfx/eff/vm0011.avfx",
        ] {
            assert!(chara_owner(path, 1).is_none(), "{path}");
        }
        assert!(
            chara_owner("chara/monster/m0168/obj/body/b0001/model/m0168b0001.mdl", 1).is_some()
        );
    }

    #[test]
    fn demihuman_barding_uses_slot_and_ve_prefix() {
        let owner = chara_owner(
            "chara/demihuman/d0001/obj/equipment/e0006/model/d0001e0006_top.mdl",
            1,
        )
        .unwrap();
        assert_eq!(
            owner.imc_path,
            "chara/demihuman/d0001/obj/equipment/e0006/e0006.imc"
        );
        assert_eq!(
            owner.avfx_stem,
            "chara/demihuman/d0001/obj/equipment/e0006/vfx/eff/ve"
        );
        assert_eq!(owner.part, 1);
        assert_eq!(owner.skeleton, SkeletonId::Demihuman(1));
    }

    #[test]
    fn short_vfx_ids_try_zero_padded_then_plain_names() {
        assert_eq!(
            vfx_candidates("chara/equipment/e0806/vfx/eff/ve", 2),
            vec![
                "chara/equipment/e0806/vfx/eff/ve0002.avfx",
                "chara/equipment/e0806/vfx/eff/ve002.avfx",
                "chara/equipment/e0806/vfx/eff/ve02.avfx",
                "chara/equipment/e0806/vfx/eff/ve2.avfx",
            ]
        );
    }

    #[test]
    fn furniture_sgb_vfx_loader_filters_auto_play_and_preserves_transform_color_and_speed() {
        use crate::assets::furniture::{
            SyntheticSgbAsset, SyntheticSgbInstance, synthetic_sgb_with_instances,
        };
        use crate::assets::MemoryResource;
        use std::collections::HashMap;

        let root = "bgcommon/hou/indoor/general/1026/asset/fun_b0_m1026.sgb";
        let nested = "bgcommon/hou/indoor/general/1026/asset/fun_b0_m1026a.sgb";
        let auto_a = "bgcommon/hou/common/vfx/eff/auto_a.avfx";
        let auto_b = "bgcommon/hou/common/vfx/eff/auto_b.avfx";
        let manual = "bgcommon/hou/common/vfx/eff/manual.avfx";
        let empty_avfx = b"XFVA\0\0\0\0".to_vec();

        let files = HashMap::from([
            (
                root.to_owned(),
                synthetic_sgb_with_instances(&[
                    SyntheticSgbInstance {
                        translation: [0.0, 1.0, 0.5],
                        rotation: [0.0; 3],
                        scale: [1.0; 3],
                        asset: SyntheticSgbAsset::SharedGroup { path: nested },
                    },
                    SyntheticSgbInstance {
                        translation: [0.0; 3],
                        rotation: [0.0; 3],
                        scale: [1.0; 3],
                        asset: SyntheticSgbAsset::Vfx {
                            path: auto_b,
                            color: [255, 255, 255, 255],
                            is_auto_play: true,
                            speed: 1.0,
                        },
                    },
                ]),
            ),
            (
                nested.to_owned(),
                synthetic_sgb_with_instances(&[
                    SyntheticSgbInstance {
                        translation: [0.25, 0.5, -0.25],
                        rotation: [0.0; 3],
                        scale: [2.0; 3],
                        asset: SyntheticSgbAsset::Vfx {
                            path: auto_a,
                            color: [128, 255, 64, 255],
                            is_auto_play: true,
                            speed: 0.5,
                        },
                    },
                    SyntheticSgbInstance {
                        translation: [0.0; 3],
                        rotation: [0.0; 3],
                        scale: [1.0; 3],
                        asset: SyntheticSgbAsset::Vfx {
                            path: manual,
                            color: [255; 4],
                            is_auto_play: false,
                            speed: 1.0,
                        },
                    },
                ]),
            ),
            (auto_a.to_owned(), empty_avfx.clone()),
            (auto_b.to_owned(), empty_avfx.clone()),
            (manual.to_owned(), empty_avfx),
        ]);
        let mut resource = MemoryResource::new(files);
        let primary_mdl = "bgcommon/hou/indoor/general/1026/bgparts/fun_b0_m1026a.mdl";
        let loaded =
            load_furniture_attachments_from_resource(&mut resource, root, primary_mdl)
                .expect("furniture vfx should load")
                .expect("two auto-play attachments");

        assert_eq!(loaded.attachments.len(), 2);
        let first = &loaded.attachments[0];
        assert_eq!(first.model_path, primary_mdl);
        assert_eq!(first.data.avfx_path, auto_a);
        let expected_mat = glam::Mat4::from_scale_rotation_translation(
            glam::Vec3::splat(2.0),
            glam::Quat::IDENTITY,
            glam::Vec3::new(0.25, 1.5, 0.25),
        );
        assert!(
            first
                .local_transform
                .expect("non-identity local transform")
                .abs_diff_eq(expected_mat, 1e-5)
        );
        assert_eq!(
            first.color,
            Some([128.0 / 255.0, 1.0, 64.0 / 255.0, 1.0])
        );
        assert_eq!(first.speed, Some(0.5));

        let second = &loaded.attachments[1];
        assert_eq!(second.data.avfx_path, auto_b);
        assert_eq!(second.local_transform, None);
        assert_eq!(second.color, None);
        assert_eq!(second.speed, None);
    }
}
