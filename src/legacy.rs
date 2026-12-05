//! Deprecated compatibility exports for pre-`0.1.0-alpha.1` callers.
//!
//! Enabled by the default `legacy` feature during the `0.1.0-alpha` migration cycle and
//! scheduled for removal before `0.1.0` final. Compile with `--no-default-features` to verify
//! that your host has zero remaining legacy dependencies.
//!
//! New code should prefer [`crate::prelude`] or the explicit [`crate::assets`],
//! [`crate::scene`], [`crate::render`], and [`crate::diagnostics`] modules.

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::animation::AnimationError`")]
pub use crate::animation::AnimationError;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::animation::PapPose`")]
pub use crate::animation::PapPose;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::assets::{Resource, AsyncResource, ...}`")]
pub use crate::assets::storage::resource;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::paths::material_paths`")]
pub use crate::paths::material_paths;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::assets::{LoadedModel, ModelAsset}`")]
pub type WeaponModelData = crate::assets::LoadedModel;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::assets::{LoadedModel, ModelAsset}`")]
pub type EquipmentModelData = crate::assets::LoadedModel;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::assets::{LoadedModel, ModelAsset}`")]
pub type FurnitureModelData = crate::assets::LoadedModel;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::assets::{LoadedModel, ModelAsset}`")]
pub type CharaModelData = crate::assets::LoadedModel;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::assets::{LoadedModel, ModelAsset}`")]
pub type CharacterAssemblyData = crate::assets::LoadedModel;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::render::ModelRenderOptions`")]
pub type WeaponRenderOptions = crate::render::ModelRenderOptions;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::render::Renderer`")]
pub type WeaponRenderer = crate::render::model::ModelRenderer;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::render::Renderer`")]
pub use crate::render::model::ModelRenderer;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::render::low_level::ModelInstance`")]
pub use crate::render::model::ModelInstance;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::render::low_level::ModelRenderContext`")]
pub use crate::render::model::ModelRenderContext;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::render::ModelRenderOptions`")]
pub use crate::render::ModelRenderOptions;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::scene::Scene` and `icexiv_renderer::render::Renderer`")]
pub use crate::scene::EffectPlayer;

#[deprecated(since = "0.1.0-alpha.1", note = "use `icexiv_renderer::assets::Assets` and `icexiv_renderer::scene::Scene`")]
pub use crate::scene::EffectAssets;

#[cfg(test)]
#[allow(deprecated)]
mod tests {
    use super::*;

    #[test]
    fn historical_model_aliases_remain_the_same_type() {
        let _: Option<EquipmentModelData> = None::<WeaponModelData>;
        let _: Option<FurnitureModelData> = None::<WeaponModelData>;
        let _: Option<CharaModelData> = None::<WeaponModelData>;
        let _: Option<CharacterAssemblyData> = None::<WeaponModelData>;
        let _: Option<crate::assets::LoadedModel> = None::<WeaponModelData>;
    }

    #[test]
    fn historical_renderer_aliases_remain_the_same_type() {
        let _: Option<WeaponRenderer> = None::<ModelRenderer>;
        let _: Option<WeaponRenderOptions> = None::<ModelRenderOptions>;
    }

    #[test]
    fn legacy_entry_points_remain_public() {
        let _: Option<EffectPlayer> = None;
        let _: Option<EffectAssets> = None;
        let _: Option<ModelInstance> = None;
        let _: Option<ModelRenderContext> = None;
        let _: Option<PapPose> = None;
        let _: Option<AnimationError> = None;
    }
}
