//! Standalone and Chocobo-host models rendered inside the unified EffectPlayer scene.
use super::EffectPlayer;
use anyhow::{Context, Result};
use crate::assets::{
    CharaModelKind, CharaModelLoadRequest, CharaModelType, EquipmentModelLoadRequest,
    FurnitureModelKind, FurnitureModelLoadRequest, ModelAnimationSet, ModelSkeleton,
    PackedCharaModelId, PackedEquipmentModelId, SkeletonInverseBindCache, SkeletonPose,
    WeaponModelLoadRequest, WeaponVfxAttachments, load_animation_set_from_pap_bytes,
    sample_animation_pose,
};
use crate::assets::resource::Resource;
use crate::render::PreparedModelOptions;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A PAP logical path in the scene's resource bundle and a named default clip.
#[derive(Deserialize)]
pub struct StandaloneAnimation {
    pub pap: String,
    pub record: String,
}

#[derive(Serialize)]
pub struct StandaloneClip<'a> {
    pub name: &'a str,
    pub duration: f64,
}

#[derive(Serialize)]
pub struct StandalonePlayback<'a> {
    pub record: &'a str,
    pub clips: Vec<StandaloneClip<'a>>,
}

pub(super) struct PreparedObject<T> {
    pub(super) instances: Vec<T>,
    pub(super) mounts: WeaponVfxAttachments,
    pub(super) motion: Option<StandaloneMotion>,
    pub(super) damage_circle: Option<super::damage_circle::PosedDamageCircle>,
    pub(super) collision: Option<crate::assets::furniture::collision::CollisionMesh>,
}

pub(super) struct StandaloneMotion {
    skeleton: ModelSkeleton,
    animations: ModelAnimationSet,
    pap_id: crate::assets::AssetId,
    inverse: SkeletonInverseBindCache,
    record: usize,
    origin_tick: u64,
    offset: f64,
    fixed: bool,
    last_tick: Option<u64>,
    pub(super) pose: SkeletonPose,
}

fn playable_duration(ms: f32) -> Option<f64> {
    (ms.is_finite() && ms > 0.).then_some(f64::from(ms) / 1000.)
}

impl StandaloneMotion {
    pub(crate) fn load(sk: &ModelSkeleton, pap: &[u8], record: &str, tick: u64) -> Result<Self> {
        let mut m = Self {
            skeleton: sk.clone(),
            animations: load_animation_set_from_pap_bytes(pap, sk)?,
            pap_id: crate::assets::AssetId::from_content(pap),
            inverse: Default::default(),
            record: 0,
            origin_tick: tick,
            offset: 0.,
            fixed: false,
            last_tick: None,
            pose: SkeletonPose::rest_pose(sk),
        };
        m.record = if record.is_empty() || record == "auto" {
            m.find_record("cbnm_id0")
                .or_else(|_| {
                    m.animations
                        .animations
                        .iter()
                        .position(|a| playable_duration(a.duration_ms).is_some())
                        .ok_or_else(|| anyhow::anyhow!("PAP contains no playable animation clips"))
                })?
        } else {
            m.find_record(record).or_else(|e| {
                record
                    .parse::<usize>()
                    .ok()
                    .filter(|&i| {
                        i < m.animations.animations.len()
                            && playable_duration(m.animations.animations[i].duration_ms).is_some()
                    })
                    .ok_or(e)
            })?
        };
        Ok(m)
    }
    pub(super) fn sample_entity(
        &mut self,
        t: f64,
        model: &mut crate::render::ModelInstance,
        ctx: &crate::render::ModelRenderContext,
    ) {
        self.pose = sample_animation_pose(
            &self.animations,
            self.record,
            (t * 1000.) as f32,
            &self.skeleton,
        );
        model.update_joint_matrices(
            ctx,
            &self
                .inverse
                .joint_matrices(&self.skeleton, &self.pose, model.joint_names()),
        );
    }
    pub(super) fn playback(&self) -> StandalonePlayback<'_> {
        StandalonePlayback {
            record: &self.animations.animations[self.record].name,
            clips: self
                .animations
                .animations
                .iter()
                .filter_map(|c| {
                    Some(StandaloneClip {
                        name: &c.name,
                        duration: playable_duration(c.duration_ms)?,
                    })
                })
                .collect(),
        }
    }
    pub(super) fn select(&mut self, name: &str) -> Result<()> {
        self.record = self.find_record(name)?;
        Ok(())
    }
    fn find_record(&self, name: &str) -> Result<usize> {
        self.animations
            .animations
            .iter()
            .position(|clip| clip.name == name && playable_duration(clip.duration_ms).is_some())
            .with_context(|| format!("standalone PAP has no playable record {name}"))
    }

    pub(super) fn duration(&self) -> f64 {
        playable_duration(self.animations.animations[self.record].duration_ms).unwrap()
    }

    fn time_at(&self, tick: u64) -> f64 {
        loop_time(
            self.offset,
            if self.fixed {
                0
            } else {
                tick - self.origin_tick
            },
            self.duration(),
        )
    }

    pub(super) fn rebase_clock(&mut self, old_tick: u64) {
        self.offset = self.time_at(old_tick);
        self.origin_tick = 0;
        self.last_tick = None;
    }
}

