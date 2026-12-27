//! CPU loading and scene assembly for standalone models and dressed chocobos.
use anyhow::{Context, Result};
use crate::assets::{
    CharaModelKind, CharaModelLoadRequest, CharaModelType, EquipmentModelLoadRequest,
    FurnitureModelKind, FurnitureModelLoadRequest, ModelAnimationSet, ModelSkeleton,
    PackedCharaModelId, PackedEquipmentModelId,
    ModelLoadRequest, ModelVfxAttachments, load_animation_set_from_pap_bytes,
};
use crate::assets::{AsyncResource, Resource};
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
    pub(super) mounts: ModelVfxAttachments,
    pub(super) motion: Option<StandaloneMotion>,
    pub(super) bind_points: Vec<crate::assets::avfx::VfxBindPoint>,
    pub(super) damage_circle: Option<super::damage_circle::StandaloneBindGeometry>,
    pub(super) collision: Option<crate::assets::furniture::collision::CollisionMesh>,
}

pub(super) struct StandaloneMotion {
    animations: ModelAnimationSet,
    pap_id: crate::assets::AssetId,
    record: usize,
}

fn playable_duration(ms: f32) -> Option<f64> {
    (ms.is_finite() && ms > 0.).then_some(f64::from(ms) / 1000.)
}

const AUTO_RECORD_PRIORITY: &[&str] = &[
    "cbnm_id0",
    "cbbm_id0",
    "cblm_id0",
    "cbnm_fmt_id0",
];

fn select_auto_record(animations: &[crate::assets::ModelAnimation]) -> Result<usize> {
    let is_playable =
        |a: &crate::assets::ModelAnimation| playable_duration(a.duration_ms).is_some();
    for preferred in AUTO_RECORD_PRIORITY {
        if let Some(index) = animations
            .iter()
            .position(|a| a.name == *preferred && is_playable(a))
        {
            return Ok(index);
        }
    }
    animations
        .iter()
        .position(|a| a.name.contains("_id0") && is_playable(a))
        .or_else(|| animations.iter().position(is_playable))
        .ok_or_else(|| anyhow::anyhow!("PAP contains no playable animation clips"))
}

