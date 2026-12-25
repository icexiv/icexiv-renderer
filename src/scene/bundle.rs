//! Unified, species-agnostic CPU entity asset package (`EntityBundle`).
//!
//! All FFXIV asset loaders (dressed actors, weapons/props, equipment, monsters,
//! furniture, chocobos, raw meshes) converge to [`EntityBundle`], which is
//! installed into a [`Scene`](super::Scene) through [`Scene::spawn`](super::Scene::spawn)
//! or [`Scene::replace`](super::Scene::replace).

use anyhow::{Context, Result};

use crate::assets::{
    AsyncResource, LoadedModel, ModelSkeleton, Resource, ModelVfxAttachments,
    avfx::VfxBindPoint, furniture::collision::CollisionMesh,
};
use crate::render::PreparedModelOptions;

use super::actor::{ActorAssets, ActorPiece, ActorRequest, partial::PartialRig};
use super::damage_circle::DamageCircleRig;
use super::prop::PropAssets;
use super::protocol::{ActorAppearanceSpec, EntityAssetSpec, FurnitureKindSpec, RecordSelector};
use super::standalone::{StandaloneAnimation, StandaloneMotion, StandaloneSpec, prepare_object};

/// How a C010 action pose callback drives an entity.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ActionPoseMode {
    /// Sampler returns 16 column-major floats (4×4 placement matrix, e.g. held weapon in isolation).
    #[default]
    RootTransform,
    /// Sampler returns `bones * 10` floats (parent-local T3/Q4/S3 per bone).
    SkeletonLocals,
}

/// Secondary geometry piece attached directly under an entity root (e.g. chocobo barding).
pub struct EntityPiece {
    pub model: LoadedModel,
    pub options: PreparedModelOptions,
    pub skeleton: Option<ModelSkeleton>,
}

/// Assembled CPU entity content ready for [`Scene::spawn`](super::Scene::spawn) or
/// [`Scene::replace`](super::Scene::replace).
///
/// `Scene` never performs I/O and does not branch on FFXIV asset species: loaders
/// assemble game files into an `EntityBundle`, and `Scene` installs its components
/// uniformly.
pub struct EntityBundle {
    pub(super) visor: Option<crate::assets::formats::gmp::Gimmick>,
    pub race_id: Option<u8>,
    pub model: LoadedModel,
    pub options: PreparedModelOptions,
    pub skeleton: Option<ModelSkeleton>,
    pub sub_pieces: Vec<EntityPiece>,
    pub(super) default_motion: Option<StandaloneMotion>,
    pub(super) physics: super::physics::Physics,
    pub(super) partials: Vec<PartialRig>,
    pub mounts: ModelVfxAttachments,
    pub(super) bind_points: Vec<VfxBindPoint>,
    pub(super) damage_bounds: Option<DamageCircleRig>,
    pub(super) collision: Option<CollisionMesh>,
    pub center_on_target_ring: bool,
    pub action_pose_mode: ActionPoseMode,
    pub(super) hidden_attributes: std::collections::BTreeSet<String>,
    pub equipment_material_ranges: Vec<crate::assets::EquipmentMaterialRange>,
    pub(crate) texture_ids: Option<Vec<crate::assets::AssetId>>,
}

impl From<ActorAssets> for EntityBundle {
    fn from(data: ActorAssets) -> Self {
        Self {
            model: data.model,
            options: data.options.with_component_preview_layout(false),
            skeleton: Some(data.skeleton),
            sub_pieces: Vec::new(),
            default_motion: None,
            physics: data.physics,
            partials: data.partials,
            mounts: data.vfx_mounts,
            bind_points: data.bind_points,
            damage_bounds: Some(data.damage_bounds),
            collision: None,
            center_on_target_ring: true,
            visor: data.visor,
            race_id: data.race_id,
            action_pose_mode: ActionPoseMode::SkeletonLocals,
            hidden_attributes: Default::default(),
            equipment_material_ranges: data.equipment_material_ranges,
            texture_ids: data.texture_ids,
        }
    }
}

impl From<PropAssets> for EntityBundle {
    fn from(data: PropAssets) -> Self {
        Self {
            model: data.model,
            options: data.options.with_component_preview_layout(false),
            skeleton: data.skeleton,
            sub_pieces: Vec::new(),
            default_motion: None,
            physics: Default::default(),
            partials: Vec::new(),
            mounts: data.mounts,
            bind_points: data.points,
            damage_bounds: data.bounds,
            collision: None,
            center_on_target_ring: false,
            visor: None,
            race_id: None,
            action_pose_mode: ActionPoseMode::RootTransform,
            hidden_attributes: Default::default(),
            equipment_material_ranges: Vec::new(),
            texture_ids: None,
        }
    }
}

