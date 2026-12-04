//! Recommended public API for new hosts.
//!
//! This prelude is additive: the existing root and module re-exports remain
//! available for compatibility.

pub use crate::assets::resource::Resource;
pub use crate::assets::{AssetId, Assets};
pub use crate::render::{
    Camera, ModelRenderOptions, RenderFrame, Renderer, RendererOptions, RendererStats,
};
pub use crate::scene::{EntitySpec, InstanceId, Scene, SceneClock};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prelude_exposes_the_cpu_gpu_boundary() {
        let assets = Assets::default();
        assert_eq!(assets.model_count(), 0);
        let _ = Scene::new();
        let _ = RendererOptions::default();
        let _ = RenderFrame::default();
        let _: Option<&dyn Resource> = None;
    }
}
