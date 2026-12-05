//! CPU loading and scene assembly for standalone models and dressed chocobos.
use anyhow::{Context, Result};
use crate::assets::{
    CharaModelKind, CharaModelLoadRequest, CharaModelType, EquipmentModelLoadRequest,
    FurnitureModelKind, FurnitureModelLoadRequest, ModelAnimationSet, ModelSkeleton,
    PackedCharaModelId, PackedEquipmentModelId,
    WeaponModelLoadRequest, WeaponVfxAttachments, load_animation_set_from_pap_bytes,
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
    pub(super) mounts: WeaponVfxAttachments,
    pub(super) motion: Option<StandaloneMotion>,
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

impl StandaloneMotion {
    pub(crate) fn load(sk: &ModelSkeleton, pap: &[u8], record: &str) -> Result<Self> {
        let mut m = Self {
            animations: load_animation_set_from_pap_bytes(pap, sk)?,
            pap_id: crate::assets::AssetId::from_content(pap),
            record: 0,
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
    #[cfg(all(target_arch = "wasm32", feature = "assembly-audit"))]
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

/// Filter standalone equipment submeshes by IMC variant bits while keeping
/// default-visible cross-slot parts (`atr_ude`/`atr_hij`/`atr_nek`/`atr_tls`),
/// and strip embedded bare-body skin filler (`b0001`) when garment meshes exist.
async fn apply_equipment_standalone_visibility<R: AsyncResource>(
    source: &R,
    data: &mut crate::assets::LoadedModel,
    primary: PackedEquipmentModelId,
    secondary: Option<PackedEquipmentModelId>,
    mounts: &mut WeaponVfxAttachments,
) {
    let mut masks = HashMap::new();
    for mesh in &data.meshes {
        let required = mesh
            .submesh
            .as_ref()
            .map_or(0, |submesh| submesh.attribute_index_mask);
        if required == 0 { continue; }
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
        if let std::collections::hash_map::Entry::Vacant(entry) = masks.entry(mdl.to_owned()) {
            let enabled = match super::item_vfx::equipment_attribute_mask(source, mdl, variant).await {
                Ok(Some(mask)) => mask,
                Ok(None) => u32::MAX,
                Err(error) => {
                    mounts.diagnostics.push(format!("{mdl}: {error:#}"));
                    u32::MAX
                }
            };
            entry.insert(enabled);
        }
    }
    retain_visible_meshes(&mut data.meshes, &masks);

    let is_embedded_body_skin =
        |mesh: &crate::assets::ModelMesh| mesh.material_name.contains("b0001");
    if data.meshes.iter().any(|mesh| !is_embedded_body_skin(mesh)) {
        data.meshes.retain(|mesh| !is_embedded_body_skin(mesh));
    }
    data.bounds = crate::assets::calculate_model_bounds(&data.meshes);
}

pub(super) async fn weapon_attribute_options<R: AsyncResource>(
    source: &R,
    data: &crate::assets::LoadedModel,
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
        match source.read(&path).await {
            Ok(bytes) => {
                let imc = crate::assets::ImcFile::parse(&bytes)?;
                if let Some(entry) = imc.subset_for_variant(data.model_main.variant_id).first() {
                    return Ok(opts.with_enabled_attribute_mask(u32::from(entry.attribute_mask())));
                }
            }
            Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(opts)
}

/// Attribute bits are local to each MDL's IMC slot, not the combined instance.
async fn apply_chara_attributes<R: AsyncResource>(
    source: &R,
    data: &mut crate::assets::LoadedModel,
    variant: u16,
    mounts: &mut WeaponVfxAttachments,
) {
    let mut masks = HashMap::new();
    for mesh in &data.meshes {
        let required = mesh
            .submesh
            .as_ref()
            .map_or(0, |submesh| submesh.attribute_index_mask);
        if required == 0 { continue; }
        let mdl = mesh
            .path
            .split_once('#')
            .map_or(mesh.path.as_str(), |(path, _)| path);
        if let std::collections::hash_map::Entry::Vacant(entry) = masks.entry(mdl.to_owned()) {
            let enabled = super::item_vfx::chara_attribute_mask(source, mdl, variant).await.unwrap_or_else(|error| {
                mounts.diagnostics.push(format!("{mdl}: {error:#}"));
                0
            });
            entry.insert(enabled);
        }
    }
    retain_visible_meshes(&mut data.meshes, &masks);
}

fn retain_visible_meshes(meshes: &mut Vec<crate::assets::ModelMesh>, masks: &HashMap<String, u32>) {
    meshes.retain(|mesh| {
        let mdl = mesh.path.split('#').next().unwrap_or(&mesh.path);
        let required = mesh.submesh.as_ref().map_or(0, |s| s.attribute_index_mask);
        required & !masks.get(mdl).copied().unwrap_or(u32::MAX) == 0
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

impl TryFrom<crate::scene::protocol::ObjectAssetSpec> for StandaloneSpec {
    type Error = anyhow::Error;

    fn try_from(spec: crate::scene::protocol::ObjectAssetSpec) -> anyhow::Result<Self> {
        use crate::scene::protocol::{FurnitureKindSpec, ObjectAssetSpec};
        Ok(match spec {
            ObjectAssetSpec::Equipment { race_id, piece } => Self::Equipment {
                model_main: piece.model_main,
                model_sub: piece.model_sub,
                equip_slot_category: piece.equip_slot_category,
                race_id: race_id.unwrap_or_else(default_race_id),
                stain_ids: piece.stain_ids.unwrap_or_default(),
                item_id: piece.item_id.unwrap_or(0),
            },
            ObjectAssetSpec::Weapon {
                model_main,
                model_sub,
                stain_ids,
                item_id,
            } => Self::Weapon {
                model_main,
                model_sub,
                stain_ids: stain_ids.unwrap_or_default(),
                item_id: item_id.unwrap_or(0),
            },
            ObjectAssetSpec::Chara {
                model_id,
                base_id,
                variant_id,
                chara_kind,
                is_demihuman,
            } => Self::Chara {
                chara_kind: chara_kind.unwrap_or_default(),
                model_id,
                base_id,
                variant_id: variant_id.unwrap_or_else(default_one),
                is_demihuman: is_demihuman.unwrap_or(false),
            },
            ObjectAssetSpec::Furniture {
                model_key,
                furniture_kind,
            } => Self::Furniture {
                furniture_kind: match furniture_kind {
                    Some(FurnitureKindSpec::Indoor) => "indoor".to_owned(),
                    Some(FurnitureKindSpec::Outdoor) => "outdoor".to_owned(),
                    None => String::new(),
                },
                model_key: u16::try_from(model_key)
                    .map_err(|_| anyhow::anyhow!("furniture modelKey out of u16 range: {model_key}"))?,
            },
            ObjectAssetSpec::Chocobo {
                head_id,
                body_id,
                feet_id,
                head_variant,
                body_variant,
                feet_variant,
            } => Self::Chocobo {
                head_id: head_id.unwrap_or_else(default_one),
                body_id: body_id.unwrap_or_else(default_one),
                feet_id: feet_id.unwrap_or_else(default_one),
                head_variant: head_variant.unwrap_or_else(default_one),
                body_variant: body_variant.unwrap_or_else(default_one),
                feet_variant: feet_variant.unwrap_or_else(default_one),
            },
        })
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
            apply_equipment_standalone_visibility(
                source,
                &mut data,
                req.primary_model(),
                req.secondary_model(),
                &mut mounts,
            ).await;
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
            let data = crate::assets::load_weapon_model_from_async_resource(source, &req).await?;
            let path = crate::assets::weapon_skeleton_path(data.model_main.model_id);
            let sk = match source.read(&path).await {
                Ok(b) => Some(crate::assets::load_skeleton_from_sklb_bytes(&b)?),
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
            merge_mounts(
                &mut mounts,
                crate::assets::load_weapon_vfx_attachments_from_async_resource(source, &data).await,
            );
            if let Some(skeleton) = &sk {
                let mut points = Vec::new();
                for path in data.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
                    points.extend(super::pose::mdl_points(&source.read(path).await?)?);
                }
                damage_circle = Some(super::damage_circle::StandaloneBindGeometry::load(
                    source, &data.loaded_paths, skeleton, points,
                ).await?);
            }
            let weapon_opts = weapon_attribute_options(source, &data, opts).await?;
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
            apply_chara_attributes(source, &mut data, req.model.variant_id, &mut mounts).await;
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
            let data = crate::assets::load_furniture_model_from_async_resource(source, &req).await?;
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
                let filtered = SlotFilter {
                    inner: source,
                    allow_suffix: suffix,
                };
                match crate::assets::load_chara_model_with_skeleton_from_async_resource(&filtered, &req).await
                {
                    Ok((mut data, skeleton)) => {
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
                        apply_chara_attributes(source, &mut data, variant_id, &mut mounts).await;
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
    pub fn add_object<R: Resource>(
        &mut self,
        assets: &mut crate::assets::Assets,
        entity: super::EntitySpec,
        source: &mut R,
        object: &StandaloneSpec,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<super::InstanceId, super::SceneError> {
        crate::assets::resource::block_on_ready(self.add_object_async(assets, entity, &crate::assets::SyncResource::new(source), object, animation))
    }

    pub async fn add_object_async<R: AsyncResource>(
        &mut self,
        assets: &mut crate::assets::Assets,
        mut entity: super::EntitySpec,
        source: &R,
        object: &StandaloneSpec,
        animation: Option<&StandaloneAnimation>,
    ) -> Result<super::InstanceId, super::SceneError> {
        let prepared = prepare_object(source, object, animation, |model, options, skeleton| {
            let (model, diagnostics) = assets.insert_loaded_model(model);
            let skeleton = skeleton.map(|sk| assets.intern_skeleton(sk.clone()));
            (model, options, skeleton, diagnostics)
        }).await.map_err(|e| crate::assets::AssetError::Load { kind: "object", reason: format!("{e:#}") })?;
        let mut pieces = prepared.instances.into_iter();
        let (model, options, skeleton, mut diagnostics) = pieces.next().expect("object loader produced a model");
        entity.model = model;
        entity.prepared_options = options;
        entity.skeleton = skeleton;
        if let Some(motion) = prepared.motion {
            entity.animation = Some(motion.into_binding(assets, skeleton.expect("animated object has a skeleton")));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_equipment_visibility_applies_imc_and_strips_embedded_skin() {
        let mesh = |path: &str, mat: &str, mask: u32, x: f32| crate::assets::ModelMesh {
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
            vertices: vec![crate::assets::ModelVertex {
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
        crate::assets::resource::block_on_ready(apply_equipment_standalone_visibility(
            &crate::assets::SyncResource::new(&mut source),
            &mut data,
            PackedEquipmentModelId::from_raw((1 << 16) | 160),
            None,
            &mut mounts,
        ));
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
        crate::assets::resource::block_on_ready(apply_equipment_standalone_visibility(
            &crate::assets::SyncResource::new(&mut source),
            &mut bare_only,
            PackedEquipmentModelId::from_raw(0),
            None,
            &mut mounts,
        ));
        assert_eq!(bare_only.meshes.len(), 1);
    }
}
