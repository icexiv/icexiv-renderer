//! Bone-attached 3D props (e.g. C198 emote items: teacups, brooms, books, food).
use super::pose;
use anyhow::Result;
use crate::assets::{LoadedModel, ModelSkeleton, WeaponVfxAttachments};
use crate::render::PreparedModelOptions;

pub(super) fn load_weapon_geometry(
    source: &mut impl crate::assets::Resource,
    main: u64,
) -> Result<(crate::assets::LoadedModel, PreparedModelOptions)> {
    let model = crate::assets::load_weapon_model_from_resource_request(source,
        &crate::assets::WeaponModelLoadRequest {
            item_id: 0, item_name: String::new(), model_main: main, model_sub: 0, stain_ids: [0; 2],
        })?;
    let options = super::standalone::weapon_attribute_options(
        source, &model, PreparedModelOptions::default().with_component_preview_layout(false),
    )?;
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
    pub fn load<R: crate::assets::resource::Resource>(source: &mut R, main: u64, resident: bool) -> Result<Self> {
        let (model, options) = load_weapon_geometry(source, main)?;
        let sk_path = crate::assets::weapon_skeleton_path(model.model_main.model_id);
        let skeleton = match source.read(&sk_path) {
            Ok(bytes) => Some(crate::assets::load_skeleton_from_sklb_bytes(&bytes)?),
            Err(crate::assets::resource::Error::FileNotFound { .. }) => None,
            Err(e) => return Err(e.into()),
        };
        let mut mounts = if resident {
            crate::assets::load_weapon_vfx_attachments_from_resource(source, &model)?.unwrap_or_default()
        } else { WeaponVfxAttachments::default() };
        mounts.model_skin_targets = crate::assets::loaded_weapon_aura_targets(&model)?;
        super::item_vfx::refine_attachments(&mut mounts);
        let mut points = Vec::new();
        let mut bounds = skeleton.as_ref().map(|_| super::damage_circle::DamageCircleRig::default());
        for path in model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
            let bytes = source.read(path)?;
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
