//! Recommended public API for `0.1.x` hosts.
//!
//! Covers the complete CPU/GPU boundary (`Assets`, `Scene`, `Renderer`),
//! unified resource traits, declarative scene protocol, and typed diagnostics.

pub use crate::assets::{
    AssetError, AssetId, AssetRequest, AssetResponse, Assets, AsyncResource, LoadedModel,
    MemoryResource, ModelAsset, ModelSkeleton, Platform, Resource, ResourceError, SkeletonPose,
    SyncResource,
};
#[cfg(not(target_arch = "wasm32"))]
pub use crate::assets::SqPackResource;
pub use crate::diagnostics::{DiagnosticCode, DiagnosticDomain, DiagnosticEvent, Severity};
pub use crate::render::{
    Camera, ColorLut, ColorVisionFilter, DepthOfField, DeviceCapabilities, FrameResourceLedger,
    FurBlurMode, InstanceOptics, ModelDebugMode, ModelRenderOptions, OutputColorMode, ProbeMode,
    QualityTier, RenderCapabilities, RenderError, RenderFrame, RenderSetting, RenderSettingOption,
    RenderSettingType, RenderSettingValue, Renderer, RendererOptions, RendererStats, StarBlurMode,
    default_render_capabilities,
};
pub use crate::scene::{
    ActionPoseMode, AnimationBinding, AnimationState, AttachmentKind, CompiledSceneGraph, Entity,
    EntityAssetSpec, EntityBundle, EntityPiece, EntitySpec, InstanceId, Scene, SceneAttachmentDoc,
    EnvProbeMode, EnvProbeSettings, SceneClock, SceneDocument, SceneEntityDoc, SceneEnvironment, SceneError, SceneId,
    SceneSelection, VisorState, compile_scene_document,
};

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
        let _ = default_render_capabilities();
        let _: Option<&dyn Resource> = None;
    }
}
