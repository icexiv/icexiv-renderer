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

use anyhow::{Context, Result};
use crate::assets::avfx::{
    AvfxEffectorData, AvfxFile, AvfxParticleData, ParticleType, VfxBindPoint, VfxTextureRgba,
    };
use crate::assets::{WeaponVfxAttachment, WeaponVfxAttachments, WeaponVfxData};
use crate::assets::{ImcFile, ModelSkeleton, imc_slot_offset, load_skeleton_from_sklb_bytes};
use crate::assets::resource::Resource;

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
) -> Result<Option<WeaponVfxAttachments>> {
    load_equipment_attachments_with_eid(source, model_paths, variant, preloaded_skeleton, None)
}

/// As [`load_equipment_attachments_from_resource`], but a dressed actor can
/// override the character EID path. Try-on races need their own bind-point
/// table; the equipment MDL filename only identifies the preview race.
pub fn load_equipment_attachments_with_eid<R: Resource>(
    source: &mut R,
    model_paths: &[String],
    variant: u16,
    preloaded_skeleton: Option<&ModelSkeleton>,
    eid_override: Option<&str>,
) -> Result<Option<WeaponVfxAttachments>> {
    let owners = model_paths
        .iter()
        .filter_map(|path| equipment_owner(path, variant))
        .collect::<Vec<_>>();
    load_owners(source, owners, preloaded_skeleton, eid_override)
}

/// Load resident VFX on monster or demihuman body/equipment MDLs.
pub fn load_chara_attachments_from_resource<R: Resource>(
    source: &mut R,
    model_paths: &[String],
    variant: u16,
    preloaded_skeleton: Option<&ModelSkeleton>,
) -> Result<Option<WeaponVfxAttachments>> {
    let owners = model_paths
        .iter()
        .filter_map(|path| chara_owner(path, variant))
        .collect::<Vec<_>>();
    load_owners(source, owners, preloaded_skeleton, None)
}

/// Load the resident effect on one weapon MDL. Kept as a thin wrapper so callers
/// can share the item export path.
pub fn load_weapon_attachments_from_resource<R: Resource>(
    source: &mut R,
    model: &crate::assets::WeaponModelData,
) -> Result<Option<WeaponVfxAttachments>> {
    crate::assets::load_weapon_vfx_attachments_from_resource(source, model)
}

/// Cheap preflight for export: does this equipment/accessory MDL's IMC variant
/// declare a VFX id? Avoids loading materials and geometry when it does not.
pub fn equipment_vfx_id<R: Resource>(
    source: &mut R,
    model_path: &str,
    variant: u16,
) -> Result<Option<u8>> {
    let Some(owner) = equipment_owner(model_path, variant) else {
        return Ok(None);
    };
    read_vfx_id(source, &owner)
}

/// Preflight for monster/demihuman body or equipment MDLs.
pub fn chara_vfx_id<R: Resource>(
    source: &mut R,
    model_path: &str,
    variant: u16,
) -> Result<Option<u8>> {
    let Some(owner) = chara_owner(model_path, variant) else {
        return Ok(None);
    };
    read_vfx_id(source, &owner)
}

fn read_vfx_id<R: Resource>(source: &mut R, owner: &OwnerModel) -> Result<Option<u8>> {
    let id = read_imc_entry(source, owner)?.map_or(0, |entry| entry.vfx);
    Ok((id != 0).then_some(id))
}

pub(super) fn chara_attribute_mask<R: Resource>(
    source: &mut R,
    model_path: &str,
    variant: u16,
) -> Result<u32> {
    let Some(owner) = chara_owner(model_path, variant) else {
        return Ok(0);
    };
    Ok(read_imc_entry(source, &owner)?.map_or(0, |entry| u32::from(entry.attribute_mask())))
}

