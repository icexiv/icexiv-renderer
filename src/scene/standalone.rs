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

pub(super) struct StandaloneMotion {
    skeleton: ModelSkeleton,
    animations: ModelAnimationSet,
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
        let (instances, mounts, motion) =
            Self::prepare_object(source, spec, animation, self.host_tick, |data, opts, sk| {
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
                ctx.create_model_with_skeleton(data, opts, sk)
            })?;
        self.actor_anchor = None;
        self.standalone_anchors = anchors;
        self.standalone = instances;
        self.standalone_motion = motion;
        self.set_standalone_mounts(mounts);
        self.sample_standalone_motion(true)
    }

    pub(super) fn prepare_object<R: Resource + Clone, T>(
        source: &mut R,
        spec: &StandaloneSpec,
        animation: Option<&StandaloneAnimation>,
        host_tick: u64,
        mut prepare: impl FnMut(
            &crate::assets::WeaponModelData,
            PreparedModelOptions,
            Option<&ModelSkeleton>,
        ) -> T,
    ) -> Result<(Vec<T>, WeaponVfxAttachments, Option<StandaloneMotion>)> {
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
                instances.push(prepare(&data, opts, sk.as_ref()));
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
                let data = crate::assets::load_equipment_model_from_resource(source, &req)?;
                let variant = PackedEquipmentModelId::from_raw(req.model_main).variant_id;
                merge_mounts(
                    &mut mounts,
                    super::item_vfx::load_equipment_attachments_from_resource(
                        source,
                        &data.loaded_paths,
                        variant,
                        None,
                    ),
                );
                instances.push(prepare(&data, opts, None));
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
                merge_mounts(
                    &mut mounts,
                    super::item_vfx::load_weapon_attachments_from_resource(source, &data),
                );
                instances.push(prepare(&data, opts, sk.as_ref()));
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
                merge_mounts(
                    &mut mounts,
                    super::item_vfx::load_chara_attachments_from_resource(
                        source,
                        &data.loaded_paths,
                        req.model.variant_id,
                        skeleton.as_ref(),
                    ),
                );
                apply_chara_attributes(source, &mut data, req.model.variant_id, &mut mounts);
                instances.push(prepare(
                    &data,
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
                instances.push(prepare(&data, opts, None));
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
                                &data,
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
            }
        }
        Ok((instances, mounts, motion))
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
            .map(|motion| motion.time_at(self.host_tick))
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
        motion.origin_tick = self.host_tick;
        self.sample_standalone_motion(true)
    }

    pub(super) fn sample_standalone_motion(&mut self, force: bool) -> Result<()> {
        let Some(motion) = self.standalone_motion.as_mut() else {
            return Ok(());
        };
        if !force && motion.last_tick == Some(self.host_tick) {
            return Ok(());
        }
        motion.pose = sample_animation_pose(
            &motion.animations,
            motion.record,
            (motion.time_at(self.host_tick) * 1000.) as f32,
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
        motion.last_tick = Some(self.host_tick);
        Ok(())
    }

    pub fn clear_standalone(&mut self) {
        self.actor_anchor = None;
        self.standalone_anchors.clear();
        self.standalone.clear();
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
}