impl EntityBundle {
    pub(crate) fn dressed_actor_request(
        customize: &[u8],
        equipment: &[crate::scene::protocol::EquipmentPieceSpec],
        appearance: Option<&ActorAppearanceSpec>,
    ) -> Result<crate::assets::DressedCharacterLoadRequest> {
        let mut customize: [u8; 26] = customize
            .to_vec()
            .try_into()
            .map_err(|_| anyhow::anyhow!("expected 26 ActorCustomize bytes"))?;
        match appearance {
            Some(ActorAppearanceSpec::Hair {
                feature,
                color,
                highlight,
            }) => {
                customize[6] = *feature;
                if let Some(color) = color {
                    customize[10] = *color;
                }
                customize[7] = if highlight.is_some() { 0x80 } else { 0 };
                customize[11] = highlight.unwrap_or(0);
            }
            Some(ActorAppearanceSpec::FacePaint {
                feature,
                color,
                flip,
            }) => {
                customize[24] = (feature & 0x7f) | if *flip { 0x80 } else { 0 };
                customize[25] = *color;
            }
            None => {}
        }
        let equipment = equipment
            .iter()
            .map(|p| ActorPiece {
                model_main: p.model_main.clone(),
                model_sub: p.model_sub.clone(),
                item_id: p.item_id.unwrap_or(0),
                equip_slot_category: p.resolved_slot_category(),
                slot_variant: p.slot_variant,
                stain_ids: p.stain_ids.unwrap_or_default(),
            })
            .collect();
        ActorRequest {
            customize,
            equipment,
        }
        .dressed()
    }

