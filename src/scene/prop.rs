//! Bone-attached 3D props (e.g. C198 emote items: teacups, brooms, books, food).
use super::pose;
use crate::assets::{LoadedModel, ModelSkeleton, WeaponVfxAttachments};
use crate::render::PreparedModelOptions;
use anyhow::{Context, Result};

async fn load_weapon_geometry(
    source: &impl crate::assets::AsyncResource,
    main: u64,
) -> Result<(crate::assets::LoadedModel, PreparedModelOptions)> {
    let model = crate::assets::load_weapon_model_from_async_resource(
        source,
        &crate::assets::WeaponModelLoadRequest {
            item_id: 0,
            item_name: String::new(),
            model_main: main,
            model_sub: 0,
            stain_ids: [0; 2],
        },
    )
    .await?;
    let options = super::standalone::weapon_attribute_options(
        source,
        &model,
        PreparedModelOptions::default().with_component_preview_layout(false),
    )
    .await?;
    Ok((model, options))
}

pub struct PropAssets {
    pub model: LoadedModel,
    pub options: PreparedModelOptions,
    pub skeleton: Option<ModelSkeleton>,
    pub mounts: WeaponVfxAttachments,
    pub(super) points: Vec<crate::assets::avfx::VfxBindPoint>,
    pub(super) bounds: Option<super::damage_circle::DamageCircleRig>,
}

impl PropAssets {
    pub fn load<R: crate::assets::resource::Resource>(
        source: &mut R,
        main: u64,
        resident: bool,
    ) -> Result<Self> {
        crate::assets::resource::block_on_ready(Self::load_async(
            &crate::assets::SyncResource::new(source),
            main,
            resident,
        ))
    }

    pub async fn load_async<R: crate::assets::AsyncResource>(
        source: &R,
        main: u64,
        resident: bool,
    ) -> Result<Self> {
        let (model, options) = load_weapon_geometry(source, main).await?;
        let sk_path = crate::assets::weapon_skeleton_path(model.model_main.model_id);
        let skeleton = match source.read(&sk_path).await {
            Ok(bytes) => Some(crate::assets::load_skeleton_from_sklb_bytes(&bytes).with_context(|| sk_path.clone())?),
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => None,
            Err(e) => return Err(e.into()),
        };
        let mut mounts = if resident {
            crate::assets::load_weapon_vfx_attachments_from_async_resource(source, &model)
                .await?
                .unwrap_or_default()
        } else {
            WeaponVfxAttachments::default()
        };
        mounts.model_skin_targets = crate::assets::loaded_weapon_aura_targets(&model)?;
        super::item_vfx::refine_attachments(&mut mounts);
        let mut points = Vec::new();
        let mut bounds = skeleton
            .as_ref()
            .map(|_| super::damage_circle::DamageCircleRig::default());
        for path in model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
            let bytes = source.read(path).await?;
            points.extend(pose::mdl_points(&bytes)?);
            if let (Some(rig), Some(bounds)) = (&skeleton, &mut bounds) {
                bounds.append(&bytes, |name| rig.bone_index(name))?;
            }
        }
        Ok(Self {
            model,
            options,
            skeleton,
            mounts,
            points,
            bounds,
        })
    }
}