fn loop_time(offset: f64, elapsed_ticks: u64, duration: f64) -> f64 {
    // Seeking to the end must actually show the final pose while paused.
    if elapsed_ticks == 0 {
        offset
    } else {
        (offset + elapsed_ticks as f64 / 60.).rem_euclid(duration)
    }
}

/// Filter standalone equipment submeshes by IMC variant bits while keeping
/// default-visible cross-slot parts (`atr_ude`/`atr_hij`/`atr_nek`/`atr_tls`),
/// and strip embedded bare-body skin filler (`b0001`) when garment meshes exist.
fn apply_equipment_standalone_visibility<R: Resource>(
    source: &mut R,
    data: &mut crate::assets::EquipmentModelData,
    primary: PackedEquipmentModelId,
    secondary: Option<PackedEquipmentModelId>,
    mounts: &mut WeaponVfxAttachments,
) {
    let mut masks = HashMap::new();
    data.meshes.retain(|mesh| {
        let required = mesh
            .submesh
            .as_ref()
            .map_or(0, |submesh| submesh.attribute_index_mask);
        if required == 0 {
            return true;
        }
        let mdl = mesh
            .path
            .split_once('#')
            .map_or(mesh.path.as_str(), |(path, _)| path);
        let variant = secondary
            .filter(|sec| {
                sec.set_id != primary.set_id
                    && (mdl.contains(&format!("/e{:04}/", sec.set_id))
                        || mdl.contains(&format!("/a{:04}/", sec.set_id)))
            })
            .map_or(primary.variant_id, |sec| sec.variant_id);
        let enabled = *masks.entry(mdl.to_owned()).or_insert_with(|| {
            match super::item_vfx::equipment_attribute_mask(source, mdl, variant) {
                Ok(Some(mask)) => mask,
                Ok(None) => u32::MAX,
                Err(error) => {
                    mounts.diagnostics.push(format!("{mdl}: {error:#}"));
                    u32::MAX
                }
            }
        });
        required & !enabled == 0
    });

    let is_embedded_body_skin =
        |mesh: &crate::assets::WeaponModelMesh| mesh.material_name.contains("b0001");
    if data.meshes.iter().any(|mesh| !is_embedded_body_skin(mesh)) {
        data.meshes.retain(|mesh| !is_embedded_body_skin(mesh));
    }
    data.bounds = crate::assets::calculate_model_bounds(&data.meshes);
}