    /// Load any declarative [`EntityAssetSpec`] from a synchronous [`Resource`].
    pub fn load<R: Resource>(
        source: &mut R,
        asset: &EntityAssetSpec,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<Self> {
        crate::assets::resource::block_on_ready(Self::load_async(
            &crate::assets::SyncResource::new(source),
            asset,
            animation,
        ))
    }

    /// Load any declarative [`EntityAssetSpec`] from an [`AsyncResource`].
    pub async fn load_async<R: AsyncResource>(
        source: &R,
        asset: &EntityAssetSpec,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<Self> {
        match asset {
            EntityAssetSpec::Actor {
                customize,
                equipment,
                appearance,
                ..
            } => {
                let request =
                    Self::dressed_actor_request(customize, equipment, appearance.as_ref())?;
                let actor = ActorAssets::load_async(source, &request).await?;
                Ok(actor.into())
            }
            EntityAssetSpec::Weapon {
                model_main,
                model_sub,
                stain_ids,
                item_id,
                resident,
                animation: asset_anim,
                hidden_attributes,
                ..
            } => {
                let spec = StandaloneSpec::Weapon {
                    model_main: model_main.clone(),
                    model_sub: model_sub.clone(),
                    stain_ids: stain_ids.unwrap_or_default(),
                    item_id: item_id.unwrap_or(0),
                    resident: *resident,
                    hidden_attributes: hidden_attributes.clone(),
                };
                let owned = asset_anim.as_ref().map(|a| StandaloneAnimation {
                    pap: a.pap.clone(),
                    record: a.record.clone(),
                });
                Self::load_standalone_async(source, &spec, animation.or(owned.as_ref())).await
            }
            EntityAssetSpec::Equipment { piece, race_id, .. } => {
                let spec = StandaloneSpec::Equipment {
                    model_main: piece.model_main.clone(),
                    model_sub: piece.model_sub.clone(),
                    equip_slot_category: piece.resolved_slot_category(),
                    race_id: race_id.unwrap_or(101),
                    stain_ids: piece.stain_ids.unwrap_or_default(),
                    item_id: piece.item_id.unwrap_or(0),
                };
                Self::load_standalone_async(source, &spec, animation).await
            }
            EntityAssetSpec::Chara {
                model_id,
                base_id,
                variant_id,
                chara_kind,
                is_demihuman,
                animation: asset_anim,
                ..
            } => {
                let spec = StandaloneSpec::Chara {
                    chara_kind: chara_kind.clone().unwrap_or_default(),
                    model_id: *model_id,
                    base_id: *base_id,
                    variant_id: variant_id.unwrap_or(1),
                    is_demihuman: is_demihuman.unwrap_or(false),
                };
                let owned = asset_anim.as_ref().map(|a| StandaloneAnimation {
                    pap: a.pap.clone(),
                    record: a.record.clone(),
                });
                Self::load_standalone_async(source, &spec, animation.or(owned.as_ref())).await
            }
            EntityAssetSpec::Furniture {
                model_key,
                furniture_kind,
                ..
            } => {
                let spec = StandaloneSpec::Furniture {
                    furniture_kind: match furniture_kind {
                        Some(FurnitureKindSpec::Indoor) => "indoor".to_owned(),
                        Some(FurnitureKindSpec::Outdoor) => "outdoor".to_owned(),
                        None => String::new(),
                    },
                    model_key: u16::try_from(*model_key).map_err(|_| {
                        anyhow::anyhow!("furniture modelKey out of u16 range: {model_key}")
                    })?,
                };
                Self::load_standalone_async(source, &spec, animation).await
            }
            EntityAssetSpec::Chocobo {
                head_id,
                body_id,
                feet_id,
                head_variant,
                body_variant,
                feet_variant,
                ..
            } => {
                let spec = StandaloneSpec::Chocobo {
                    head_id: head_id.unwrap_or(1),
                    body_id: body_id.unwrap_or(1),
                    feet_id: feet_id.unwrap_or(1),
                    head_variant: head_variant.unwrap_or(1),
                    body_variant: body_variant.unwrap_or(1),
                    feet_variant: feet_variant.unwrap_or(1),
                };
                Self::load_standalone_async(source, &spec, animation).await
            }
            EntityAssetSpec::Mesh {
                model,
                materials,
                variant,
                sklb,
                animation: mesh_anim,
            } => {
                let rig = sklb
                    .clone()
                    .or_else(|| mesh_anim.as_ref().map(|a| a.sklb.clone()));
                let spec = StandaloneSpec::Mesh {
                    model: model.clone(),
                    materials: materials
                        .clone()
                        .unwrap_or_default()
                        .into_iter()
                        .collect(),
                    variant: variant.unwrap_or(1),
                    sklb: rig,
                };
                let owned = mesh_anim.as_ref().map(|a| StandaloneAnimation {
                    pap: a.pap.clone(),
                    record: match &a.record {
                        RecordSelector::Name(s) => s.clone(),
                        RecordSelector::Index(i) => i.to_string(),
                    },
                });
                Self::load_standalone_async(source, &spec, animation.or(owned.as_ref())).await
            }
        }
    }

    /// Load a [`StandaloneSpec`] from a synchronous [`Resource`].
    pub fn load_standalone<R: Resource>(
        source: &mut R,
        spec: &StandaloneSpec,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<Self> {
        crate::assets::resource::block_on_ready(Self::load_standalone_async(
            &crate::assets::SyncResource::new(source),
            spec,
            animation,
        ))
    }

    /// Load a [`StandaloneSpec`] from an [`AsyncResource`].
    pub async fn load_standalone_async<R: AsyncResource>(
        source: &R,
        spec: &StandaloneSpec,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<Self> {
        let prepared = prepare_object(source, spec, animation, |model, options, skeleton| {
            EntityPiece {
                model,
                options,
                skeleton: skeleton.cloned(),
            }
        })
        .await?;
        let mut pieces = prepared.instances.into_iter();
        let mut root = pieces.next().context("standalone loader produced no model")?;
        let visor = match spec {
            StandaloneSpec::Equipment { equip_slot_category, .. }
                if crate::assets::model::is_facewear_equip_slot_category(*equip_slot_category) =>
            {
                None
            }
            _ => super::visor::load(source, &root.model).await?,
        };
        let mut partials = Vec::new();
        if let StandaloneSpec::Equipment { race_id, .. } = spec
            && visor.is_some_and(|entry| entry.degrees() != [0; 3])
        {
            let path = crate::assets::character_skeleton_path(*race_id);
            match source.read(&path).await {
                Ok(bytes) => {
                    let skeleton = crate::assets::load_skeleton_from_sklb_bytes(&bytes)?;
                    partials = super::actor::bind_partial_rigs(
                        source, &mut root.model, &skeleton, *race_id,
                    ).await?.0;
                    root.skeleton = Some(skeleton);
                }
                Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let center_on_target_ring =
            matches!(spec, StandaloneSpec::Chara { .. } | StandaloneSpec::Chocobo { .. });
        let (bind_points, damage_bounds) = match prepared.damage_circle {
            Some(circle) => (circle.points, Some(circle.rig)),
            None => (prepared.bind_points, None),
        };
        let hidden_attributes = match spec {
            StandaloneSpec::Weapon {
                hidden_attributes, ..
            } => hidden_attributes.iter().cloned().collect(),
            _ => Default::default(),
        };
        let equipment_material_ranges = match spec {
            StandaloneSpec::Equipment {
                equip_slot_category,
                item_id,
                ..
            } if !root.model.materials.is_empty() => {
                vec![crate::assets::EquipmentMaterialRange {
                    item_id: *item_id,
                    equip_slot_category: *equip_slot_category,
                    material_start: 0,
                    material_end: root.model.materials.len(),
                }]
            }
            StandaloneSpec::Weapon { item_id, .. } if !root.model.materials.is_empty() => {
                vec![crate::assets::EquipmentMaterialRange {
                    item_id: *item_id,
                    equip_slot_category: 1,
                    material_start: 0,
                    material_end: root.model.materials.len(),
                }]
            }
            _ => Vec::new(),
        };
        Ok(Self {
            model: root.model,
            options: root.options,
            skeleton: root.skeleton,
            sub_pieces: pieces.collect(),
            default_motion: prepared.motion,
            physics: Default::default(),
            partials,
            mounts: prepared.mounts,
            bind_points,
            damage_bounds,
            collision: prepared.collision,
            center_on_target_ring,
            visor,
            race_id: None,
            action_pose_mode: ActionPoseMode::RootTransform,
            hidden_attributes,
            equipment_material_ranges,
            texture_ids: None,
        })
    }
}
