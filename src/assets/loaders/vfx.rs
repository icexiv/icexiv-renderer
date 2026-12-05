use crate::assets::model::{LoadedModel, PackedModelId};
use crate::assets::resource::{AsyncResource, SyncResource, block_on_ready};
use crate::assets::skeleton::{ModelSkeleton, load_skeleton_from_sklb_bytes};

/// 解析已加载主模型挂载的常驻 VFX。IMC、AVFX 与绑点仅使用实际加载的 body。
/// 确认 IMC 缺失或 VfxId 为零时返回 `Ok(None)`；原生接口无法区分部分底层读取错误。
/// 可识别的 IMC 读取/解析错误或挂载的 AVFX 全部加载失败时返回错误。
/// 同 body 文件名回退成功时保留读取/解析诊断；贴图失败保留索引占位。
pub fn load_weapon_vfx_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    model: &LoadedModel,
) -> anyhow::Result<Option<crate::assets::WeaponVfxData>> {
    block_on_ready(load_weapon_vfx_from_async_resource(
        &SyncResource::new(resource),
        model,
    ))
}

pub async fn load_weapon_vfx_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    model: &LoadedModel,
) -> anyhow::Result<Option<crate::assets::WeaponVfxData>> {
    load_weapon_vfx_model_from_async_resource(
        resource,
        model.model_main,
        primary_weapon_mdl_path(model)?,
    )
    .await
}

async fn load_weapon_vfx_model_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    model: PackedModelId,
    model_path: &str,
) -> anyhow::Result<Option<crate::assets::WeaponVfxData>> {
    use anyhow::Context;

    let Some(body_id) = weapon_vfx_body(model, model_path)? else {
        return Ok(None);
    };
    let imc_path = weapon_vfx_imc_path(model.model_id, body_id);
    let imc_bytes = match resource.read(&imc_path).await {
        Ok(bytes) => bytes,
        Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("failed to read IMC {imc_path}")),
    };
    let imc = crate::assets::imc::ImcFile::parse(&imc_bytes)
        .with_context(|| format!("failed to parse IMC {imc_path}"))?;
    let vfx_id = imc
        .subset_for_variant(model.variant_id)
        .first()
        .map_or(0, |entry| entry.vfx);
    if vfx_id == 0 {
        return Ok(None);
    }
    let mut diagnostics = Vec::new();
    let mut unavailable = Vec::new();
    for (_, avfx_path) in
        crate::assets::weapon_vfx_avfx_candidate_paths(model.model_id, body_id, vfx_id)
    {
        let avfx_bytes = match resource.read(&avfx_path).await {
            Ok(bytes) => bytes,
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => {
                unavailable.push(format!("AVFX not found: {avfx_path}"));
                continue;
            }
            Err(error) => {
                diagnostics.push(format!("failed to read AVFX {avfx_path}: {error}"));
                continue;
            }
        };
        let file = match crate::assets::avfx::AvfxFile::parse(&avfx_bytes) {
            Ok(file) => file,
            Err(error) => {
                diagnostics.push(format!("failed to parse AVFX {avfx_path}: {error}"));
                continue;
            }
        };
        let mut textures = Vec::new();
        for texture_path in &file.texture_paths {
            let decoded = resource
                .read(texture_path)
                .await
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
        let bind_points = match resource.read(model_path).await {
            Ok(bytes) => parse_weapon_vfx_bind_points(model_path, &bytes, &mut diagnostics),
            Err(error) => {
                diagnostics.push(format!(
                    "VFX bind point resource unavailable: {model_path}: {error}"
                ));
                Vec::new()
            }
        };
        let skeleton_path = crate::assets::skeleton::weapon_skeleton_path(model.model_id);
        let skeleton_bytes = match resource.read(&skeleton_path).await {
            Ok(bytes) => Some(bytes),
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => None,
            Err(error) => {
                diagnostics.push(format!(
                    "VFX skeleton read failed: {skeleton_path}: {error}"
                ));
                None
            }
        };
        let skeleton =
            parse_weapon_vfx_skeleton(&skeleton_path, skeleton_bytes.as_deref(), &mut diagnostics);
        return Ok(Some(crate::assets::WeaponVfxData {
            avfx_path,
            vfx_id,
            bind_points,
            skeleton,
            file,
            textures,
            diagnostics,
        }));
    }
    diagnostics.extend(unavailable);
    Err(anyhow::anyhow!(
        "failed to load VFX {vfx_id} mounted by {imc_path}:\n{}",
        diagnostics.join("\n")
    ))
}