impl StandaloneMotion {
    pub(crate) fn load(sk: &ModelSkeleton, pap: &[u8], record: &str) -> Result<Self> {
        let mut m = Self {
            animations: load_animation_set_from_pap_bytes(pap, sk)?,
            pap_id: crate::assets::AssetId::from_content(pap),
            record: 0,
        };
        m.record = if record.is_empty() || record == "auto" {
            select_auto_record(&m.animations.animations)?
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
    #[cfg(all(not(target_arch = "wasm32"), feature = "assembly-audit"))]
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
    fn find_record(&self, name: &str) -> Result<usize> {
        self.animations
            .animations
            .iter()
            .position(|clip| clip.name == name && playable_duration(clip.duration_ms).is_some())
            .with_context(|| format!("standalone PAP has no playable record {name}"))
    }

    pub(in crate::scene) fn into_binding(
        self,
        assets: &mut crate::assets::Assets,
        skeleton: crate::assets::AssetId,
    ) -> super::AnimationBinding {
        let mut key = Vec::from(self.pap_id.0);
        key.extend(skeleton.0);
        let animations = assets.insert_animations(
            crate::assets::AssetId::from_content(&key),
            self.animations,
        );
        super::AnimationBinding { animations, record: self.record, offset: 0., looping: true }
    }
}

/// Collect sorted mesh indices whose submesh carries any of the requested attribute names.
pub(crate) fn hidden_mesh_indices_for_attributes(
    meshes: &[crate::assets::ModelMesh],
    attributes: &[String],
) -> Vec<usize> {
    if attributes.is_empty() {
        return Vec::new();
    }
    meshes
        .iter()
        .enumerate()
        .filter_map(|(index, mesh)| {
            mesh.submesh
                .as_ref()
                .is_some_and(|submesh| {
                    submesh
                        .attribute_names
                        .iter()
                        .any(|attr| attributes.iter().any(|hidden| hidden == attr))
                })
                .then_some(index)
        })
        .collect()
}

/// Filter standalone equipment submeshes by IMC variant attribute names
/// (`atr_{slot}v_{a..j}` mapped to bits `0..=9`), keeping non-variant
/// attributes (`atr_lod`, `atr_ude`, `atr_hij`, `atr_arm`, etc.) visible,
/// and strip embedded bare-body skin filler (`b0001`) when garment meshes exist.
fn apply_equipment_standalone_visibility(data: &mut crate::assets::LoadedModel) {
    data.meshes.retain(|mesh| {
        let Some(submesh) = &mesh.submesh else { return true };
        submesh.is_visible_for_imc(submesh.imc_attribute_mask)
    });
    let is_embedded_body_skin =
        |mesh: &crate::assets::ModelMesh| mesh.material_name.contains("b0001");
    if data.meshes.iter().any(|mesh| !is_embedded_body_skin(mesh)) {
        data.meshes.retain(|mesh| !is_embedded_body_skin(mesh));
    }
    data.bounds = crate::assets::calculate_model_bounds(&data.meshes);
}

/// Merge one owner load result into the standalone scene's resident mounts.
fn merge_mounts(
    mounts: &mut ModelVfxAttachments,
    result: anyhow::Result<Option<ModelVfxAttachments>>,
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
        #[serde(default = "default_true")]
        resident: bool,
        #[serde(default)]
        hidden_attributes: Vec<String>,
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
fn default_true() -> bool {
    true
}

impl StandaloneSpec {
    /// Load this standalone recipe into a unified [`EntityBundle`](super::EntityBundle).
    pub fn load<R: Resource>(
        &self,
        source: &mut R,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<super::EntityBundle> {
        super::EntityBundle::load_standalone(source, self, animation)
    }

    /// Asynchronously load this standalone recipe into a unified [`EntityBundle`](super::EntityBundle).
    pub async fn load_async<R: AsyncResource>(
        &self,
        source: &R,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<super::EntityBundle> {
        super::EntityBundle::load_standalone_async(source, self, animation).await
    }
}

/// Restrict a demihuman slot to matching MDLs while preserving batched I/O for shared resources.
struct SlotFilter<'a, R> {
    inner: &'a R,
    allow_suffix: &'static str,
}

impl<R> SlotFilter<'_, R> {
    fn allows(&self, path: &str) -> bool {
        !path.ends_with(".mdl") || path.ends_with(self.allow_suffix)
    }
}

impl<R: AsyncResource> AsyncResource for SlotFilter<'_, R> {
    async fn read(&self, path: &str) -> crate::assets::resource::Result<Vec<u8>> {
        if !self.allows(path) {
            return Err(crate::assets::ResourceError::FileNotFound {
                path: path.to_owned(),
            });
        }
        self.inner.read(path).await
    }

    async fn read_batch(
        &self,
        requests: &[crate::assets::AssetRequest],
    ) -> Vec<crate::assets::resource::Result<crate::assets::AssetResponse>> {
        let allowed: Vec<_> = requests
            .iter()
            .filter(|r| self.allows(&r.path))
            .cloned()
            .collect();
        let mut responses = self.inner.read_batch(&allowed).await.into_iter();
        requests
            .iter()
            .map(|r| {
                if self.allows(&r.path) {
                    responses.next().unwrap_or_else(|| {
                        Err(crate::assets::ResourceError::Other(format!(
                            "missing batch response for {}",
                            r.path
                        )))
                    })
                } else if r.optional {
                    Ok(crate::assets::AssetResponse::NotFound)
                } else {
                    Err(crate::assets::ResourceError::FileNotFound {
                        path: r.path.clone(),
                    })
                }
            })
            .collect()
    }

    async fn exists(&self, path: &str) -> crate::assets::resource::Result<bool> {
        if self.allows(path) {
            self.inner.exists(path).await
        } else {
            Ok(false)
        }
    }

    fn platform(&self) -> crate::assets::Platform {
        self.inner.platform()
    }

    #[cfg(feature = "assembly-audit")]
    fn assembly_choice(
        &self,
        layer: &str,
        requested: &str,
        selected: Option<&str>,
        candidate: Option<usize>,
    ) {
        if layer != "mdl" || self.allows(requested) {
            self.inner
                .assembly_choice(layer, requested, selected, candidate);
        }
    }
}

pub(super) async fn prepare_object<R: AsyncResource, T>(
    source: &R,
    spec: &StandaloneSpec,
    animation: Option<&StandaloneAnimation>,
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
    let mut mounts = ModelVfxAttachments::default();
    let mut motion = None;
    let mut collision = None;
    let mut bind_points = Vec::new();
    let mut damage_circle = None;
    match spec {
        StandaloneSpec::Mesh {
            model,
            materials,
            variant,
            sklb,
        } => {
            let data =
                crate::assets::load_exact_model_from_async_resource(source, model.clone(), materials.clone(), *variant).await?;
            let sk = if let Some(path) = sklb {
                Some(crate::assets::load_skeleton_from_sklb_bytes(&source.read(path).await?)?)
            } else { None };
            if let Some(a) = animation {
                motion = Some(StandaloneMotion::load(
                    sk.as_ref().context("animated mesh needs sklb")?,
                    &source.read(&a.pap).await?,
                    &a.record,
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
            let mut data = crate::assets::load_equipment_model_from_async_resource(source, &req).await?;
            let variant = PackedEquipmentModelId::from_raw(req.model_main).variant_id;
            mounts.model_skin_targets.body.extend(data.loaded_paths.iter().filter(|path| path.ends_with(".mdl")).cloned());
            merge_mounts(
                &mut mounts,
                super::item_vfx::load_equipment_attachments_from_async_resource(
                    source,
                    &data.loaded_paths,
                    variant,
                    None,
                ).await,
            );
            apply_equipment_standalone_visibility(&mut data);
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
            resident,
            hidden_attributes,
        } => {
            let req = ModelLoadRequest {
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
            let data = crate::assets::load_weapon_model_from_async_resource(source, &req).await?;
            let path = crate::assets::weapon_skeleton_path(data.model_main.model_id);
            let sk = match source.read(&path).await {
                Ok(b) => Some(crate::assets::load_skeleton_from_sklb_bytes(&b).with_context(|| path.clone())?),
                Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => None,
                Err(e) => return Err(e.into()),
            };
            if let Some(a) = animation {
                motion = Some(StandaloneMotion::load(
                    sk.as_ref().context("weapon animation needs SKLB")?,
                    &source.read(&a.pap).await?,
                    &a.record,
                )?);
            }
            mounts.model_skin_targets = crate::assets::loaded_weapon_aura_targets(&data)?;
            if *resident {
                merge_mounts(
                    &mut mounts,
                    crate::assets::load_weapon_vfx_attachments_from_async_resource(source, &data)
                        .await,
                );
                super::item_vfx::refine_attachments(&mut mounts);
            }
            for path in data.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
                bind_points.extend(super::pose::mdl_points(&source.read(path).await?)?);
            }
            if let Some(skeleton) = &sk {
                damage_circle = Some(
                    super::damage_circle::StandaloneBindGeometry::load(
                        source,
                        &data.loaded_paths,
                        skeleton,
                        std::mem::take(&mut bind_points),
                    )
                    .await?,
                );
            }
            let mut weapon_opts = opts;
            let hidden = hidden_mesh_indices_for_attributes(&data.meshes, hidden_attributes);
            if !hidden.is_empty() {
                weapon_opts = weapon_opts.with_hidden_mesh_indices(hidden);
            }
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
                    variant_id: *variant_id,
                    chara_type,
                },
            };
            let (data, skeleton) =
                crate::assets::load_chara_model_with_skeleton_from_async_resource(source, &req).await?;
            if let Some(animation) = animation {
                let skeleton = skeleton
                    .as_ref()
                    .context("standalone animation needs the model's base SKLB")?;
                let pap = source
                    .read(&animation.pap).await
                    .with_context(|| format!("missing standalone PAP {}", animation.pap))?;
                motion = Some(StandaloneMotion::load(
                    skeleton,
                    &pap,
                    &animation.record,
                )?);
            }
            mounts.model_skin_targets.body.extend(data.loaded_paths.iter().filter(|path| path.ends_with(".mdl")).cloned());
            merge_mounts(
                &mut mounts,
                super::item_vfx::load_chara_attachments_from_async_resource(
                    source,
                    &data.loaded_paths,
                    req.model.variant_id,
                    skeleton.as_ref(),
                ).await,
            );
            if let Some(skeleton) = &skeleton {
                let points = super::item_vfx::chara_action_bind_points(source, &mut mounts, req.model.variant_id).await;
                damage_circle = Some(super::damage_circle::StandaloneBindGeometry::load(
                    source, &data.loaded_paths, skeleton, points,
                ).await?);
            }
            instances.push(prepare(
                data,
                opts,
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
            let (data, sgb_assets) =
                crate::assets::loaders::load_furniture_model_with_sgb_from_async_resource(
                    source, &req,
                )
                .await?;
            let primary_model_path = data
                .meshes
                .first()
                .map(|mesh| {
                    mesh.path
                        .split_once('#')
                        .map_or(mesh.path.as_str(), |(path, _)| path)
                })
                .or_else(|| {
                    data.loaded_paths
                        .iter()
                        .find(|path| path.ends_with(".mdl"))
                        .map(String::as_str)
                })
                .unwrap_or_default();
            if !sgb_assets.vfx_instances.is_empty() && !primary_model_path.is_empty() {
                merge_mounts(
                    &mut mounts,
                    super::item_vfx::load_furniture_vfx_instances_from_async_resource(
                        source,
                        &sgb_assets.vfx_instances,
                        primary_model_path,
                    )
                    .await,
                );
            }
            collision = crate::assets::furniture::collision::load_collision_async(
                source,
                &req.sgb_path(),
                &mut mounts.diagnostics,
            ).await;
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
                ("_met.mdl", (*head_id).max(1), *head_variant),
                ("_top.mdl", (*body_id).max(1), *body_variant),
                ("_sho.mdl", (*feet_id).max(1), *feet_variant),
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
                let filtered = SlotFilter {
                    inner: source,
                    allow_suffix: suffix,
                };
                match crate::assets::load_chara_model_with_skeleton_from_async_resource(&filtered, &req).await
                {
                    Ok((data, skeleton)) => {
                        mounts.model_skin_targets.body.extend(data.loaded_paths.iter().filter(|path| path.ends_with(".mdl")).cloned());
                        merge_mounts(
                            &mut mounts,
                            super::item_vfx::load_chara_attachments_from_async_resource(
                                source,
                                &data.loaded_paths,
                                variant_id,
                                skeleton.as_ref(),
                            ).await,
                        );
                        instances.push(prepare(
                            data,
                            opts.clone(),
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
    Ok(PreparedObject { instances, mounts, motion, bind_points, collision, damage_circle })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_equipment_visibility_applies_imc_and_strips_embedded_skin() {
        let mesh = |path: &str, mat: &str, imc: u16, mask: u32, names: &[&str], x: f32| {
            crate::assets::ModelMesh {
                lod: Default::default(),
                path: path.into(),
                part_index: 0,
                mesh_category: Some("normal".into()),
                submesh: Some(crate::assets::ModelSubmeshInfo {
                    index: 0,
                    table_index: 0,
                    imc_attribute_mask: Some(imc),
                    attribute_index_mask: mask,
                    attribute_index_mask_hex: format!("0x{mask:08X}"),
                    attribute_names: names.iter().map(|n| (*n).into()).collect(),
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
                vertices: vec![crate::assets::ModelVertex {
                    position: [x, 1.0, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    bitangent: [1.0, 0.0, 0.0, 1.0],
                    color: [1.0; 4],
                    uv0: [0.0; 2],
                    uv1: [0.0; 2],
                    uv2: [0.0; 2],
                    uv3: [0.0; 2],
                    texcoord2: None,
                    texcoord5: None,
                    flow0: None,
                    flow1: None,
                    normal1: None,
                    bitangent1: None,
                    color1: None,
                    blend_weights: None,
                    blend_indices: None,
                }],
                indices: vec![0, 0, 0],
            }
        };

        // Mirrors #30690 (e0672_top subset 2, IMC 0x3FE = hide atr_tv_a, show atr_tv_b):
        // MDL local bits are [0: atr_lod, 1: atr_tv_a, 2: atr_ude, 3: atr_tv_b].
        let mut data = crate::scene::empty_model_data();
        data.meshes = vec![
            mesh("chara/equipment/e0672/model/c0101e0672_top.mdl#part-0-submesh-0", "/mt_c0101e0672_top_a.mtrl", 0x3FE, 0, &[], 0.2),
            mesh("chara/equipment/e0672/model/c0101e0672_top.mdl#part-0-submesh-1", "/mt_c0101e0672_top_a.mtrl", 0x3FE, 0b0001, &["atr_lod"], 0.4),
            mesh("chara/equipment/e0672/model/c0101e0672_top.mdl#part-0-submesh-2", "/mt_c0101e0672_top_a.mtrl", 0x3FE, 0b0010, &["atr_tv_a"], 0.9),
            mesh("chara/equipment/e0672/model/c0101e0672_top.mdl#part-0-submesh-3", "/mt_c0101e0672_top_a.mtrl", 0x3FE, 0b1101, &["atr_lod", "atr_ude", "atr_tv_b"], 0.5),
            mesh("chara/equipment/e0672/model/c0101e0672_top.mdl#part-1-submesh-0", "/mt_c0101b0001_a.mtrl", 0x3FE, 0, &[], 0.02),
        ];

        apply_equipment_standalone_visibility(&mut data);
        let remaining: Vec<&str> = data.meshes.iter().map(|m| m.path.as_str()).collect();
        assert_eq!(
            remaining,
            vec![
                "chara/equipment/e0672/model/c0101e0672_top.mdl#part-0-submesh-0",
                "chara/equipment/e0672/model/c0101e0672_top.mdl#part-0-submesh-1",
                "chara/equipment/e0672/model/c0101e0672_top.mdl#part-0-submesh-3",
            ]
        );
        assert!((data.bounds.max[0] - 0.5).abs() < 1e-6);

        // Glove IMC is zero. Non-variant cuff (`atr_arm`) stays visible, while
        // a variant attribute (`atr_gv_a`) on the same submesh hides that submesh.
        let path = "chara/equipment/e0160/model/c0101e0160_glv.mdl";
        let cuff = mesh(path, "/mt_c0101e0160_glv_a.mtrl", 0, 4, &["atr_arm"], 0.4);
        let gated = mesh(path, "/mt_c0101e0160_glv_a.mtrl", 0, 12, &["atr_arm", "atr_gv_a"], 0.4);
        data.meshes = vec![gated, cuff];
        apply_equipment_standalone_visibility(&mut data);
        assert_eq!(data.meshes.len(), 1);
        assert_eq!(data.meshes[0].submesh.as_ref().unwrap().attribute_index_mask, 4);

        // Pure bare-body items (only b0001 meshes) keep their geometry instead of emptying.
        let mut bare_only = crate::scene::empty_model_data();
        bare_only.meshes = vec![mesh(
            "chara/equipment/e0000/model/c0101e0000_glv.mdl",
            "/mt_c0101b0001_a.mtrl",
            0,
            0,
            &[],
            0.3,
        )];
        apply_equipment_standalone_visibility(&mut bare_only);
        assert_eq!(bare_only.meshes.len(), 1);
    }

    #[test]
    fn hidden_mesh_indices_for_attributes_selects_only_matching_submeshes() {
        let make_mesh = |names: &[&str]| crate::assets::ModelMesh {
            lod: Default::default(),
            path: "bow.mdl".into(),
            part_index: 0,
            mesh_category: Some("normal".into()),
            submesh: (!names.is_empty()).then(|| crate::assets::ModelSubmeshInfo {
                index: 0,
                table_index: 0,
                imc_attribute_mask: None,
                attribute_index_mask: 0,
                attribute_index_mask_hex: "0x00000000".into(),
                attribute_names: names.iter().map(|n| (*n).into()).collect(),
                bone_start_index: 0,
                bone_count: 0,
            }),
            shape_influences: Vec::new(),
            shape_targets: Vec::new(),
            material_index: 0,
            material_slot: 0,
            material_name: "/mt_bow.mtrl".into(),
            color: [1.0; 3],
            bone_table: None,
            vertices: Vec::new(),
            indices: Vec::new(),
        };
        let meshes = vec![
            make_mesh(&[]),
            make_mesh(&["atr_arrow"]),
            make_mesh(&["atr_lod"]),
            make_mesh(&["atr_arrow", "atr_extra"]),
        ];
        assert_eq!(
            hidden_mesh_indices_for_attributes(&meshes, &["atr_arrow".into()]),
            vec![1, 3]
        );
        assert_eq!(
            hidden_mesh_indices_for_attributes(&meshes, &["atr_missing".into()]),
            Vec::<usize>::new()
        );
        assert_eq!(
            hidden_mesh_indices_for_attributes(&meshes, &[]),
            Vec::<usize>::new()
        );
    }

    #[test]
    fn select_auto_record_follows_idle_priority_and_skips_unplayable() {
        let clip = |name: &str, duration_ms: f32| crate::assets::ModelAnimation {
            name: name.into(),
            duration_ms,
        };

        // 1. Prefers cbnm_id0 over cbbm_id0 / cblm_id0 / cbnm_fmt_id0 / generic _id0.
        let clips = vec![
            clip("cbba_add_dmg_f", 500.0),
            clip("cbbm_id0", 1200.0),
            clip("cblm_id0", 1200.0),
            clip("cbnm_fmt_id0", 1200.0),
            clip("cbnm_id0", 1200.0),
        ];
        assert_eq!(select_auto_record(&clips).unwrap(), 4);

        // 2. Falls back to cbbm_id0 (combat idle) when cbnm_id0 is absent or unplayable.
        let clips = vec![
            clip("cbba_add_dmg_f", 500.0),
            clip("cbnm_id0", 0.0),
            clip("cblm_id0", 1200.0),
            clip("cbbm_id0", 1200.0),
        ];
        assert_eq!(select_auto_record(&clips).unwrap(), 3);

        // 3. Falls back to cblm_id0 (ornament idle) when neither cbnm_id0 nor cbbm_id0 is playable.
        let clips = vec![
            clip("cblm_02f_lp0", 800.0),
            clip("cbnm_fmt_id0", 1000.0),
            clip("cblm_id0", 1200.0),
        ];
        assert_eq!(select_auto_record(&clips).unwrap(), 2);

        // 4. Falls back to cbnm_fmt_id0 (e.g. Sunforged mount).
        let clips = vec![
            clip("cbnm_run_lp", 800.0),
            clip("custom_id0", 1000.0),
            clip("cbnm_fmt_id0", 1200.0),
        ];
        assert_eq!(select_auto_record(&clips).unwrap(), 2);

        // 5. Falls back to first playable clip containing `_id0`.
        let clips = vec![
            clip("cbba_add_dmg_f", 500.0),
            clip("broken_id0", 0.0),
            clip("cbnw_id0", 1000.0),
            clip("other_id0", 1000.0),
        ];
        assert_eq!(select_auto_record(&clips).unwrap(), 2);

        // 6. Falls back to first playable clip when no `_id0` clip exists.
        let clips = vec![
            clip("zero_len", 0.0),
            clip("nan_len", f32::NAN),
            clip("cbnm_trn_l_lp", 900.0),
        ];
        assert_eq!(select_auto_record(&clips).unwrap(), 2);

        // 7. Errors when no clip is playable.
        let clips = vec![clip("cbnm_id0", 0.0), clip("cbbm_id0", -1.0)];
        assert!(select_auto_record(&clips).is_err());
    }
}
