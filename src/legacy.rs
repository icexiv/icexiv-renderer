//! Compatibility exports for the pre-`Scene` / `Renderer` API.
//!
//! These names remain available at their original paths as well. New code
//! should prefer [`crate::prelude`] or the explicit `assets`, `scene`, and
//! `render` modules.

pub use crate::animation::{AnimationError, PapPose};
pub use crate::assets::resource;
pub use crate::assets::{
    CharaModelData, CharacterAssemblyData, EquipmentModelData, FurnitureModelData, WeaponModelData,
};
pub use crate::render::{
    ModelInstance, ModelRenderContext, ModelRenderOptions, ModelRenderer, WeaponRenderOptions,
    WeaponRenderer,
};
pub use crate::scene::EffectPlayer;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn historical_model_aliases_remain_the_same_type() {
        let _: Option<EquipmentModelData> = None::<WeaponModelData>;
        let _: Option<FurnitureModelData> = None::<WeaponModelData>;
        let _: Option<CharaModelData> = None::<WeaponModelData>;
        let _: Option<CharacterAssemblyData> = None::<WeaponModelData>;
    }

    #[test]
    fn historical_renderer_aliases_remain_the_same_type() {
        let _: Option<WeaponRenderer> = None::<ModelRenderer>;
        let _: Option<WeaponRenderOptions> = None::<ModelRenderOptions>;
    }

    #[test]
    fn legacy_entry_points_remain_public() {
        let _: Option<EffectPlayer> = None;
        let _: Option<ModelInstance> = None;
        let _: Option<ModelRenderContext> = None;
        let _: Option<PapPose> = None;
        let _: Option<AnimationError> = None;
    }
}