fn primary_weapon_mdl_path(model: &LoadedModel) -> anyhow::Result<&str> {
    // The model loaders record the successfully parsed primary MDL before all
    // materials and secondary model paths.
    model
        .loaded_paths
        .iter()
        .find(|path| path.ends_with(".mdl"))
        .map(String::as_str)
        .ok_or_else(|| anyhow::anyhow!("loaded weapon model has no primary MDL path"))
}

fn weapon_vfx_body(model: PackedModelId, path: &str) -> anyhow::Result<Option<u16>> {
    if !crate::assets::weapon_model_candidate_paths(model)
        .iter()
        .any(|candidate| candidate == path)
    {
        anyhow::bail!("loaded MDL is not a candidate for this weapon: {path}");
    }
    let prefix = format!("chara/weapon/w{:04}/obj/body/b", model.model_id);
    let Some(suffix) = path.strip_prefix(&prefix) else {
        // Equipment-style glove models have no weapon-body VFX mount.
        return Ok(None);
    };
    let body_id = suffix
        .split('/')
        .next()
        .and_then(|body| body.parse::<u16>().ok())
        .ok_or_else(|| anyhow::anyhow!("invalid weapon body in loaded MDL path: {path}"))?;
    Ok(Some(body_id))
}

/// IMC supplying a weapon body's VfxId, including the paired-offhand sharing rule.
pub fn weapon_vfx_imc_path(model_id: u16, body_id: u16) -> String {
    // xivModdingFramework ImcSharingWeaponTypes / GetWeaponType and
    // VFXEditor ItemRowWeapon: these offhands share the mainhand IMC, while
    // their AVFX and MDL bind points remain in the offhand resource directory.
    let imc_model_id = match model_id {
        351..=400 | 1651..=1700 | 1851..=1900 | 2651..=2700 | 3051..=3100 | 3151..=3200 => {
            model_id - 50
        }
        _ => model_id,
    };
    crate::assets::weapon_body_imc_path(imc_model_id, body_id)
}

/// Load mounts on distinct, successfully loaded primary and secondary MDLs.
/// A broken mount is retained as a diagnostic when another effect is available;
/// with no successful effects, any mount failure is returned as an error.
pub fn load_weapon_vfx_attachments_from_resource<R: crate::assets::resource::Resource>(
    resource: &mut R,
    model: &LoadedModel,
) -> anyhow::Result<Option<crate::assets::WeaponVfxAttachments>> {
    block_on_ready(load_weapon_vfx_attachments_from_async_resource(
        &SyncResource::new(resource),
        model,
    ))
}

pub async fn load_weapon_vfx_attachments_from_async_resource<R: AsyncResource + ?Sized>(
    resource: &R,
    model: &LoadedModel,
) -> anyhow::Result<Option<crate::assets::WeaponVfxAttachments>> {
    let models = loaded_weapon_vfx_models(model)?;
    let mut loaded = crate::assets::WeaponVfxAttachments {
        model_skin_targets: weapon_vfx_model_targets(&models),
        ..Default::default()
    };
    for (packed, path) in models {
        let result = load_weapon_vfx_model_from_async_resource(resource, packed, path).await;
        collect_weapon_vfx_attachment(&mut loaded, path, result);
    }
    finish_weapon_vfx_attachments(loaded)
}