fn read_imc_entry<R: Resource>(source: &mut R, owner: &OwnerModel) -> Result<Option<crate::assets::ImcEntry>> {
    let bytes = match source.read(&owner.imc_path) {
        Ok(bytes) => bytes,
        Err(crate::assets::resource::Error::FileNotFound { .. }) => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read IMC {}", owner.imc_path));
        }
    };
    let imc = ImcFile::parse(&bytes)
        .with_context(|| format!("failed to parse IMC {}", owner.imc_path))?;
    Ok(Some(*imc.entry(owner.variant, usize::from(owner.part))))
}

fn load_owners<R: Resource>(
    source: &mut R,
    owners: Vec<OwnerModel>,
    preloaded_skeleton: Option<&ModelSkeleton>,
    eid_override: Option<&str>,
) -> Result<Option<WeaponVfxAttachments>> {
    if owners.is_empty() {
        return Ok(None);
    }
    let mut loaded = WeaponVfxAttachments::default();
    for owner in owners {
        let result = load_owner(source, &owner, preloaded_skeleton, eid_override);
        match result {
            Ok(Some(data)) => loaded.attachments.push(WeaponVfxAttachment {
                model_path: owner.model_path,
                data,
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

fn load_owner<R: Resource>(
    source: &mut R,
    owner: &OwnerModel,
    preloaded_skeleton: Option<&ModelSkeleton>,
    eid_override: Option<&str>,
) -> Result<Option<WeaponVfxData>> {
    let imc_bytes = match source.read(&owner.imc_path) {
        Ok(bytes) => bytes,
        Err(crate::assets::resource::Error::FileNotFound { .. }) => return Ok(None),
        Err(error) => {
            return Err(error).with_context(|| format!("failed to read IMC {}", owner.imc_path));
        }
    };
    let imc = ImcFile::parse(&imc_bytes)
        .with_context(|| format!("failed to parse IMC {}", owner.imc_path))?;
    let vfx_id = imc.entry(owner.variant, usize::from(owner.part)).vfx;
    if vfx_id == 0 {
        return Ok(None);
    }

    let mut diagnostics = Vec::new();
    let mut unavailable = Vec::new();
    let mut loaded_file = None;
    for path in vfx_candidates(&owner.avfx_stem, vfx_id) {
        let bytes = match source.read(&path) {
            Ok(bytes) => bytes,
            Err(crate::assets::resource::Error::FileNotFound { .. }) => {
                unavailable.push(format!("AVFX not found: {path}"));
                continue;
            }
            Err(error) => {
                diagnostics.push(format!("failed to read AVFX {path}: {error}"));
                continue;
            }
        };
        match AvfxFile::parse(&bytes) {
            Ok(mut file) => {
                retain_renderer_supported_diagnostics(&mut file);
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

    let textures = load_textures(source, &file, &mut diagnostics);
    let skeleton = match preloaded_skeleton {
        Some(skeleton) => Some(skeleton.clone()),
        None => load_skeleton(source, owner, &mut diagnostics),
    };
    let bind_points = load_bind_points(source, owner, eid_override, &mut diagnostics);

    Ok(Some(WeaponVfxData {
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
pub fn refine_attachments(mounts: &mut WeaponVfxAttachments) {
    for attachment in &mut mounts.attachments {
        retain_renderer_supported_diagnostics(&mut attachment.data.file);
    }
}

/// The pinned data parser emits conservative diagnostics for capabilities that
/// this renderer owns or has since connected. Keep the remaining warnings so
/// manifests describe actual preview gaps rather than stale parser defaults.
fn retain_renderer_supported_diagnostics(file: &mut AvfxFile) {
    let warnings = std::mem::take(&mut file.warnings);
    file.warnings = warnings
        .into_iter()
        .filter(|warning| {
            !warning.contains("bATM=1 tone-map application is parsed but the VFX forward target")
                && !warning.contains("EnvT/DirT=")
                && !warning.contains("bAFg=1 requests particle fog")
                && !warning.contains("binder transform options have incomplete runtime support")
                && !warning.contains("binder position animation is parsed but unsupported")
                && !warning.contains("AvfxMain.DLST/PL1S/PL2S=")
                && !warning.contains("AvfxMain.bLTS=1")
                && !warning.contains("global fog")
                && !(warning.contains("AvfxMain.NCB/NCE=") && file.global.is_clip_own_setting)
                && !(warning.contains("AvfxMain.FCB/FCE=") && file.global.is_clip_own_setting)
                && !clip_is_applied(file, warning)
                && !depth_offset_is_rendered(file, warning)
                && !soft_particle_is_rendered(file, warning)
                && !point_effector_is_sampled(file, warning)
                && !model_skin_is_rendered(file, warning)
                && !binder_motion_is_sampled(file, warning)
        })
        .collect();
}

/// Every connected geometry path carries the authored depth-offset lanes.
/// Decal/DecalRing apply them while reconstructing the projected volume;
/// ModelSkin particles are skipped as a whole, so a local offset cannot be a
/// separate gap. The pinned parser's supported-type list predates these paths,
/// so drop only that specific false diagnostic.
fn depth_offset_is_rendered(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains(".DOTy/DpOf=") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Ptcl[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.particles.get(index).is_some_and(|particle| {
        matches!(
            particle.particle_type,
            Some(
                ParticleType::Disc
                    | ParticleType::Polygon
                    | ParticleType::Line
                    | ParticleType::Laser
                    | ParticleType::Polyline
                    | ParticleType::Windmill
                    | ParticleType::Decal
                    | ParticleType::DecalRing
                    | ParticleType::ModelSkin
            )
        )
    })
}

/// Clip fade is applied to every geometry path that reaches a GPU instance.
/// Types the parser skips entirely keep their clip warning so the two gaps
/// are not collapsed into one claim.
fn clip_is_applied(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains(".bNea=1 near clip") && !warning.contains(".bFar=1 far clip") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Ptcl[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.particles.get(index).is_some_and(|particle| {
        !matches!(
            particle.particle_type,
            None | Some(
                ParticleType::Parameter
                    | ParticleType::Reserve0
                    | ParticleType::ModelSkin
                    | ParticleType::Dissolve
                    | ParticleType::Unknown(_)
            )
        )
    })
}

/// Decal/DecalRing run the scene-depth soft fade through the projected path.
/// Other geometry already has its own soft pipeline.
fn soft_particle_is_rendered(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains(".DsSp=1") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Ptcl[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.particles.get(index).is_some_and(|particle| {
        matches!(
            particle.particle_type,
            Some(ParticleType::Decal | ParticleType::DecalRing)
        )
    })
}

/// Point/directional light effectors are evaluated into the preview's two-slot
/// VFX light uniforms. Other effector payloads (blur, quake, chromatic
/// aberration) still need a postprocess stage.
fn point_effector_is_sampled(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains(".Data: effector data is retained") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Efct[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.effectors
        .get(index)
        .is_some_and(|effector| matches!(effector.data, Some(AvfxEffectorData::PointLight { .. })))
}

/// The weapon preview resolves main-hand and off-hand model surfaces and binds
/// their Aura overlays. ModelSkin particles whose target mask only selects
/// those slots are rendered; body/armor masks still need a character surface.
fn model_skin_is_rendered(file: &AvfxFile, warning: &str) -> bool {
    if !warning.contains("ModelSkin targets client model-surface") {
        return false;
    }
    let Some(rest) = warning.strip_prefix("Ptcl[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, _)| index.parse::<usize>().ok())
    else {
        return false;
    };
    file.particles.get(index).is_some_and(|particle| {
        matches!(
            &particle.data,
            AvfxParticleData::ModelSkin(data) if data.aura_target & !0b110 == 0
        )
    })
}

/// The data simulator consumes the explicit spring/carry/distance curves. A
/// Data block with only those known leaves has no additional motion left for
/// this preview to sample; unknown leaves keep the warning.
fn binder_motion_is_sampled(file: &AvfxFile, warning: &str) -> bool {
    let Some(rest) = warning.strip_prefix("Bind[") else {
        return false;
    };
    let Some(index) = rest
        .split_once(']')
        .and_then(|(index, rest)| {
            rest.starts_with(".Data: full binder motion")
                .then_some(index)
        })
        .and_then(|index| index.parse::<usize>().ok())
    else {
        return false;
    };
    let Some(data) = file
        .binders
        .get(index)
        .and_then(|binder| binder.data.as_ref())
    else {
        return false;
    };
    let known = ["SpS", "SpSR", "COF", "COFR", "Dst", "DstR"];
    data.source.scalars.is_empty()
        && data
            .source
            .curves
            .keys()
            .all(|name| known.contains(&name.as_str()))
        && data.source.curve3s.is_empty()
        && data.source.color_curves.is_empty()
}

fn load_textures<R: Resource>(
    source: &mut R,
    file: &AvfxFile,
    diagnostics: &mut Vec<String>,
) -> Vec<Option<VfxTextureRgba>> {
    let mut textures = Vec::with_capacity(file.texture_paths.len());
    for texture_path in &file.texture_paths {
        let decoded = source
            .read(texture_path)
            .map_err(|error| {
                diagnostics.push(format!("failed to read texture {texture_path}: {error}"))
            })
            .ok()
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

fn load_skeleton<R: Resource>(
    source: &mut R,
    owner: &OwnerModel,
    diagnostics: &mut Vec<String>,
) -> Option<ModelSkeleton> {
    let path = skeleton_path(owner.skeleton);
    match source.read(&path) {
        Ok(bytes) => match load_skeleton_from_sklb_bytes(&bytes) {
            Ok(skeleton) => Some(skeleton),
            Err(error) => {
                diagnostics.push(format!("failed to parse VFX skeleton {path}: {error}"));
                None
            }
        },
        Err(crate::assets::resource::Error::FileNotFound { .. }) => {
            diagnostics.push(format!("VFX owner skeleton unavailable: {path}"));
            None
        }
        Err(error) => {
            diagnostics.push(format!("VFX skeleton read failed: {path}: {error}"));
            None
        }
    }
}

fn load_bind_points<R: Resource>(
    source: &mut R,
    owner: &OwnerModel,
    eid_override: Option<&str>,
    diagnostics: &mut Vec<String>,
) -> Vec<VfxBindPoint> {
    let mut points = Vec::new();
    let eid_path = eid_override.map_or_else(|| eid_path(owner.skeleton), str::to_owned);
    match source.read(&eid_path) {
        Ok(bytes) => match eid::points(&bytes) {
            Ok(mut parsed) => points.append(&mut parsed),
            Err(error) => diagnostics.push(format!("failed to parse EID {eid_path}: {error:#}")),
        },
        Err(crate::assets::resource::Error::FileNotFound { .. }) => {
            diagnostics.push(format!("VFX bind point EID unavailable: {eid_path}"));
        }
        Err(error) => diagnostics.push(format!("VFX EID read failed: {eid_path}: {error}")),
    }

    if owner.mdl_bind_points {
        match source.read(&owner.model_path) {
            Ok(bytes) => match crate::assets::mdl_metadata::mdl_element_ids_from_mdl_bytes(&bytes) {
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
            },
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
    // CharaModelData.loaded_paths also contains materials and textures. Only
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
    fn chara_attribute_mask_uses_selected_imc_variant_without_sound_bits() {
        let imc = [1, 0, 1, 0, 1, 0, 0, 0, 0, 0, 1, 0, 1, 252, 1, 0];
        let path = "chara/monster/m0997/obj/body/b0001/b0001.imc";
        let mdl = "chara/monster/m0997/obj/body/b0001/model/m0997b0001.mdl";
        let mut source =
            crate::assets::resource::MemoryResource::new([(path.to_owned(), imc.to_vec())].into());
        assert_eq!(chara_attribute_mask(&mut source, mdl, 0).unwrap(), 0);
        assert_eq!(chara_attribute_mask(&mut source, mdl, 1).unwrap(), 1);
        assert_eq!(chara_vfx_id(&mut source, mdl, 1).unwrap(), Some(1));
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
}