pub(super) fn weapon_attribute_options<R: Resource>(
    source: &mut R,
    data: &crate::assets::WeaponModelData,
    opts: PreparedModelOptions,
) -> Result<PreparedModelOptions> {
    if !data.meshes.iter().any(|m| {
        m.submesh
            .as_ref()
            .is_some_and(|s| s.attribute_index_mask != 0)
    }) {
        return Ok(opts);
    }
    let body = data
        .loaded_paths
        .iter()
        .filter(|p| p.ends_with(".mdl"))
        .find_map(|p| {
            p.split_once("/obj/body/b")?
                .1
                .split('/')
                .next()?
                .parse::<u16>()
                .ok()
        });
    if let Some(body) = body {
        let path = crate::assets::weapon_vfx_imc_path(data.model_main.model_id, body);
        match source.read(&path) {
            Ok(bytes) => {
                let imc = crate::assets::ImcFile::parse(&bytes)?;
                if let Some(entry) = imc.subset_for_variant(data.model_main.variant_id).first() {
                    return Ok(opts.with_enabled_attribute_mask(u32::from(entry.attribute_mask())));
                }
            }
            Err(crate::assets::resource::Error::FileNotFound { .. }) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(opts)
}

/// Attribute bits are local to each MDL's IMC slot, not the combined instance.
fn apply_chara_attributes<R: Resource>(
    source: &mut R,
    data: &mut crate::assets::CharaModelData,
    variant: u16,
    mounts: &mut WeaponVfxAttachments,
) {
    let mut masks = HashMap::new();
    data.meshes.retain(|mesh| {
        let required = mesh
            .submesh
            .as_ref()
            .map_or(0, |submesh| submesh.attribute_index_mask);
        if required == 0 {
            return true;
        }
        let mdl = mesh
            .path
            .split_once('#')
            .map_or(mesh.path.as_str(), |(path, _)| path);
        let enabled = *masks.entry(mdl.to_owned()).or_insert_with(|| {
            super::item_vfx::chara_attribute_mask(source, mdl, variant).unwrap_or_else(|error| {
                mounts.diagnostics.push(format!("{mdl}: {error:#}"));
                0
            })
        });
        required & !enabled == 0
    });
}

/// Merge one owner load result into the standalone scene's resident mounts.
fn merge_mounts(
    mounts: &mut WeaponVfxAttachments,
    result: anyhow::Result<Option<WeaponVfxAttachments>>,
) {
    match result {
        Ok(Some(next)) => {
            mounts.attachments.extend(next.attachments);
            mounts.diagnostics.extend(next.diagnostics);
            if mounts.model_skin_targets.weapon.is_none() {
                mounts.model_skin_targets.weapon = next.model_skin_targets.weapon;
            }
            if mounts.model_skin_targets.off_hand.is_none() {
                mounts.model_skin_targets.off_hand = next.model_skin_targets.off_hand;
            }
        }
        Ok(None) => {}
        Err(error) => mounts.diagnostics.push(format!("{error:#}")),
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StandaloneSpec {
    Mesh {
        model: String,
        #[serde(default)]
        materials: HashMap<String, String>,
        #[serde(default = "default_one")]
        variant: u16,
        sklb: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Equipment {
        model_main: String,
        #[serde(default)]
        model_sub: Option<String>,
        equip_slot_category: u32,
        #[serde(default = "default_race_id")]
        race_id: u16,
        #[serde(default)]
        stain_ids: [u8; 2],
        #[serde(default)]
        item_id: u32,
    },
    #[serde(rename_all = "camelCase")]
    Weapon {
        model_main: String,
        #[serde(default)]
        model_sub: Option<String>,
        #[serde(default)]
        stain_ids: [u8; 2],
        #[serde(default)]
        item_id: u32,
    },
    #[serde(rename_all = "camelCase")]
    Chara {
        #[serde(default)]
        chara_kind: String,
        model_id: u16,
        base_id: u16,
        #[serde(default = "default_one")]
        variant_id: u16,
        #[serde(default)]
        is_demihuman: bool,
    },
    #[serde(rename_all = "camelCase")]
    Furniture {
        #[serde(default)]
        furniture_kind: String,
        model_key: u16,
    },
    #[serde(rename_all = "camelCase")]
    Chocobo {
        #[serde(default = "default_one")]
        head_id: u16,
        #[serde(default = "default_one")]
        body_id: u16,
        #[serde(default = "default_one")]
        feet_id: u16,
        #[serde(default = "default_one")]
        head_variant: u16,
        #[serde(default = "default_one")]
        body_variant: u16,
        #[serde(default = "default_one")]
        feet_variant: u16,
    },
}

fn default_race_id() -> u16 {
    101
}
fn default_one() -> u16 {
    1
}

/// Resource wrapper that restricts demihuman slot `.mdl` probing to one slot suffix.
#[derive(Clone)]
struct SlotFilter<R> {
    inner: R,
    allow_suffix: &'static str,
}

impl<R: Resource + Clone> Resource for SlotFilter<R> {
    fn read(&mut self, path: &str) -> Result<Vec<u8>, crate::assets::resource::Error> {
        if path.ends_with(".mdl") && !path.ends_with(self.allow_suffix) {
            return Err(crate::assets::resource::Error::FileNotFound {
                path: path.to_string(),
            });
        }
        self.inner.read(path)
    }

    fn exists(&mut self, path: &str) -> bool {
        if path.ends_with(".mdl") && !path.ends_with(self.allow_suffix) {
            return false;
        }
        self.inner.exists(path)
    }

    #[cfg(feature = "assembly-audit")]
    fn assembly_choice(&mut self, layer: &str, requested: &str, selected: Option<&str>, candidate: Option<usize>) {
        if layer != "mdl" || requested.ends_with(self.allow_suffix) {
            self.inner.assembly_choice(layer, requested, selected, candidate);
        }
    }
}

pub(super) fn prepare_object<R: Resource + Clone, T>(
    source: &mut R,
    spec: &StandaloneSpec,
    animation: Option<&StandaloneAnimation>,
    host_tick: u64,
    mut prepare: impl FnMut(
        crate::assets::LoadedModel,
        PreparedModelOptions,
        Option<&ModelSkeleton>,
    ) -> T,
) -> Result<PreparedObject<T>> {
    anyhow::ensure!(
        animation.is_none()
            || matches!(
                spec,
                StandaloneSpec::Chara { .. }
                    | StandaloneSpec::Mesh { .. }
                    | StandaloneSpec::Weapon { .. }
            ),
        "object animation requires a rigged model"
    );
    let opts = PreparedModelOptions::default().with_component_preview_layout(false);
    let mut instances = Vec::new();
    let mut mounts = WeaponVfxAttachments::default();
    let mut motion = None;
    let mut collision = None;
    let mut damage_circle = None;
    match spec {
        StandaloneSpec::Mesh {
            model,
            materials,
            variant,
            sklb,
        } => {
            let data =
                crate::assets::load_exact_model(source, model.clone(), materials.clone(), *variant)?;
            let sk = sklb
                .as_ref()
                .map(|p| -> Result<_> {
                    Ok(crate::assets::load_skeleton_from_sklb_bytes(&source.read(p)?)?)
                })
                .transpose()?;
            if let Some(a) = animation {
                motion = Some(StandaloneMotion::load(
                    sk.as_ref().context("animated mesh needs sklb")?,
                    &source.read(&a.pap)?,
                    &a.record,
                    host_tick,
                )?);
            }
            instances.push(prepare(data, opts, sk.as_ref()));
        }
        StandaloneSpec::Equipment {
            model_main,
            model_sub,
            equip_slot_category,
            race_id,
            stain_ids,
            item_id,
        } => {
            let req = EquipmentModelLoadRequest {
                item_id: *item_id,
                item_name: String::new(),
                model_main: model_main.parse().context("invalid equipment modelMain")?,
                model_sub: model_sub
                    .as_deref()
                    .unwrap_or("0")
                    .parse()
                    .context("invalid equipment modelSub")?,
                equip_slot_category: *equip_slot_category,
                race_id: *race_id,
                stain_ids: *stain_ids,
            };
            let mut data = crate::assets::load_equipment_model_from_resource(source, &req)?;
            let variant = PackedEquipmentModelId::from_raw(req.model_main).variant_id;
            mounts.model_skin_targets.body.extend(data.loaded_paths.iter().filter(|path| path.ends_with(".mdl")).cloned());
            merge_mounts(
                &mut mounts,
                super::item_vfx::load_equipment_attachments_from_resource(
                    source,
                    &data.loaded_paths,
                    variant,
                    None,
                ),
            );
            apply_equipment_standalone_visibility(
                source,
                &mut data,
                req.primary_model(),
                req.secondary_model(),
                &mut mounts,
            );
            instances.push(prepare(
                data,
                opts.with_enabled_attribute_mask(u32::MAX),
                None,
            ));
        }
        StandaloneSpec::Weapon {
            model_main,
            model_sub,
            stain_ids,
            item_id,
        } => {
            let req = WeaponModelLoadRequest {
                item_id: *item_id,
                item_name: String::new(),
                model_main: model_main.parse().context("invalid weapon modelMain")?,
                model_sub: model_sub
                    .as_deref()
                    .unwrap_or("0")
                    .parse()
                    .context("invalid weapon modelSub")?,
                stain_ids: *stain_ids,
            };
            let data = crate::assets::load_weapon_model_from_resource_request(source, &req)?;
            let path = crate::assets::weapon_skeleton_path(data.model_main.model_id);
            let sk = match source.read(&path) {
                Ok(b) => Some(crate::assets::load_skeleton_from_sklb_bytes(&b)?),
                Err(crate::assets::resource::Error::FileNotFound { .. }) => None,
                Err(e) => return Err(e.into()),
            };
            if let Some(a) = animation {
                motion = Some(StandaloneMotion::load(
                    sk.as_ref().context("weapon animation needs SKLB")?,
                    &source.read(&a.pap)?,
                    &a.record,
                    host_tick,
                )?);
            }
            mounts.model_skin_targets = crate::assets::loaded_weapon_aura_targets(&data)?;
            merge_mounts(
                &mut mounts,
                super::item_vfx::load_weapon_attachments_from_resource(source, &data),
            );
            if let Some(skeleton) = &sk {
                let mut points = Vec::new();
                for path in data.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
                    points.extend(super::pose::mdl_points(&source.read(path)?)?);
                }
                damage_circle = Some(super::damage_circle::PosedDamageCircle::load(
                    source, &data.loaded_paths, skeleton, points,
                )?);
            }
            let weapon_opts = weapon_attribute_options(source, &data, opts)?;
            instances.push(prepare(data, weapon_opts, sk.as_ref()));
        }
        StandaloneSpec::Chara {
            chara_kind,
            model_id,
            base_id,
            variant_id,
            is_demihuman,
        } => {
            let kind = if chara_kind == "mount" {
                CharaModelKind::Mount
            } else {
                CharaModelKind::Minion
            };
            let chara_type = if *is_demihuman {
                CharaModelType::Demihuman
            } else {
                CharaModelType::Monster
            };
            let req = CharaModelLoadRequest {
                item_id: 0,
                item_name: String::new(),
                kind,
                model: PackedCharaModelId {
                    model_id: *model_id,
                    base_id: *base_id,
                    variant_id: (*variant_id).max(1),
                    chara_type,
                },
            };
            let (mut data, skeleton) =
                crate::assets::load_chara_model_with_skeleton_from_resource(source, &req)?;
            if let Some(animation) = animation {
                let skeleton = skeleton
                    .as_ref()
                    .context("standalone animation needs the model's base SKLB")?;
                let pap = source
                    .read(&animation.pap)
                    .with_context(|| format!("missing standalone PAP {}", animation.pap))?;
                motion = Some(StandaloneMotion::load(
                    skeleton,
                    &pap,
                    &animation.record,
                    host_tick,
                )?);
            }
            mounts.model_skin_targets.body.extend(data.loaded_paths.iter().filter(|path| path.ends_with(".mdl")).cloned());
            merge_mounts(
                &mut mounts,
                super::item_vfx::load_chara_attachments_from_resource(
                    source,
                    &data.loaded_paths,
                    req.model.variant_id,
                    skeleton.as_ref(),
                ),
            );
            if let Some(skeleton) = &skeleton {
                let points = super::item_vfx::chara_action_bind_points(source, &mut mounts, req.model.variant_id);
                damage_circle = Some(super::damage_circle::PosedDamageCircle::load(
                    source, &data.loaded_paths, skeleton, points,
                )?);
            }
            apply_chara_attributes(source, &mut data, req.model.variant_id, &mut mounts);
            instances.push(prepare(
                data,
                opts.with_enabled_attribute_mask(u32::MAX),
                skeleton.as_ref(),
            ));
        }
        StandaloneSpec::Furniture {
            furniture_kind,
            model_key,
        } => {
            let kind = if furniture_kind == "outdoor" {
                FurnitureModelKind::Outdoor
            } else {
                FurnitureModelKind::Indoor
            };
            let req = FurnitureModelLoadRequest {
                item_id: 0,
                item_name: String::new(),
                kind,
                model_key: *model_key,
            };
            let data = crate::assets::load_furniture_model_from_resource(source, &req)?;
            collision = crate::assets::furniture::collision::load_collision(
                source,
                &req.sgb_path(),
                &mut mounts.diagnostics,
            );
            instances.push(prepare(data, opts, None));
        }
        StandaloneSpec::Chocobo {
            head_id,
            body_id,
            feet_id,
            head_variant,
            body_variant,
            feet_variant,
        } => {
            let slots = [
                ("_met.mdl", (*head_id).max(1), (*head_variant).max(1)),
                ("_top.mdl", (*body_id).max(1), (*body_variant).max(1)),
                ("_sho.mdl", (*feet_id).max(1), (*feet_variant).max(1)),
                ("_dwn.mdl", 1, 1),
            ];
            let mut errors = Vec::new();
            for (suffix, base_id, variant_id) in slots {
                let req = CharaModelLoadRequest {
                    item_id: 0,
                    item_name: String::new(),
                    kind: CharaModelKind::Mount,
                    model: PackedCharaModelId {
                        model_id: 1,
                        base_id,
                        variant_id,
                        chara_type: CharaModelType::Demihuman,
                    },
                };
                let mut filtered = SlotFilter {
                    inner: source.clone(),
                    allow_suffix: suffix,
                };
                match crate::assets::load_chara_model_with_skeleton_from_resource(&mut filtered, &req)
                {
                    Ok((mut data, skeleton)) => {
                        mounts.model_skin_targets.body.extend(data.loaded_paths.iter().filter(|path| path.ends_with(".mdl")).cloned());
                        merge_mounts(
                            &mut mounts,
                            super::item_vfx::load_chara_attachments_from_resource(
                                source,
                                &data.loaded_paths,
                                variant_id,
                                skeleton.as_ref(),
                            ),
                        );
                        apply_chara_attributes(source, &mut data, variant_id, &mut mounts);
                        instances.push(prepare(
                            data,
                            opts.clone().with_enabled_attribute_mask(u32::MAX),
                            skeleton.as_ref(),
                        ));
                    }
                    Err(e) => {
                        errors.push(format!("e{base_id:04}{suffix}: {e}"));
                    }
                }
            }
            anyhow::ensure!(
                !instances.is_empty(),
                "failed to load any chocobo slot: {}",
                errors.join("; ")
            );
            mounts.diagnostics.extend(errors);
        }
    }
    Ok(PreparedObject { instances, mounts, motion, collision, damage_circle })
}

impl super::Scene {
    /// Load a preview object into CPU assets. Multi-piece objects share a root
    /// so attachments, collision and removal follow a single scene placement.
    pub fn add_object<R: Resource + Clone>(
        &mut self,
        assets: &mut crate::assets::Assets,
        mut entity: super::EntitySpec,
        source: &mut R,
        object: &StandaloneSpec,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<super::InstanceId, super::SceneError> {
        let prepared = prepare_object(source, object, animation, 0, |model, options, skeleton| {
            let (model, diagnostics) = assets.insert_loaded_model(model);
            let skeleton = skeleton.map(|sk| assets.intern_skeleton(sk.clone()));
            (model, options, skeleton, diagnostics)
        }).map_err(|e| crate::assets::AssetError::Load { kind: "object", reason: format!("{e:#}") })?;
        let mut pieces = prepared.instances.into_iter();
        let (model, options, skeleton, mut diagnostics) = pieces.next().expect("object loader produced a model");
        entity.model = model;
        entity.prepared_options = options;
        entity.skeleton = skeleton;
        if let Some(motion) = prepared.motion {
            let mut key = Vec::from(motion.pap_id.0);
            key.extend(skeleton.expect("animated object has a skeleton").0);
            let id = assets.insert_animations(crate::assets::AssetId::from_content(&key), motion.animations);
            entity.animation = Some(super::AnimationBinding { animations: id, record: motion.record, offset: 0., looping: true });
        }
        let center_on_ring = matches!(object, StandaloneSpec::Chara { .. } | StandaloneSpec::Chocobo { .. });
        let root = self.add_entity(entity)?;
        self.entity_mut(root).unwrap().center_on_target_ring = center_on_ring;
        for (model, prepared_options, skeleton, notes) in pieces {
            let piece = self.add_entity(super::EntitySpec { model, prepared_options, skeleton, parent: Some(root), ..Default::default() })?;
            let piece = self.entity_mut(piece).unwrap();
            piece.center_on_target_ring = center_on_ring;
            piece.assembly_piece = true;
            diagnostics.extend(notes);
        }
        for note in diagnostics { self.push_diagnostic(note); }
        self.set_collision(root, prepared.collision)?;
        if let Some(circle) = prepared.damage_circle {
            self.set_bind_geometry(root, circle.points, circle.rig);
        }
        self.set_resident_mounts(root, prepared.mounts)?;
        Ok(root)
    }
}

impl EffectPlayer {
    /// Load a standalone model (equipment, weapon, mount, minion, furniture, or dressed chocobo)
    /// into the unified PBR + VFX scene.
    pub fn set_standalone<R: Resource + Clone>(
        &mut self,
        source: &mut R,
        spec: &StandaloneSpec,
    ) -> Result<()> {
        self.set_standalone_animated(source, spec, None)
    }

    /// Animated standalone previews currently use the Chara model's base skeleton.
    pub fn set_standalone_animated<R: Resource + Clone>(
        &mut self,
        source: &mut R,
        spec: &StandaloneSpec,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<()> {
        let ctx = self.renderer.context();
        let mut anchors = HashMap::new();
        let PreparedObject { instances, mounts, motion, collision, damage_circle } =
            prepare_object(source, spec, animation, self.clock.host_tick, |data, opts, sk| {
                if let Some(sk) = sk {
                    let pose = SkeletonPose::rest_pose(sk);
                    for (name, matrix) in
                        sk.bone_names.iter().zip(crate::assets::world_matrices(sk, &pose))
                    {
                        anchors
                            .entry(name.clone())
                            .and_modify(|v| {
                                if *v != Some(matrix) {
                                    *v = None;
                                }
                            })
                            .or_insert(Some(matrix));
                    }
                }
                ctx.create_model_with_skeleton(&data, opts, sk)
            })?;
        self.actor_anchor = None;
        self.standalone_anchors = anchors;
        self.standalone = instances;
        self.standalone_damage_circle = damage_circle;
        self.standalone_collision = collision;
        self.refresh_scene_ground();
        self.standalone_motion = motion;
        self.set_standalone_mounts(mounts);
        self.sample_standalone_motion(true)
    }

    pub fn standalone_playback(&self) -> Option<StandalonePlayback<'_>> {
        let motion = self.standalone_motion.as_ref()?;
        Some(StandalonePlayback {
            record: &motion.animations.animations[motion.record].name,
            clips: motion
                .animations
                .animations
                .iter()
                .filter_map(|clip| {
                    Some(StandaloneClip {
                        name: &clip.name,
                        duration: playable_duration(clip.duration_ms)?,
                    })
                })
                .collect(),
        })
    }

    pub fn standalone_seconds(&self) -> Option<f64> {
        self.standalone_motion
            .as_ref()
            .map(|motion| motion.time_at(self.clock.host_tick))
    }
    pub fn set_object_motion(&mut self, time: f64, paused: bool) -> Result<()> {
        self.standalone_motion
            .as_mut()
            .context("parent has no animation clip")?
            .fixed = paused;
        self.seek_standalone_animation(time)
    }

    pub fn select_standalone_animation(&mut self, record: &str) -> Result<()> {
        let motion = self
            .standalone_motion
            .as_mut()
            .context("no animated standalone model")?;
        motion.record = motion.find_record(record)?;
        self.seek_standalone_animation(0.)
    }

    pub fn seek_standalone_animation(&mut self, seconds: f64) -> Result<()> {
        anyhow::ensure!(seconds.is_finite(), "invalid standalone animation time");
        let motion = self
            .standalone_motion
            .as_mut()
            .context("no animated standalone model")?;
        motion.offset = seconds.clamp(0., motion.duration());
        motion.origin_tick = self.clock.host_tick;
        self.sample_standalone_motion(true)
    }

    pub(super) fn sample_standalone_motion(&mut self, force: bool) -> Result<()> {
        let Some(motion) = self.standalone_motion.as_mut() else {
            return Ok(());
        };
        if !force && motion.last_tick == Some(self.clock.host_tick) {
            return Ok(());
        }
        motion.pose = sample_animation_pose(
            &motion.animations,
            motion.record,
            (motion.time_at(self.clock.host_tick) * 1000.) as f32,
            &motion.skeleton,
        );
        let model = &mut self.standalone[0];
        let joints =
            motion
                .inverse
                .joint_matrices(&motion.skeleton, &motion.pose, model.joint_names());
        model.update_joint_matrices(self.renderer.context(), &joints);
        if let Some(particles) = &mut self.particles {
            for attachment in &self.standalone_mounts.attachments {
                if attachment.data.skeleton.is_some() {
                    particles
                        .set_attachment_pose(&attachment.model_path, &motion.pose)
                        .map_err(anyhow::Error::msg)?;
                }
            }
        }
        if let Some(circle) = &mut self.standalone_damage_circle { circle.pose.clone_from(&motion.pose); }
        motion.last_tick = Some(self.clock.host_tick);
        Ok(())
    }

    pub fn clear_standalone(&mut self) {
        self.actor_anchor = None;
        self.standalone_anchors.clear();
        self.standalone.clear();
        self.standalone_damage_circle = None;
        self.standalone_collision = None;
        self.refresh_scene_ground();
        self.standalone_motion = None;
        self.set_standalone_mounts(Default::default());
    }

    pub(super) fn object_anchor_world(&self, name: &str) -> Result<glam::Mat4> {
        let rest = self
            .standalone_anchors
            .get(name)
            .copied()
            .flatten()
            .with_context(|| format!("unknown or ambiguous parent bone: {name}"))?;
        if let Some(motion) = &self.standalone_motion {
            let i = motion
                .skeleton
                .bone_index(name)
                .context("animation skeleton lacks attachment bone")?;
            return Ok(glam::Mat4::from_cols_array(
                &crate::assets::world_matrices(&motion.skeleton, &motion.pose)[i],
            ));
        }
        Ok(glam::Mat4::from_cols_array(&rest))
    }

    /// Link the actor's origin to an explicit bone, independently of its local pose.
    pub fn bind_actor_to_object(&mut self, anchor: &str, offset: [f32; 16]) -> Result<()> {
        let offset = glam::Mat4::from_cols_array(&offset);
        anyhow::ensure!(
            offset.is_finite() && offset.determinant().abs() > 1e-8,
            "invalid attachment offset"
        );
        let placement = self.object_anchor_world(anchor)? * offset;
        self.place_actor_matrix(placement)?;
        self.actor_anchor = Some((anchor.to_owned(), offset));
        Ok(())
    }

    pub(super) fn place_attached_actor(&mut self) -> Result<()> {
        if let Some((name, offset)) = &self.actor_anchor {
            let placement = self.object_anchor_world(name)? * *offset;
            self.place_actor_matrix(placement)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_seek_end_holds_until_the_next_tick() {
        assert_eq!(loop_time(2., 0, 2.), 2.);
        assert!((loop_time(2., 1, 2.) - 1. / 60.).abs() < 1e-10);
        assert_eq!(loop_time(0.5, 120, 2.), 0.5);
    }

    #[test]
    fn standalone_equipment_visibility_applies_imc_and_strips_embedded_skin() {
        let mesh = |path: &str, mat: &str, mask: u32, x: f32| crate::assets::WeaponModelMesh {
            path: path.into(),
            part_index: 0,
            mesh_category: Some("normal".into()),
            submesh: Some(crate::assets::ModelSubmeshInfo {
                index: 0,
                table_index: 0,
                attribute_index_mask: mask,
                attribute_index_mask_hex: format!("0x{mask:08X}"),
                attribute_names: Vec::new(),
                bone_start_index: 0,
                bone_count: 0,
            }),
            shape_influences: Vec::new(),
            shape_targets: Vec::new(),
            material_index: 0,
            material_slot: 0,
            material_name: mat.into(),
            color: [1.0; 3],
            bone_table: None,
            vertices: vec![crate::assets::WeaponModelVertex {
                position: [x, 1.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                bitangent: [1.0, 0.0, 0.0, 1.0],
                color: [1.0; 4],
                uv0: [0.0; 2],
                uv1: [0.0; 2],
                uv2: [0.0; 2],
                uv3: [0.0; 2],
                flow0: None,
                flow1: None,
                normal1: None,
                bitangent1: None,
                color1: None,
                blend_weights: None,
                blend_indices: None,
            }],
            indices: vec![0, 0, 0],
        };

        // Build Set-kind IMC with 1 subset: top (slot 1) attribute_mask = 0b0011 (bits 0,1 on; bit 2 off).
        let mut imc_bytes = vec![1, 0, 0x1F, 0x00];
        for _subset in 0..=1 {
            for slot in 0..5 {
                let mask: u16 = if slot == 1 { 0x0003 } else { 0x03FF };
                imc_bytes.push(1); // material_set
                imc_bytes.push(0); // decal
                imc_bytes.extend_from_slice(&mask.to_le_bytes());
                imc_bytes.push(0); // vfx
                imc_bytes.push(0); // animation
            }
        }
        let mut files = HashMap::new();
        files.insert("chara/equipment/e0160/e0160.imc".to_string(), imc_bytes);
        let mut source = crate::assets::resource::MemoryResource::new(files);

        let mut data = crate::scene::empty_model_data();
        data.meshes = vec![
            mesh("chara/equipment/e0160/model/c0101e0160_top.mdl#part-0-submesh-0", "/mt_c0101e0160_top_a.mtrl", 0, 0.2),
            mesh("chara/equipment/e0160/model/c0101e0160_top.mdl#part-0-submesh-1", "/mt_c0101e0160_top_a.mtrl", 0b0010, 0.5),
            mesh("chara/equipment/e0160/model/c0101e0160_top.mdl#part-0-submesh-2", "/mt_c0101e0160_top_a.mtrl", 0b0100, 0.9),
            mesh("chara/equipment/e0160/model/c0101e0160_top.mdl#part-1-submesh-0", "/mt_c0101b0001_a.mtrl", 0, 0.02),
        ];

        let mut mounts = WeaponVfxAttachments::default();
        apply_equipment_standalone_visibility(
            &mut source,
            &mut data,
            PackedEquipmentModelId::from_raw((1 << 16) | 160),
            None,
            &mut mounts,
        );
        let remaining: Vec<&str> = data.meshes.iter().map(|m| m.path.as_str()).collect();
        assert_eq!(
            remaining,
            vec![
                "chara/equipment/e0160/model/c0101e0160_top.mdl#part-0-submesh-0",
                "chara/equipment/e0160/model/c0101e0160_top.mdl#part-0-submesh-1",
            ]
        );
        assert!((data.bounds.max[0] - 0.5).abs() < 1e-6);

        // Pure bare-body items (only b0001 meshes) keep their geometry instead of emptying.
        let mut bare_only = crate::scene::empty_model_data();
        bare_only.meshes = vec![mesh(
            "chara/equipment/e0000/model/c0101e0000_glv.mdl",
            "/mt_c0101b0001_a.mtrl",
            0,
            0.3,
        )];
        apply_equipment_standalone_visibility(
            &mut source,
            &mut bare_only,
            PackedEquipmentModelId::from_raw(0),
            None,
            &mut mounts,
        );
        assert_eq!(bare_only.meshes.len(), 1);
    }
}
