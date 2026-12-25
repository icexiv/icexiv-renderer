//! CPU scene runtime, declarative Native/Web scene protocol, and animation/effect scheduling.
pub mod actor;
pub mod bundle;
pub mod clock;
pub mod cutscene;
mod damage_circle;
mod diagnostics;
pub mod eid;
pub mod error;
pub mod item_vfx;
mod particles;
mod physics;
mod pose;
pub mod prop;
pub mod protocol;
pub mod protocol_ts;
pub mod runtime;
pub mod standalone;
mod territory;
mod visor;
pub mod timeline;
pub mod world_environment;
#[cfg(target_arch = "wasm32")]
mod web;
#[cfg(all(not(target_arch = "wasm32"), feature = "assembly-audit"))]
pub mod assembly_audit;

pub use bundle::{ActionPoseMode, EntityBundle, EntityPiece};
pub use clock::SceneClock;
pub use error::SceneError;
pub use protocol::{
    ActorAppearanceSpec, AttachmentKind, BackgroundMode, CameraState, CompiledInstance,
    CompiledLink, CompiledSceneGraph, EntityAssetSpec, EntityMotionClip, EntityMotionSpec,
    EntityVariantSpec, EquipmentPieceSpec, EquipmentSlotVariant, FurnitureKindSpec, LocalLight, LocalLightKind, LocalLights, Matrix4, MeshAnimationSpec,
    MotionClockMode, RecordSelector, SceneAttachmentDoc, SceneBackground, SceneDocument,
    SceneEntityDoc, SceneEnvironment, SceneLighting, SceneSelection, StandaloneAnimationSpec,
    compile_scene_document,
};
pub use visor::VisorState;
pub use world_environment::{EnvProbeMode, EnvProbeSettings};
pub use runtime::{
    AnimationBinding, AnimationState, Entity, EntitySpec, InstanceId, Scene, SceneId,
};

// The asset parser describes its upstream draw backend, not this scene fork.
fn scene_note(note: &str) -> String {
    note.replace("bATM=1 tone-map application is parsed but the VFX forward target has no per-particle tone-map stage",
        "bATM=1 requests scene exposure for forward particles and projected decals; setParticleTone supplies the exposure inputs")
}

#[cfg(test)]
pub(crate) fn empty_model_data() -> crate::assets::LoadedModel {
    crate::assets::LoadedModel {
        item_id: 0,
        item_name: String::new(),
        model_main: crate::assets::PackedModelId::from_raw(0),
        model_sub: None,
        stain_ids: [0; 2],
        load_diagnostics: Vec::new(),
        loaded_paths: Vec::new(),
        bounds: crate::assets::ModelBounds {
            min: [0.; 3],
            max: [0.; 3],
            center: [0.; 3],
            radius: 1.,
        },
        materials: Vec::new(),
        textures: Vec::new(),
        meshes: Vec::new(),
    }
}
