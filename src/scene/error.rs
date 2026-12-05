//! Typed scene errors shared by declarative scene compilation and runtime evaluation.

use crate::assets::AssetError;

/// Typed error returned by [`Scene`](crate::scene::Scene) and
/// [`compile_scene_document`](crate::scene::compile_scene_document).
#[derive(Debug, thiserror::Error)]
pub enum SceneError {
    #[error("invalid scene actor: {reason}")]
    Actor { reason: String },
    #[error("invalid VFX camera: {reason}")]
    InvalidCamera { reason: String },
    #[error("resident VFX on entity {entity}: {reason}")]
    Resident { entity: String, reason: String },
    #[error("invalid entity transform")]
    InvalidTransform,
    #[error("invalid scene delta: must be finite")]
    InvalidDelta,
    #[error("animated entity requires a skeleton asset")]
    MissingSkeletonForAnimation,
    #[error("parent entity must precede child")]
    InvalidParentOrder,
    #[error("unknown entity: {id}")]
    UnknownEntity { id: String },
    #[error("duplicate or invalid entity id: {id}")]
    InvalidEntityId { id: String },
    #[error("scene has no entities")]
    EmptyScene,
    #[error("scene graph exceeds budget ({entities} entities, {attachments} attachments)")]
    BudgetExceeded { entities: usize, attachments: usize },
    #[error("invalid variant group on entity {entity}: {reason}")]
    InvalidVariantGroup { entity: String, reason: String },
    #[error("unknown variant group: {id}")]
    UnknownVariantGroup { id: String },
    #[error("part selection requires a single variant group")]
    AmbiguousPartSelection,
    #[error("invalid attachment ({parent} -> {child}): {reason}")]
    InvalidAttachment {
        parent: String,
        child: String,
        reason: String,
    },
    #[error("attachment cycle detected at entity {id}")]
    AttachmentCycle { id: String },
    #[error("invalid motion on entity {entity}: {reason}")]
    InvalidMotion { entity: String, reason: String },
    #[error("equipment slot {slot} already occupied on actor {actor} (conflict with {entity})")]
    OccupiedEquipmentSlot {
        actor: String,
        entity: String,
        slot: u32,
    },
    #[error("missing anchor bone `{bone}` on entity {entity}")]
    MissingAnchorBone { entity: String, bone: String },
    #[error("action on entity {entity}: {reason}")]
    Action { entity: u64, reason: String },
    #[error("invalid collision geometry")]
    InvalidCollision,
    #[error("invalid animation record {record}: {reason}")]
    InvalidAnimation { record: usize, reason: String },
    #[error(transparent)]
    Asset(#[from] AssetError),
}
