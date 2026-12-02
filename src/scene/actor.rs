//! Dressed character and held weapon share one render context, but not a joint palette.
use super::EffectPlayer;
use anyhow::{Context, Result, ensure};
use crate::assets::{
    BoneTransform, DressedCharacterLoadRequest, ModelSkeleton, SkeletonPose, WeaponModelData,
    WeaponVfxAttachments,
};
use glam::{Mat4, Quat};
use crate::render::{ModelInstance, PreparedModelOptions};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
mod est;
mod partial;
use partial::PartialRig;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActorPiece {
    pub model_main: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_sub: Option<String>,
    pub equip_slot_category: u32,
    #[serde(default)]
    pub item_id: u32,
    #[serde(default)]
    pub stain_ids: [u8; 2],
}

#[derive(Serialize, Deserialize)]
pub struct ActorRequest {
    pub customize: [u8; 26],
    #[serde(default)]
    pub equipment: Vec<ActorPiece>,
}
impl ActorRequest {
    pub fn dressed(&self) -> Result<DressedCharacterLoadRequest> {
        ensure!(
            self.equipment.len() <= 16,
            "too many actor equipment pieces"
        );
        let customize =
            crate::assets::CharacterCustomize::from_bytes(&self.customize).map_err(anyhow::Error::msg)?;
        customize.validate().map_err(anyhow::Error::msg)?;
        let equipment = self
            .equipment
            .iter()
            .map(|p| {
                Ok(crate::assets::DressedEquipmentPiece {
                    model_main: p.model_main.parse().context("invalid packed modelMain")?,
                    model_sub: p
                        .model_sub
                        .as_deref()
                        .unwrap_or("0")
                        .parse()
                        .context("invalid packed modelSub")?,
                    item_id: p.item_id,
                    item_name: String::new(),
                    equip_slot_category: p.equip_slot_category,
                    stain_ids: p.stain_ids,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(DressedCharacterLoadRequest::new(customize, "actor").with_equipment(equipment))
    }
}

pub const MAX_FILES: usize = 1024;
pub const MAX_FILE_BYTES: usize = 64 << 20;
pub const MAX_BUNDLE_BYTES: usize = 128 << 20;

pub struct ActorAssets {
    pub model: WeaponModelData,
    pub skeleton: ModelSkeleton,
    pub options: PreparedModelOptions,
    partials: Vec<PartialRig>,
    damage_bounds: super::damage_circle::DamageCircleRig,
    bind_points: Vec<crate::assets::avfx::VfxBindPoint>,
    vfx_mounts: WeaponVfxAttachments,
}

#[inline(never)]
fn appearance_from_resource<R: crate::assets::resource::Resource>(
    source: &mut R,
    customize: &crate::assets::CharacterCustomize,
) -> Option<crate::assets::CharacterAppearanceColors> {
    let bytes = source.read("chara/xls/charamake/human.cmp").ok()?;
    let cmp = icexiv_data::cmp::Cmp::parse(&bytes).ok()?;
    let palette = crate::assets::character_palette_from_cmp(&cmp);
    let mut appearance = crate::assets::appearance_colors_from_palette(customize, &palette);
    // Use the shader parameter palettes (`skin`, `hair.main`) rather than the
    // darker UI color-picker swatches (`skin_interface`, `hair_interface`).
    let group = customize.palette_group_index();
    if group < 32 {
        let group_base = 18 + group * 5;
        if let Ok(skin) = cmp.palette_color(group_base, usize::from(customize.skintone)) {
            appearance.skin = [
                f32::from(skin[0]) / 255.0,
                f32::from(skin[1]) / 255.0,
                f32::from(skin[2]) / 255.0,
                f32::from(skin[3]) / 255.0,
            ];
        }
        let hair_color_index = (group_base + 1) * 256 + usize::from(customize.hair_tone) * 2;
        if let Ok(hair) = cmp.color(hair_color_index) {
            appearance.main = [
                f32::from(hair[0]) / 255.0,
                f32::from(hair[1]) / 255.0,
                f32::from(hair[2]) / 255.0,
                f32::from(hair[3]) / 255.0,
            ];
        }
    }
    Some(appearance)
}

impl ActorAssets {
    pub fn load<R: crate::assets::resource::Resource>(
        source: &mut R,
        request: &DressedCharacterLoadRequest,
    ) -> Result<Self> {
        let mut slots = HashSet::new();
        for piece in &request.equipment {
            ensure!(
                crate::assets::equipment_slot_info(piece.equip_slot_category).is_some()
                    && slots.insert(piece.equip_slot_category),
                "unsupported or repeated dressed-actor slot {}",
                piece.equip_slot_category
            );
        }
        let resolved;
        let request = if request.appearance.is_none()
            && let Some(appearance) = appearance_from_resource(source, &request.customize)
        {
            resolved = request.clone().with_appearance(appearance);
            &resolved
        } else {
            request
        };
        let (mut data, skeleton) =
            crate::assets::load_dressed_character_with_skeleton_from_resource(source, request)?;
        for piece in &request.equipment {
            ensure!(
                data.equipment_material_ranges
                    .iter()
                    .any(|r| r.item_id == piece.item_id
                        && r.equip_slot_category == piece.equip_slot_category),
                "could not load requested actor equipment {} (slot {})",
                piece.model_main,
                piece.equip_slot_category
            );
        }
        let skeleton = skeleton.context("actor base SKLB not loaded")?;
        let (partials, partials_by_model) = bind_partial_rigs(
            source,
            &mut data.model,
            &skeleton,
            request.customize.race_code(),
        )?;
        let visible = crate::assets::character_enabled_attribute_names(&request.customize, &data.model);
        let mut damage_bounds = super::damage_circle::DamageCircleRig::default();
        let mut next_joint = skeleton.bone_count();
        let partial_offsets: HashMap<_, _> = partials.iter().map(|rig| {
            let offset = next_joint;
            next_joint += rig.skeleton.bone_count();
            (rig.path.as_str(), (offset, &rig.skeleton))
        }).collect();
        let actor_eid = crate::assets::character_skeleton_path(request.customize.race_code())
            .replace("/skl_", "/eid_")
            .replace(".sklb", ".eid");
        let mut bind_points = match source.read(&actor_eid) {
            Ok(raw) => super::eid::points(&raw).with_context(|| actor_eid.clone())?,
            Err(crate::assets::resource::Error::FileNotFound { .. }) => Vec::new(),
            Err(e) => return Err(e.into()),
        };
        let mut seen_points: HashSet<_> = bind_points.iter().map(|p| p.id).collect();
        for path in data.model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")) {
            let bytes = source.read(path)?;
            damage_bounds.append(&bytes, |name| {
                partials_by_model.get(path).into_iter().flatten().find_map(|candidate| {
                    let (offset, rig) = partial_offsets.get(candidate.as_str())?;
                    Some(offset + rig.bone_index(name)?)
                }).or_else(|| skeleton.bone_index(name))
            }).with_context(|| path.clone())?;
            for pt in super::pose::mdl_points(&bytes)? {
                if seen_points.insert(pt.id) {
                    bind_points.push(pt);
                }
            }
        }
        // Resident gear VFX belong to the dressed actor's skeleton/EID, not to
        // the individual equipment MDL. Load each requested piece's IMC variant
        // and merge its mounts into the actor.
        let mut vfx_mounts = WeaponVfxAttachments::default();
        vfx_mounts.model_skin_targets.body.extend(data.model.loaded_paths.iter().filter(|p| p.ends_with(".mdl")).cloned());
        for piece in &request.equipment {
            let Some(slot) = crate::assets::equipment_slot_info(piece.equip_slot_category) else {
                continue;
            };
            let packed = crate::assets::PackedEquipmentModelId::from_raw(piece.model_main);
            if packed.set_id == 0 {
                continue;
            }
            let needle = format!(
                "/{}{:04}/",
                if slot.is_accessory { 'a' } else { 'e' },
                packed.set_id
            );
            let paths: Vec<String> = data
                .model
                .loaded_paths
                .iter()
                .filter(|path| path.ends_with(".mdl") && path.contains(&needle))
                .cloned()
                .collect();
            match super::item_vfx::load_equipment_attachments_with_eid(
                source,
                &paths,
                packed.variant_id,
                Some(&skeleton),
                Some(&actor_eid),
            ) {
                Ok(Some(next)) => {
                    vfx_mounts.attachments.extend(next.attachments);
                    vfx_mounts.diagnostics.extend(next.diagnostics);
                }
                Ok(None) => {}
                Err(error) => vfx_mounts.diagnostics.push(format!("{error:#}")),
            }
        }
        for attachment in &mut vfx_mounts.attachments {
            super::particles::prepare_forward_depth(&mut attachment.data.file);
        }
        Ok(Self {
            model: data.model,
            skeleton,
            partials,
            damage_bounds,
            bind_points,
            vfx_mounts,
            options: PreparedModelOptions::default()
                .with_component_preview_layout(false)
                .with_enabled_attribute_names(visible),
        })
    }

    /// Resident VFX owned by the equipped pieces (read by native acceptance).
    pub fn vfx_mounts(&self) -> &WeaponVfxAttachments {
        &self.vfx_mounts
    }
}

/// Qualify partial bone names by source SKLB. Base-only mesh names remain
/// unchanged, even when a face or hair contains an identically named joint.
fn bind_partial_rigs<R: crate::assets::resource::Resource>(
    source: &mut R,
    model: &mut WeaponModelData,
    base: &ModelSkeleton,
    actor_race: u16,
) -> Result<(Vec<PartialRig>, HashMap<String, Vec<String>>)> {
    let mut cache: HashMap<String, Option<ModelSkeleton>> = HashMap::new();
    let mut templates = est::Templates::default();
    // Viera ear meshes are weighted to the equipped face partial, not a
    // separate "zear" SKLB. Resolve the actual face set through EST.
    let mut face_partial = None;
    for p in &model.loaded_paths {
        if p.ends_with("_fac.mdl")
            && let Some((_, suffix)) = p.split_once("/obj/face/f")
            && let Some(set) = suffix.split('/').next().and_then(|v| v.parse().ok())
        {
            face_partial = templates.lookup(source, "face", actor_race, set)?.flatten();
            break;
        }
    }
    let mut connections = HashMap::new();
    let mut partials_by_model = HashMap::new();
    for mesh in &mut model.meshes {
        let Some(table) = &mut mesh.bone_table else {
            continue;
        };
        let mut used = vec![false; table.bone_names.len()];
        for v in &mesh.vertices {
            if let (Some(w), Some(b)) = (v.blend_weights, v.blend_indices) {
                for i in 0..usize::from(w.count).min(8) {
                    if w.values[i] > 0. {
                        *used
                            .get_mut(usize::from(b.values[i]))
                            .context("actor vertex outside bone palette")? = true;
                    }
                }
            }
        }
        let path = mesh.path.split('#').next().unwrap_or("");
        let mut candidates = Vec::new();
        if let Some(rest) = path.strip_prefix("chara/equipment/e")
            && let Some((set, file)) = rest.split_once("/model/")
            && let Ok(set) = set.parse()
            && let Some(kind @ ("met" | "top")) =
                file.strip_suffix(".mdl").and_then(|s| s.rsplit('_').next())
            && let Some(Some(p)) = templates.lookup(source, kind, actor_race, set)?
        {
            candidates.push(p);
        }
        if let Some((root, rest)) = path.split_once("/obj/")
            && let Some(race) = root.strip_prefix("chara/human/")
        {
            let mut parts = rest.split('/');
            if let (Some(kind @ ("face" | "hair" | "zear" | "tail")), Some(id)) =
                (parts.next(), parts.next())
            {
                if kind == "zear" {
                    candidates.extend(face_partial.clone());
                }
                let id_path = |id: &str| format!("{root}/skeleton/{kind}/{id}/skl_{race}{id}.sklb");
                if let Some(template) = id
                    .get(1..)
                    .and_then(|s| s.parse().ok())
                    .map(|set| templates.lookup(source, kind, actor_race, set))
                    .transpose()?
                    .flatten()
                {
                    candidates.extend(template);
                } else {
                    candidates.push(id_path(id));
                    // Hair model numbers and extra-skeleton numbers may differ.
                    for extra in table.bone_names.iter().flatten().filter_map(|name| {
                        name.strip_prefix("j_ex_").and_then(|s| s.split('_').next())
                    }) {
                        if extra.len() == 5
                            && extra.as_bytes()[0].is_ascii_alphabetic()
                            && extra.bytes().next() == id.bytes().next()
                            && extra[1..].bytes().all(|b| b.is_ascii_digit())
                            && !candidates.contains(&id_path(extra))
                        {
                            candidates.push(id_path(extra));
                        }
                    }
                }
            }
        }
        for p in &candidates {
            if !cache.contains_key(p) {
                let partial = match source.read(p) {
                    Ok(bytes) => {
                        if matches!(bytes.get(..8), Some(b"blks0031" | b"blks1031"))
                            && let Some(index) = bytes.get(16..18)
                        {
                            connections.insert(
                                p.clone(),
                                usize::from(u16::from_le_bytes(index.try_into()?)),
                            );
                        }
                        Some(
                            crate::assets::load_skeleton_from_sklb_bytes(&bytes)
                                .with_context(|| p.clone())?,
                        )
                    }
                    Err(crate::assets::resource::Error::FileNotFound { .. }) => None,
                    Err(e) => return Err(e.into()),
                };
                cache.insert(p.clone(), partial);
            }
        }
        if !candidates.is_empty() {
            let assigned = partials_by_model.entry(path.to_owned()).or_insert_with(Vec::new);
            for candidate in &candidates {
                if !assigned.contains(candidate) {
                    assigned.push(candidate.clone());
                }
            }
        }
        for (slot, name) in table.bone_names.iter_mut().enumerate() {
            if !used[slot] {
                *name = None;
                continue;
            }
            let name = name.as_mut().context("weighted actor joint lacks name")?;
            let mut matches = candidates
                .iter()
                .filter_map(|p| cache[p].as_ref()?.bone_index(name).map(|i| (p, i)));
            if let Some((p, i)) = matches.next() {
                ensure!(
                    matches.next().is_none(),
                    "ambiguous partial rig for {name} in {path}"
                );
                *name = partial::key(p, i);
                continue;
            }
            ensure!(
                base.bone_index(name).is_some(),
                "unsupported weighted actor joint {name} in {path}: matching partial SKLB required"
            );
        }
    }
    let joints: HashSet<_> = model
        .meshes
        .iter()
        .filter_map(|m| m.bone_table.as_ref())
        .flat_map(|t| t.bone_names.iter().flatten())
        .collect();
    ensure!(
        joints.len() <= 256,
        "actor exceeds the scene's 256-joint skin palette"
    );
    let mut rigs = vec![];
    for (path, sk) in cache {
        if let Some(sk) = sk
            && (0..sk.bone_count()).any(|i| joints.contains(&partial::key(&path, i)))
        {
            let connection = connections.get(&path).copied();
            rigs.push(PartialRig::new(path, sk, base, connection)?);
        }
    }
    rigs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok((rigs, partials_by_model))
}

pub(super) struct Actor {
    pub(super) mesh: ModelInstance,
    skeleton: ModelSkeleton,
    palette: Vec<(usize, Mat4, Option<(usize, usize)>)>,
    base_inverse: Vec<Mat4>,
    partials: Vec<PartialRig>,
    damage_bounds: super::damage_circle::DamageCircleRig,
    bind_points: Vec<crate::assets::avfx::VfxBindPoint>,
    pub(super) vfx_mounts: WeaponVfxAttachments,
    pub(super) last_pose: SkeletonPose,
    worlds: Vec<[f32; 16]>,
    model_worlds: Vec<[f32; 16]>,
    pub(super) placement: Mat4,
    bind_sphere: ([f32; 3], f32),
    hand: usize,
    left_hand: Option<usize>,
    left_world: Option<[f32; 16]>,
    grip: [f32; 16],
}

impl Actor {
    pub(crate) fn sample_entity(
        &mut self,
        ctx: &crate::render::ModelRenderContext,
        trs: &[f32],
    ) -> Result<()> {
        self.last_pose = EffectPlayer::decode_actor_locals(&self.skeleton, trs)?;
        self.worlds = crate::assets::world_matrices(&self.skeleton, &self.last_pose);
        self.mesh
            .update_joint_matrices(ctx, &self.skin(&self.worlds)?);
        Ok(())
    }
    pub(super) fn grip_bone_world(&self) -> [f32; 16] {
        self.worlds[self.hand]
    }
    pub(super) fn scene_pose(&self) -> Result<SkeletonPose> {
        let mut pose = self.last_pose.clone();
        if self.placement != Mat4::IDENTITY {
            for (i, parent) in self.skeleton.parent_indices.iter().enumerate() {
                if *parent >= 0 {
                    continue;
                }
                let bone = pose.transform(i).context("missing actor root")?;
                let frame = self.placement
                    * Mat4::from_scale_rotation_translation(
                        bone.scale.into(),
                        Quat::from_array(bone.rotation),
                        bone.translation.into(),
                    );
                let (scale, rotation, translation) = frame.to_scale_rotation_translation();
                pose.set_transform(
                    i,
                    BoneTransform {
                        translation: translation.into(),
                        rotation: rotation.to_array(),
                        scale: scale.into(),
                    },
                )?;
            }
        }
        Ok(pose)
    }
    pub(super) fn bone_world(&self, name: &str) -> Option<[f32; 16]> {
        self.skeleton
            .bone_index(name)
            .and_then(|i| self.worlds.get(i).copied())
    }

    pub(super) fn damage_circle(&self, world: Mat4) -> Result<Option<crate::assets::avfx::VfxDamageCircleModel>> {
        let mut bones = crate::assets::world_matrices(&self.skeleton, &self.last_pose);
        for rig in &self.partials {
            rig.append_bone_worlds(&mut bones, &self.base_inverse);
        }
        let mut elements = crate::assets::bind_point_pose_targets(&self.bind_points, &self.skeleton, &self.last_pose)
            .map_err(anyhow::Error::msg)?;
        for element in &mut elements {
            element.matrix.position = world.transform_point3(element.matrix.position.into()).into();
        }
        Ok(self.damage_bounds.posed(&self.skeleton, &bones, world, &elements))
    }

    pub(super) fn action_elements(&self) -> Result<Vec<crate::assets::VfxBinderTargetSnapshot>> {
        if self.bind_points.is_empty() {
            return Ok(Vec::new());
        }
        let mut elements = crate::assets::bind_point_pose_targets(
            &self.bind_points,
            &self.skeleton,
            &self.last_pose,
        )
        .map_err(anyhow::Error::msg)?;
        if self.placement != Mat4::IDENTITY {
            let linear = glam::Mat3::from_mat4(self.placement);
            for e in &mut elements {
                let p = self
                    .placement
                    .transform_point3(glam::Vec3::from(e.matrix.position));
                e.matrix.position = p.to_array();
                for col in &mut e.matrix.basis {
                    *col = (linear * glam::Vec3::from(*col)).to_array();
                }
            }
        }
        Ok(elements)
    }
}

impl EffectPlayer {
    /// Native held-weapon entry point. Ordinary weapons need their own SKLB
    /// even when their IMC variant carries no resident effect.
    pub fn new_held_weapon<R: crate::assets::resource::Resource>(
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
        source: &mut R,
        main: u64,
    ) -> Result<Self> {
        let player = Self::new(
            device,
            queue,
            format,
            super::EffectAssets::rigged(source, main, true)?,
        );
        ensure!(
            !player.renderer.joint_names().is_empty(),
            "weapon MDL has no joint palette"
        );
        Ok(player)
    }
    /// Attach the assembled actor at its scaled rest pose. `grip` maps weapon
    /// space into the local frame of `hand`. Weapon rig must already be prepared.
    pub fn set_actor(&mut self, data: ActorAssets, hand: &str, grip: [f32; 16]) -> Result<()> {
        let pose = data.skeleton.scaled_rest_pose();
        self.install_actor(data, hand, grip, &pose)
    }
    fn install_actor(
        &mut self,
        data: ActorAssets,
        hand: &str,
        grip: [f32; 16],
        pose: &SkeletonPose,
    ) -> Result<()> {
        if self.pose.is_some() {
            ensure!(
                !self.renderer.joint_names().is_empty(),
                "weapon MDL has no prepared skin palette"
            );
        }
        let hand = data
            .skeleton
            .bone_index(hand)
            .context("actor grip bone missing")?;
        let left_hand = data.skeleton.bone_index("n_buki_l");
        ensure!(
            self.offhand.is_none() || left_hand.is_some(),
            "equipped offhand requires n_buki_l on replacement actor"
        );
        let actor = Actor::build(self.renderer.context(), data, pose, hand, left_hand, grip)?;
        let previous = self.actor.replace(actor);
        self.particles = None;
        if let Err(e) = self.apply_actor_pose(pose) {
            self.actor = previous;
            return Err(e);
        }
        if let Some(offhand) = &mut self.offhand {
            offhand.playback = None;
        }
        Ok(())
    }
}
impl Actor {
    pub(super) fn build(
        ctx: &crate::render::ModelRenderContext,
        data: ActorAssets,
        pose: &SkeletonPose,
        hand: usize,
        left_hand: Option<usize>,
        grip: [f32; 16],
    ) -> Result<Self> {
        let mut mesh = ctx.create_model_with_skeleton(
            &data.model,
            data.options.with_component_preview_layout(false),
            Some(&data.skeleton),
        );
        ensure!(mesh.joint_count() > 0, "actor has no skinned meshes");
        let bind = crate::assets::world_matrices(&data.skeleton, &SkeletonPose::rest_pose(&data.skeleton));
        let base_inverse: Vec<_> = bind.iter().map(|m| Mat4::from_cols_array(m).inverse()).collect();
        let mut partial_slots = HashMap::new();
        for (r, rig) in data.partials.iter().enumerate() {
            for (i, &anchor) in rig.anchors.iter().enumerate() {
                partial_slots.insert(partial::key(&rig.path, i), (anchor, (r, i)));
            }
        }
        let palette = mesh
            .joint_names()
            .iter()
            .map(|name| {
                let (i, partial) = if let Some(&(i, slot)) = partial_slots.get(name) {
                    (i, Some(slot))
                } else {
                    (
                        data.skeleton
                            .bone_index(name)
                            .with_context(|| format!("actor palette bone missing: {name}"))?,
                        None,
                    )
                };
                let inverse = base_inverse[i];
                ensure!(inverse.is_finite(), "singular actor bind: {name}");
                Ok((i, inverse, partial))
            })
            .collect::<Result<_>>()?;
        // Anchor humanoid actor bounds horizontally onto the character's vertical axis (0, cy, 0)
        // so tails, capes, or back-slung gear don't pull the camera orbit pivot behind the character.
        let (raw_center, raw_radius) = mesh.bounds_sphere();
        let bind_sphere = ([0.0, raw_center[1], 0.0], raw_radius);
        mesh.set_bounds_sphere(bind_sphere.0, bind_sphere.1);
        let actor = Actor {
            bind_sphere,
            mesh,
            last_pose: pose.clone(),
            skeleton: data.skeleton,
            palette,
            base_inverse,
            partials: data.partials,
            damage_bounds: data.damage_bounds,
            bind_points: data.bind_points,
            vfx_mounts: data.vfx_mounts,
            model_worlds: bind.clone(),
            worlds: bind,
            placement: Mat4::IDENTITY,
            hand,
            left_hand,
            left_world: None,
            grip,
        };
        Ok(actor)
    }
}
impl EffectPlayer {
    /// Hot-swap the actor mesh/equipment/appearance/dyes while preserving placement,
    /// grip, active action, props, and current pose when the skeleton is unchanged.
    pub fn update_actor(&mut self, data: ActorAssets) -> Result<()> {
        let Some(prev) = self.actor.as_ref() else {
            let rest = SkeletonPose::rest_pose(&data.skeleton);
            return self.install_actor(data, "n_buki_r", Mat4::IDENTITY.to_cols_array(), &rest);
        };
        let hand_name = prev
            .skeleton
            .bone_names
            .get(prev.hand)
            .cloned()
            .unwrap_or_else(|| "n_buki_r".to_string());
        let grip = prev.grip;
        let placement = prev.placement;
        let same_skeleton = data.skeleton.bone_names == prev.skeleton.bone_names;
        let pose = if same_skeleton {
            prev.last_pose.clone()
        } else {
            SkeletonPose::rest_pose(&data.skeleton)
        };
        self.install_actor(data, &hand_name, grip, &pose)?;
        if let Some(actor) = &mut self.actor {
            actor.placement = placement;
        }
        Ok(())
    }
    pub fn clear_actor(&mut self) -> Result<()> {
        self.actor_anchor = None;
        if self.actor.is_some() {
            if self.pose.is_some() {
                self.set_local_pose(&self.rest_local_pose())?;
            }
            self.clear_offhand();
            self.clear_props();
            self.actor = None;
            if let Some(action) = self.action_player_mut() {
                action.update_equipped_caster_trails([None; 2]);
            }
            self.particles = None;
        }
        Ok(())
    }
    pub fn actor_skeleton(&self) -> Option<&ModelSkeleton> {
        self.actor.as_ref().map(|a| &a.skeleton)
    }
    pub(super) fn left_hand_world(&self) -> Option<[f32; 16]> {
        self.actor.as_ref().and_then(|a| a.left_world)
    }
    /// Host samples its PAP in frame_with_host. Rows follow actor_skeleton bone
    /// order, not mesh-palette order. Per-character body scaling is applied once.
    pub fn set_actor_locals(&mut self, trs: &[f32]) -> Result<()> {
        let sk = self.actor_skeleton().context("no actor attached")?;
        self.apply_actor_pose(&Self::decode_actor_locals(sk, trs)?)
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn install_actor_locals(
        &mut self,
        data: ActorAssets,
        hand: &str,
        grip: [f32; 16],
        trs: &[f32],
    ) -> Result<()> {
        let pose = Self::decode_actor_locals(&data.skeleton, trs)?;
        self.install_actor(data, hand, grip, &pose)
    }

    fn decode_actor_locals(sk: &ModelSkeleton, trs: &[f32]) -> Result<SkeletonPose> {
        ensure!(trs.len() == 10 * sk.bone_count(), "wrong actor pose length");
        let mut pose = SkeletonPose::new(sk.bone_count());
        for (i, row) in trs.chunks_exact(10).enumerate() {
            let q = Quat::from_slice(&row[3..]);
            ensure!(
                row.iter().all(|v| v.is_finite())
                    && q.length_squared().is_finite()
                    && q.length_squared() > f32::EPSILON,
                "invalid actor transform"
            );
            pose.set_transform(
                i,
                BoneTransform {
                    translation: row[..3].try_into()?,
                    rotation: q.normalize().to_array(),
                    scale: row[7..].try_into()?,
                },
            )?;
        }
        if let Some(scaling) = sk.body_scaling {
            pose.apply_body_scaling(sk, &scaling);
        }
        Ok(pose)
    }
    /// Apply a fully sampled pose (including any character body scaling).
    pub fn apply_actor_pose(&mut self, pose: &SkeletonPose) -> Result<()> {
        let a = self.actor.as_mut().context("no actor attached")?;
        ensure!(
            pose.bone_count() == a.skeleton.bone_count(),
            "wrong actor pose length"
        );
        let model_worlds = crate::assets::world_matrices(&a.skeleton, pose);
        a.last_pose = pose.clone();
        let placement = a.placement;
        self.install_actor_worlds(model_worlds, placement)
    }
    /// Absolute scene transform, maintained across clips. The host may supply
    /// locomotion or recorded object transforms before any simulation tick.
    pub fn set_actor_placement(&mut self, position: [f32; 3], rotation: [f32; 4]) -> Result<()> {
        let q = Quat::from_array(rotation);
        ensure!(
            position.into_iter().all(f32::is_finite)
                && q.length_squared().is_finite()
                && q.length_squared() > f32::EPSILON,
            "invalid actor placement"
        );
        let m = Mat4::from_rotation_translation(q.normalize(), position.into());
        self.place_actor_matrix(m)
    }
    pub(super) fn place_actor_matrix(&mut self, m: Mat4) -> Result<()> {
        let a = self.actor.as_ref().context("no actor attached")?;
        if a.placement == m {
            return Ok(());
        }
        self.install_actor_worlds(a.model_worlds.clone(), m)
    }
    fn install_actor_worlds(
        &mut self,
        model_worlds: Vec<[f32; 16]>,
        placement: Mat4,
    ) -> Result<()> {
        let a = self.actor.as_ref().context("no actor attached")?;
        let worlds: Vec<_> = model_worlds
            .iter()
            .map(|w| (placement * Mat4::from_cols_array(w)).to_cols_array())
            .collect();
        let matrices = a.skin(&worlds)?;
        let hand = worlds[a.hand];
        let left_hand = a.left_hand.map(|i| worlds[i]);
        let grip = a.grip;
        if self.pose.is_some() {
            self.set_weapon_grip(&hand, &grip)?;
        }
        self.update_offhand_grip(left_hand)?;
        let a = self.actor.as_mut().unwrap();
        a.model_worlds = model_worlds;
        a.placement = placement;
        a.mesh.set_bounds_sphere(
            placement
                .transform_point3(a.bind_sphere.0.into())
                .to_array(),
            a.bind_sphere.1
                * placement
                    .x_axis
                    .truncate()
                    .length()
                    .max(placement.y_axis.truncate().length())
                    .max(placement.z_axis.truncate().length()),
        );
        a.left_world = left_hand;
        a.worlds = worlds;
        a.mesh
            .update_joint_matrices(self.renderer.context(), &matrices);
        self.update_props()?;
        // Equipment VFX resolve their bind points against the actor's current
        // pose. Keep the mount data ready for a later playback recreation, and
        // push the pose into an existing particle batch.
        let actor = self.actor.as_ref().unwrap();
        if actor.vfx_mounts.attachments.is_empty() {
            return Ok(());
        }
        let pose = actor.scene_pose()?;
        let mut pose_errors = Vec::new();
        if let Some(a) = self.actor.as_mut() {
            for attachment in &mut a.vfx_mounts.attachments {
                if let Err(error) = attachment.data.binder_targets_for_pose(&pose) {
                    pose_errors.push(format!("{}: {error}", attachment.model_path));
                }
            }
        }
        if let Some(particles) = &mut self.particles {
            let paths: Vec<String> = self
                .actor
                .as_ref()
                .unwrap()
                .vfx_mounts
                .attachments
                .iter()
                .map(|attachment| attachment.model_path.clone())
                .collect();
            for path in paths {
                if let Err(error) = particles.set_attachment_pose(&path, &pose) {
                    pose_errors.push(format!("{path}: {error}"));
                }
            }
        }
        if !pose_errors.is_empty()
            && let Some(a) = self.actor.as_mut()
        {
            a.vfx_mounts.diagnostics.extend(pose_errors);
        }
        Ok(())
    }
}
