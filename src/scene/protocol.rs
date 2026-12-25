//! Unified Native & Web declarative scene protocol (`SceneDocument`) and graph compiler.
//!
//! This module is the single source of truth for scene graph schema, validation,
//! variant resolution, topological ordering, and `wear` equipment merging.
//! TypeScript declarations in `web/scene-protocol.d.ts` are generated from these
//! definitions and checked by unit tests.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::error::SceneError;

pub const MAX_SCENE_ENTITIES: usize = 256;
pub const MAX_SCENE_ATTACHMENTS: usize = 255;

/// Column-major 4×4 transform matrix.
pub type Matrix4 = [f32; 16];

/// Camera orbit/pan state shared by Native and Web hosts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CameraState {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub zoom: f32,
    pub pan: [f32; 2],
}

impl Default for CameraState {
    fn default() -> Self {
        Self {
            yaw: 0.0,
            pitch: 0.0,
            roll: 0.0,
            zoom: 1.0,
            pan: [0.0, 0.0],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundMode {
    #[default]
    Studio,
    Solid,
    Transparent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneBackground {
    pub mode: BackgroundMode,
    pub color: String,
}

impl Default for SceneBackground {
    fn default() -> Self {
        Self {
            mode: BackgroundMode::Studio,
            color: "#252c31".to_owned(),
        }
    }
}

/// World-space local lights. Cone angles are half-angles in radians.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum LocalLightKind {
    Point,
    Spot {
        direction: [f32; 3],
        inner_cone: f32,
        outer_cone: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalLight {
    #[serde(flatten)]
    pub kind: LocalLightKind,
    pub position: [f32; 3],
    /// Linear RGB intensity.
    pub color: [f32; 3],
    pub radius: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow_slot: Option<u32>,
}

/// A bounded, validated list that serializes as an ordinary JSON array.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Vec<LocalLight>", into = "Vec<LocalLight>")]
pub struct LocalLights([Option<LocalLight>; 16]);

impl LocalLights {
    pub fn iter(&self) -> impl Iterator<Item = &LocalLight> {
        self.0.iter().flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.0[0].is_none()
    }
}

impl From<LocalLights> for Vec<LocalLight> {
    fn from(value: LocalLights) -> Self {
        value.iter().copied().collect()
    }
}

impl TryFrom<Vec<LocalLight>> for LocalLights {
    type Error = &'static str;
    fn try_from(values: Vec<LocalLight>) -> Result<Self, Self::Error> {
        let mut lights = Self::default();
        if values.len() > lights.0.len() {
            return Err("expected at most 16 local lights");
        }
        let mut used = [false; 4];
        for (out, light) in lights.0.iter_mut().zip(values) {
            if !light.position.iter().all(|v| v.is_finite())
                || !light.color.iter().all(|v| v.is_finite() && *v >= 0.)
                || !light.radius.is_finite()
                || light.radius <= 0.
            {
                return Err("expected finite position, non-negative RGB and positive radius");
            }
            if let LocalLightKind::Spot {
                direction,
                inner_cone,
                outer_cone,
            } = light.kind
                && (glam::Vec3::from(direction).try_normalize().is_none()
                    || !(0. <= inner_cone
                        && inner_cone < outer_cone
                        && outer_cone < std::f32::consts::FRAC_PI_2)
                    || inner_cone.cos() <= outer_cone.cos())
            {
                return Err(
                    "expected a nonzero spot direction and 0 <= innerCone < outerCone < pi/2",
                );
            }
            if let Some(slot) = light.shadow_slot {
                let Some(taken) = used.get_mut(slot as usize) else {
                    return Err("shadowSlot must be 0..3");
                };
                if *taken {
                    return Err("duplicate local light shadowSlot");
                }
                *taken = true;
            }
            *out = Some(light);
        }
        Ok(lights)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneLighting {
    #[serde(default, skip_serializing_if = "LocalLights::is_empty")]
    pub local_lights: LocalLights,
    pub yaw: f32,
    pub key: f32,
    pub ambient: f32,
}

impl Default for SceneLighting {
    fn default() -> Self {
        Self {
            local_lights: LocalLights::default(),
            yaw: 0.0,
            key: 1.0,
            ambient: 1.0,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SceneEnvironment {
    pub background: SceneBackground,
    pub lighting: SceneLighting,
    pub probe: super::EnvProbeSettings,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RecordSelector {
    Name(String),
    Index(usize),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandaloneAnimationSpec {
    pub pap: String,
    pub record: String,
}

/// One PAP clip reference for an actor (optionally retargeted from `pose_sklb`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActorClipSource {
    pub pap: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose_sklb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<RecordSelector>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshAnimationSpec {
    pub sklb: String,
    pub pap: String,
    pub record: RecordSelector,
}

/// Optional slot disambiguator for `EquipmentPieceSpec` when using FFXIV EXD
/// slot categories that map to multiple independent preview slots (e.g. `12`
/// for `"rir"` vs `"ril"`, or `3` for `"facewear"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EquipmentSlotVariant {
    Rir,
    Ril,
    Facewear,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EquipmentPieceSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<u32>,
    pub model_main: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_sub: Option<String>,
    pub equip_slot_category: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot_variant: Option<EquipmentSlotVariant>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stain_ids: Option<[u8; 2]>,
}

impl EquipmentPieceSpec {
    /// Resolve the canonical `equip_slot_category`, applying `slot_variant`
    /// disambiguation (`"rir"` -> 12, `"ril"` -> 24, `"facewear"` -> 100) while
    /// preserving raw `equip_slot_category` (e.g. `12` -> `rir`, `24` -> `ril`,
    /// `100` -> `facewear`) when `slot_variant` is absent.
    pub fn resolved_slot_category(&self) -> u32 {
        match self.slot_variant {
            Some(EquipmentSlotVariant::Rir) => crate::assets::model::EQUIP_SLOT_CATEGORY_RING_RIGHT,
            Some(EquipmentSlotVariant::Ril) => crate::assets::model::EQUIP_SLOT_CATEGORY_RING_LEFT,
            Some(EquipmentSlotVariant::Facewear) => {
                crate::assets::model::EQUIP_SLOT_CATEGORY_FACEWEAR
            }
            None => self.equip_slot_category,
        }
    }

    pub fn normalized(&self) -> Self {
        let mut out = self.clone();
        out.equip_slot_category = self.resolved_slot_category();
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ActorAppearanceSpec {
    Hair {
        feature: u8,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        highlight: Option<u8>,
    },
    FacePaint {
        feature: u8,
        color: u8,
        flip: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FurnitureKindSpec {
    Indoor,
    Outdoor,
}

fn resident_enabled() -> bool {
    true
}

/// Declarative recipe for one entity's visual asset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum EntityAssetSpec {
    Actor {
        customize: Vec<u8>,
        #[serde(default)]
        equipment: Vec<EquipmentPieceSpec>,
        sklb: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pap: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pose_sklb: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        record: Option<RecordSelector>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        appearance: Option<ActorAppearanceSpec>,
    },
    Weapon {
        model_main: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model_sub: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stain_ids: Option<[u8; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        item_id: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default = "resident_enabled")]
        resident: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        animation: Option<StandaloneAnimationSpec>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        hidden_attributes: Vec<String>,
    },
    Equipment {
        #[serde(flatten)]
        piece: EquipmentPieceSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        race_id: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    Chara {
        model_id: u16,
        base_id: u16,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        variant_id: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chara_kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        is_demihuman: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        animation: Option<StandaloneAnimationSpec>,
    },
    Furniture {
        model_key: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        furniture_kind: Option<FurnitureKindSpec>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    Chocobo {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head_id: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body_id: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feet_id: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        head_variant: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body_variant: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        feet_variant: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    Mesh {
        model: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        materials: Option<BTreeMap<String, String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        variant: Option<u16>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sklb: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        animation: Option<MeshAnimationSpec>,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MotionClockMode {
    #[default]
    Scene,
    Parent,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityMotionClip {
    pub pap: String,
    pub record: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sklb: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityMotionSpec {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<EntityMotionClip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<MotionClockMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_records: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback_record: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityVariantSpec {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub asset: EntityAssetSpec,
}

/// One node in a [`SceneDocument`], specifying either a fixed `asset` or
/// mutually exclusive `variants`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneEntityDoc {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optics: Option<crate::render::InstanceOptics>,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Matrix4>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<EntityMotionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset: Option<EntityAssetSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variants: Option<Vec<EntityVariantSpec>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachmentKind {
    #[default]
    Bone,
    Origin,
    Wear,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneAttachmentDoc {
    pub parent: String,
    pub child: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<AttachmentKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<Matrix4>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherit_bone_scale: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneSelection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variants: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity_actions: Option<BTreeMap<String, Option<String>>>,
}

/// Canonical declarative scene document shared by Native and Web SDK hosts.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SceneDocument {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub territory: Option<u32>,
    pub entities: Vec<SceneEntityDoc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<SceneAttachmentDoc>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial: Option<SceneSelection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<SceneEnvironment>,
}

/// Compiled runtime attachment link produced by [`compile_scene_document`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledLink {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    pub rigid_anchor: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Matrix4>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<bool>,
    pub parent_clock: bool,
}

/// One topologically ordered instance emitted by [`compile_scene_document`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledInstance {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optics: Option<crate::render::InstanceOptics>,
    pub id: String,
    pub asset: EntityAssetSpec,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion: Option<EntityMotionSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Matrix4>,
    pub link: CompiledLink,
}

/// Validated, topologically sorted scene graph ready for Native or Web instantiation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompiledSceneGraph {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<SceneEnvironment>,
    pub instances: Vec<CompiledInstance>,
    pub variants: BTreeMap<String, Vec<EntityVariantSpec>>,
    /// The resolved variant ID for each group, including its default.
    pub selected_variants: BTreeMap<String, String>,
    pub aliases: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub wear_slots: BTreeMap<String, u32>,
}

/// Validate a [`SceneDocument`], resolve active variants, topologically order
/// attachments, and fold `wear` equipment pieces into their target actors.
pub fn compile_scene_document(
    scene: &SceneDocument,
    selection: Option<&SceneSelection>,
) -> Result<CompiledSceneGraph, SceneError> {
    if scene.entities.is_empty() {
        return Err(SceneError::EmptyScene);
    }
    if scene.entities.len() > MAX_SCENE_ENTITIES || scene.attachments.len() > MAX_SCENE_ATTACHMENTS
    {
        return Err(SceneError::BudgetExceeded {
            entities: scene.entities.len(),
            attachments: scene.attachments.len(),
        });
    }

    let default_selection = SceneSelection::default();
    let selection = selection
        .or(scene.initial.as_ref())
        .unwrap_or(&default_selection);

    struct ResolvedNode {
        optics: Option<crate::render::InstanceOptics>,
        asset: EntityAssetSpec,
        motion: Option<EntityMotionSpec>,
        transform: Option<Matrix4>,
    }

    let mut order_keys: Vec<String> = Vec::with_capacity(scene.entities.len());
    let mut nodes: HashMap<String, ResolvedNode> = HashMap::with_capacity(scene.entities.len());
    let mut variants: BTreeMap<String, Vec<EntityVariantSpec>> = BTreeMap::new();

    let mut selected_variants = BTreeMap::new();
    for entity in &scene.entities {
        if entity.id.is_empty()
            || entity.id.starts_with("@timeline/")
            || nodes.contains_key(&entity.id)
        {
            return Err(SceneError::InvalidEntityId {
                id: entity.id.clone(),
            });
        }

        let resolved_asset = match (&entity.asset, &entity.variants) {
            (Some(asset), None) => asset.clone(),
            (None, Some(alts)) => {
                if alts.is_empty() {
                    return Err(SceneError::InvalidVariantGroup {
                        entity: entity.id.clone(),
                        reason: "variants must not be empty".to_owned(),
                    });
                }
                let mut seen_ids = HashSet::with_capacity(alts.len());
                for alt in alts {
                    if alt.id.is_empty() || !seen_ids.insert(alt.id.as_str()) {
                        return Err(SceneError::InvalidVariantGroup {
                            entity: entity.id.clone(),
                            reason: format!("invalid or duplicate variant id `{}`", alt.id),
                        });
                    }
                }
                variants.insert(entity.id.clone(), alts.clone());
                let selected_id = selection
                    .variants
                    .as_ref()
                    .and_then(|map| map.get(&entity.id))
                    .map(String::as_str)
                    .unwrap_or(alts[0].id.as_str());
                selected_variants.insert(entity.id.clone(), selected_id.to_owned());
                alts.iter()
                    .find(|v| v.id == selected_id)
                    .map(|v| v.asset.clone())
                    .ok_or_else(|| SceneError::InvalidVariantGroup {
                        entity: entity.id.clone(),
                        reason: format!("unknown selected variant `{selected_id}`"),
                    })?
            }
            _ => {
                return Err(SceneError::InvalidVariantGroup {
                    entity: entity.id.clone(),
                    reason: "entity must specify exactly one of `asset` or `variants`".to_owned(),
                });
            }
        };

        order_keys.push(entity.id.clone());
        nodes.insert(
            entity.id.clone(),
            ResolvedNode {
                optics: entity.optics,
                asset: resolved_asset,
                motion: entity.motion.clone(),
                transform: entity.transform,
            },
        );
    }

    if let Some(selected_variants) = &selection.variants {
        for id in selected_variants.keys() {
            if !variants.contains_key(id) {
                return Err(SceneError::UnknownVariantGroup { id: id.clone() });
            }
        }
    }

    let mut parents: HashMap<String, &SceneAttachmentDoc> =
        HashMap::with_capacity(scene.attachments.len());
    for edge in &scene.attachments {
        if !nodes.contains_key(&edge.parent) || !nodes.contains_key(&edge.child) {
            return Err(SceneError::InvalidAttachment {
                parent: edge.parent.clone(),
                child: edge.child.clone(),
                reason: "unknown attachment endpoint".to_owned(),
            });
        }
        if parents.contains_key(&edge.child) {
            return Err(SceneError::InvalidAttachment {
                parent: edge.parent.clone(),
                child: edge.child.clone(),
                reason: format!("multiple parents for {}", edge.child),
            });
        }
        let kind = edge.kind.unwrap_or(AttachmentKind::Bone);
        match kind {
            AttachmentKind::Wear => {
                if edge.anchor.is_some() || edge.offset.is_some() {
                    return Err(SceneError::InvalidAttachment {
                        parent: edge.parent.clone(),
                        child: edge.child.clone(),
                        reason: "wear attachment uses a skinned slot, not an anchor or offset"
                            .to_owned(),
                    });
                }
            }
            AttachmentKind::Origin => {
                if edge.anchor.is_some() {
                    return Err(SceneError::InvalidAttachment {
                        parent: edge.parent.clone(),
                        child: edge.child.clone(),
                        reason: "origin attachment must not specify an anchor".to_owned(),
                    });
                }
            }
            AttachmentKind::Bone => {
                if edge.anchor.as_deref().is_none_or(str::is_empty) {
                    return Err(SceneError::InvalidAttachment {
                        parent: edge.parent.clone(),
                        child: edge.child.clone(),
                        reason: "bone attachment requires a non-empty anchor".to_owned(),
                    });
                }
            }
        }
        if let Some(offset) = edge.offset
            && !offset.iter().all(|v| v.is_finite())
        {
            return Err(SceneError::InvalidAttachment {
                parent: edge.parent.clone(),
                child: edge.child.clone(),
                reason: "non-finite attachment offset".to_owned(),
            });
        }
        parents.insert(edge.child.clone(), edge);
    }

    // Topological sort with cycle detection.
    let mut ordered_ids: Vec<String> = Vec::with_capacity(order_keys.len());
    let mut done: HashSet<String> = HashSet::with_capacity(order_keys.len());
    let mut visiting: HashSet<String> = HashSet::new();

    fn visit<'a>(
        id: &'a str,
        parents: &HashMap<String, &'a SceneAttachmentDoc>,
        done: &mut HashSet<String>,
        visiting: &mut HashSet<String>,
        ordered_ids: &mut Vec<String>,
    ) -> Result<(), SceneError> {
        if done.contains(id) {
            return Ok(());
        }
        if !visiting.insert(id.to_owned()) {
            return Err(SceneError::AttachmentCycle { id: id.to_owned() });
        }
        if let Some(edge) = parents.get(id) {
            visit(&edge.parent, parents, done, visiting, ordered_ids)?;
        }
        visiting.remove(id);
        done.insert(id.to_owned());
        ordered_ids.push(id.to_owned());
        Ok(())
    }

    for id in &order_keys {
        visit(id, &parents, &mut done, &mut visiting, &mut ordered_ids)?;
    }

    let mut wear_slots: HashMap<String, BTreeMap<u32, EquipmentPieceSpec>> = HashMap::new();
    let mut aliases: BTreeMap<String, String> = BTreeMap::new();
    let mut wear_alias_slots: BTreeMap<String, u32> = BTreeMap::new();
    let mut instances: Vec<CompiledInstance> = Vec::with_capacity(ordered_ids.len());

    for id in &ordered_ids {
        let node = &nodes[id];
        let edge = parents.get(id).copied();

        if let Some(transform) = node.transform
            && (edge.is_some() || !transform.iter().all(|v| v.is_finite()))
        {
            return Err(SceneError::InvalidTransform);
        }
        if let Some(motion) = &node.motion {
            let time = motion.time.unwrap_or(0.0);
            if !time.is_finite() || time < 0.0 {
                return Err(SceneError::InvalidMotion {
                    entity: id.clone(),
                    reason: "motion time must be finite and non-negative".to_owned(),
                });
            }
            if motion.clock == Some(MotionClockMode::Parent) && edge.is_none() {
                return Err(SceneError::InvalidMotion {
                    entity: id.clone(),
                    reason: "parent motion clock requires an attachment".to_owned(),
                });
            }
        }

        if let Some(edge) = edge
            && edge.kind == Some(AttachmentKind::Wear)
        {
            let piece = match &node.asset {
                EntityAssetSpec::Equipment { piece, .. } => Some(piece.clone()),
                _ => None,
            };
            let parent_is_actor = matches!(
                nodes.get(&edge.parent).map(|n| &n.asset),
                Some(EntityAssetSpec::Actor { .. })
            );
            let Some(piece) = piece else {
                return Err(SceneError::InvalidAttachment {
                    parent: edge.parent.clone(),
                    child: id.clone(),
                    reason: "wear attachment requires an equipment asset".to_owned(),
                });
            };
            if !parent_is_actor || node.motion.is_some() {
                return Err(SceneError::InvalidAttachment {
                    parent: edge.parent.clone(),
                    child: id.clone(),
                    reason: "wear attachment requires an actor parent and no independent motion"
                        .to_owned(),
                });
            }
            let piece = piece.normalized();
            let slots = wear_slots.entry(edge.parent.clone()).or_default();
            if slots.contains_key(&piece.equip_slot_category) {
                return Err(SceneError::OccupiedEquipmentSlot {
                    actor: edge.parent.clone(),
                    entity: id.clone(),
                    slot: piece.equip_slot_category,
                });
            }
            wear_alias_slots.insert(id.clone(), piece.equip_slot_category);
            slots.insert(piece.equip_slot_category, piece);
            aliases.insert(id.clone(), edge.parent.clone());
            continue;
        }

        let resolved_parent = edge.map(|edge| {
            if let Some(parent_edge) = parents.get(&edge.parent)
                && parent_edge.kind == Some(AttachmentKind::Wear)
            {
                parent_edge.parent.clone()
            } else {
                edge.parent.clone()
            }
        });

        let local = edge.and_then(|e| e.offset).or(node.transform);
        let link = CompiledLink {
            id: id.clone(),
            parent: resolved_parent,
            anchor: edge.and_then(|e| e.anchor.clone()),
            rigid_anchor: edge.and_then(|e| e.inherit_bone_scale) == Some(false),
            transform: local,
            time: node.motion.as_ref().and_then(|m| m.time),
            paused: node.motion.as_ref().and_then(|m| m.paused),
            parent_clock: node.motion.as_ref().and_then(|m| m.clock)
                == Some(MotionClockMode::Parent),
        };
        instances.push(CompiledInstance {
            optics: node.optics,
            id: id.clone(),
            asset: node.asset.clone(),
            motion: node.motion.clone(),
            transform: node.transform,
            link,
        });
    }

    for inst in &mut instances {
        match &mut inst.asset {
            EntityAssetSpec::Actor { equipment, .. } => {
                for piece in equipment.iter_mut() {
                    piece.equip_slot_category = piece.resolved_slot_category();
                }
                if let Some(slots) = wear_slots.remove(&inst.id) {
                    equipment.retain(|piece| !slots.contains_key(&piece.equip_slot_category));
                    equipment.extend(slots.into_values());
                }
            }
            EntityAssetSpec::Equipment { piece, .. } => {
                piece.equip_slot_category = piece.resolved_slot_category();
            }
            _ => {}
        }
    }

    Ok(CompiledSceneGraph {
        environment: scene.environment.clone(),
        instances,
        variants,
        selected_variants,
        aliases,
        wear_slots: wear_alias_slots,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mesh_entity(id: &str) -> SceneEntityDoc {
        SceneEntityDoc {
            optics: None,
            id: id.to_owned(),
            transform: None,
            motion: None,
            asset: Some(EntityAssetSpec::Mesh {
                model: format!("chara/{id}.mdl"),
                materials: None,
                variant: None,
                sklb: None,
                animation: None,
            }),
            variants: None,
        }
    }

    #[test]
    fn compiles_topological_order_and_rejects_cycles() {
        let doc = SceneDocument {
            entities: vec![mesh_entity("sword"), mesh_entity("actor")],
            attachments: vec![SceneAttachmentDoc {
                parent: "actor".into(),
                child: "sword".into(),
                kind: Some(AttachmentKind::Bone),
                anchor: Some("n_buki_r".into()),
                offset: None,
                inherit_bone_scale: Some(false),
            }],
            ..Default::default()
        };
        let compiled = compile_scene_document(&doc, None).unwrap();
        assert_eq!(compiled.instances[0].id, "actor");
        assert_eq!(compiled.instances[1].id, "sword");
        assert!(compiled.instances[1].link.rigid_anchor);

        let cyclic = SceneDocument {
            entities: vec![mesh_entity("a"), mesh_entity("b")],
            attachments: vec![
                SceneAttachmentDoc {
                    parent: "a".into(),
                    child: "b".into(),
                    kind: Some(AttachmentKind::Origin),
                    anchor: None,
                    offset: None,
                    inherit_bone_scale: None,
                },
                SceneAttachmentDoc {
                    parent: "b".into(),
                    child: "a".into(),
                    kind: Some(AttachmentKind::Origin),
                    anchor: None,
                    offset: None,
                    inherit_bone_scale: None,
                },
            ],
            ..Default::default()
        };
        assert!(matches!(
            compile_scene_document(&cyclic, None),
            Err(SceneError::AttachmentCycle { .. })
        ));
    }

    #[test]
    fn merges_wear_equipment_into_actor_and_remaps_children() {
        let doc = SceneDocument {
            entities: vec![
                SceneEntityDoc {
                    optics: None,
                    id: "actor".into(),
                    transform: None,
                    motion: None,
                    asset: Some(EntityAssetSpec::Actor {
                        customize: vec![0; 26],
                        equipment: vec![],
                        sklb: "chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb".into(),
                        pap: None,
                        pose_sklb: None,
                        record: None,
                        appearance: None,
                    }),
                    variants: None,
                },
                SceneEntityDoc {
                    optics: None,
                    id: "chest".into(),
                    transform: None,
                    motion: None,
                    asset: Some(EntityAssetSpec::Equipment {
                        piece: EquipmentPieceSpec {
                            item_id: Some(1),
                            model_main: "100".into(),
                            model_sub: None,
                            equip_slot_category: 4,
                            slot_variant: None,
                            stain_ids: None,
                        },
                        model: None,
                        race_id: None,
                    }),
                    variants: None,
                },
                mesh_entity("badge"),
            ],
            attachments: vec![
                SceneAttachmentDoc {
                    parent: "actor".into(),
                    child: "chest".into(),
                    kind: Some(AttachmentKind::Wear),
                    anchor: None,
                    offset: None,
                    inherit_bone_scale: None,
                },
                SceneAttachmentDoc {
                    parent: "chest".into(),
                    child: "badge".into(),
                    kind: Some(AttachmentKind::Bone),
                    anchor: Some("j_sebo_c".into()),
                    offset: None,
                    inherit_bone_scale: None,
                },
            ],
            ..Default::default()
        };
        let compiled = compile_scene_document(&doc, None).unwrap();
        assert_eq!(compiled.instances.len(), 2);
        assert_eq!(compiled.aliases.get("chest").map(String::as_str), Some("actor"));
        assert_eq!(compiled.instances[1].link.parent.as_deref(), Some("actor"));
        match &compiled.instances[0].asset {
            EntityAssetSpec::Actor { equipment, .. } => {
                assert_eq!(equipment.len(), 1);
                assert_eq!(equipment[0].equip_slot_category, 4);
            }
            other => panic!("expected actor, got {other:?}"),
        }
    }

    #[test]
    fn wear_attachments_allow_simultaneous_head_facewear_and_dual_rings() {
        let eq = |id: &str, slot: u32, variant: Option<EquipmentSlotVariant>, model: &str| {
            SceneEntityDoc {
                optics: None,
                id: id.into(),
                transform: None,
                motion: None,
                asset: Some(EntityAssetSpec::Equipment {
                    piece: EquipmentPieceSpec {
                        item_id: Some(slot),
                        model_main: model.into(),
                        model_sub: None,
                        equip_slot_category: slot,
                        slot_variant: variant,
                        stain_ids: None,
                    },
                    model: None,
                    race_id: None,
                }),
                variants: None,
            }
        };
        let wear = |child: &str| SceneAttachmentDoc {
            parent: "actor".into(),
            child: child.into(),
            kind: Some(AttachmentKind::Wear),
            anchor: None,
            offset: None,
            inherit_bone_scale: None,
        };
        let doc = SceneDocument {
            entities: vec![
                SceneEntityDoc {
                    optics: None,
                    id: "actor".into(),
                    transform: None,
                    motion: None,
                    asset: Some(EntityAssetSpec::Actor {
                        customize: vec![0; 26],
                        equipment: vec![],
                        sklb: "chara/human/c0101/skeleton/base/b0001/skl_c0101b0001.sklb".into(),
                        pap: None,
                        pose_sklb: None,
                        record: None,
                        appearance: None,
                    }),
                    variants: None,
                },
                eq("helmet", 3, None, "100"),
                eq("facewear", 3, Some(EquipmentSlotVariant::Facewear), "6014"),
                eq("ring_r", 12, Some(EquipmentSlotVariant::Rir), "55"),
                eq("ring_l", 12, Some(EquipmentSlotVariant::Ril), "98"),
            ],
            attachments: vec![
                wear("helmet"),
                wear("facewear"),
                wear("ring_r"),
                wear("ring_l"),
            ],
            ..Default::default()
        };
        let compiled = compile_scene_document(&doc, None).unwrap();
        assert_eq!(compiled.instances.len(), 1);
        assert_eq!(compiled.wear_slots.get("helmet"), Some(&3));
        assert_eq!(compiled.wear_slots.get("facewear"), Some(&100));
        assert_eq!(compiled.wear_slots.get("ring_r"), Some(&12));
        assert_eq!(compiled.wear_slots.get("ring_l"), Some(&24));
        match &compiled.instances[0].asset {
            EntityAssetSpec::Actor { equipment, .. } => {
                let mut slots: Vec<u32> = equipment.iter().map(|p| p.equip_slot_category).collect();
                slots.sort_unstable();
                assert_eq!(slots, vec![3, 12, 24, 100]);
            }
            other => panic!("expected actor, got {other:?}"),
        }
    }
}