/// Asynchronous counterpart of [`load_weapon_vfx_attachments_from_resource`].

pub(crate) fn loaded_weapon_aura_targets(
    model: &LoadedModel,
) -> anyhow::Result<crate::assets::WeaponVfxModelTargets> {
    Ok(weapon_vfx_model_targets(&loaded_weapon_vfx_models(model)?))
}

fn weapon_vfx_model_targets(
    models: &[(PackedModelId, &str)],
) -> crate::assets::WeaponVfxModelTargets {
    crate::assets::WeaponVfxModelTargets {
        weapon: models.first().map(|(_, path)| (*path).to_string()),
        off_hand: models.get(1).map(|(_, path)| (*path).to_string()),
        ..Default::default()
    }
}

fn loaded_weapon_vfx_models(model: &LoadedModel) -> anyhow::Result<Vec<(PackedModelId, &str)>> {
    let primary_path = primary_weapon_mdl_path(model)?;
    let mut targets = vec![(model.model_main, primary_path)];
    if let Some(secondary) = model
        .model_sub
        .filter(|secondary| secondary.raw != model.model_main.raw)
    {
        let candidates = crate::assets::weapon_model_candidate_paths(secondary);
        // A declared but failed secondary must not borrow the primary's MDL,
        // even when their candidate body fallback paths overlap.
        if let Some(path) = model
            .loaded_paths
            .iter()
            .find(|path| path.as_str() != primary_path && candidates.contains(path))
        {
            targets.push((secondary, path.as_str()));
        }
    }
    Ok(targets)
}

fn collect_weapon_vfx_attachment(
    loaded: &mut crate::assets::WeaponVfxAttachments,
    model_path: &str,
    result: anyhow::Result<Option<crate::assets::WeaponVfxData>>,
) {
    match result {
        Ok(Some(data)) => loaded.attachments.push(crate::assets::WeaponVfxAttachment {
            model_path: model_path.to_string(),
            data,
        }),
        Ok(None) => {}
        Err(error) => loaded.diagnostics.push(format!("{model_path}: {error:#}")),
    }
}

fn finish_weapon_vfx_attachments(
    loaded: crate::assets::WeaponVfxAttachments,
) -> anyhow::Result<Option<crate::assets::WeaponVfxAttachments>> {
    if !loaded.attachments.is_empty() {
        Ok(Some(loaded))
    } else if loaded.diagnostics.is_empty() {
        Ok(None)
    } else {
        anyhow::bail!("{}", loaded.diagnostics.join("\n"))
    }
}

fn parse_weapon_vfx_bind_points(
    path: &str,
    bytes: &[u8],
    diagnostics: &mut Vec<String>,
) -> Vec<crate::assets::avfx::VfxBindPoint> {
    match crate::assets::mdl_metadata::mdl_element_ids_from_mdl_bytes(bytes) {
        Ok(ids) => ids
            .into_iter()
            .map(|id| crate::assets::avfx::VfxBindPoint {
                id: id.id,
                parent_bone: id.parent_bone,
                translate: id.translate,
                rotate: id.rotate,
            })
            .collect(),
        Err(error) => {
            diagnostics.push(format!(
                "failed to parse VFX bind points from {path}: {error:#}"
            ));
            Vec::new()
        }
    }
}

fn parse_weapon_vfx_skeleton(
    path: &str,
    bytes: Option<&[u8]>,
    diagnostics: &mut Vec<String>,
) -> Option<ModelSkeleton> {
    let Some(bytes) = bytes else {
        diagnostics.push(format!("VFX owner skeleton unavailable: {path}"));
        return None;
    };
    match load_skeleton_from_sklb_bytes(bytes) {
        Ok(skeleton) => Some(skeleton),
        Err(error) => {
            diagnostics.push(format!("failed to parse VFX skeleton {path}: {error}"));
            None
        }
    }
}
