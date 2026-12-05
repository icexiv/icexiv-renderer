//! Per-SKLB joint namespaces and partial animation layers. No partial layer can
//! change the base skeleton, weapon grip or offhand clock.
use super::{Actor, EffectPlayer};
use anyhow::{Context, Result, ensure};
use crate::assets::{BoneTransform, ModelSkeleton, SkeletonPose};
use glam::{Mat4, Quat, Vec3};
use icexiv_data::{havok, pap::Pap};
use std::collections::HashSet;
use std::sync::Arc;

pub(in crate::scene) fn key(path: &str, index: usize) -> String {
    format!("\0{path}#{index}")
}

#[derive(Debug, Clone)]
pub(in crate::scene) struct PartialRig {
    pub path: String,
    pub skeleton: ModelSkeleton,
    pub anchors: Vec<usize>,
    bind: Vec<Mat4>,
    inverse: Vec<Mat4>,
    delta: Vec<Mat4>,
    playback: Option<(Arc<PartialClip>, u64, bool)>,
}
impl PartialRig {
    pub(in crate::scene) fn new(
        path: String,
        skeleton: ModelSkeleton,
        base: &ModelSkeleton,
        connection: Option<usize>,
    ) -> Result<Self> {
        let n = skeleton.bone_count();
        ensure!(
            skeleton.bone_names.iter().collect::<HashSet<_>>().len() == n,
            "ambiguous bone names within {path}"
        );
        let bind = crate::assets::world_matrices(&skeleton, &SkeletonPose::rest_pose(&skeleton));
        let base_bind = crate::assets::world_matrices(base, &SkeletonPose::rest_pose(base));
        let anchors = (0..n)
            .map(|mut i| {
                // Match the base branch as well as the name; a coincident name in
                // a different branch is not a shared attachment.
                loop {
                    if let Some(b) = base.bone_index(&skeleton.bone_names[i]) {
                        let (mut pi, mut bi) = (i, b);
                        loop {
                            let Ok(parent) = usize::try_from(skeleton.parent_indices[pi]) else {
                                return Ok(b);
                            };
                            let Ok(bp) = usize::try_from(base.parent_indices[bi]) else {
                                break;
                            };
                            if base.bone_names[bp] != skeleton.bone_names[parent] {
                                break;
                            }
                            (pi, bi) = (parent, bp);
                        }
                    }
                    if skeleton.parent_indices[i] < 0
                        && let Some(b) = connection
                        && let Some(parent) = base_bind.get(b)
                        && bind[i]
                            .iter()
                            .zip(parent)
                            .all(|(x, y)| (x - y).abs() < 1e-4)
                    {
                        return Ok(b);
                    }
                    i = usize::try_from(skeleton.parent_indices[i]).with_context(|| {
                        format!("no base anchor for {} in {path}", skeleton.bone_names[i])
                    })?;
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let bind: Vec<_> = bind.iter().map(Mat4::from_cols_array).collect();
        let inverse: Vec<_> = bind.iter().map(|m| m.inverse()).collect();
        ensure!(
            inverse.iter().all(|m| m.is_finite()),
            "singular partial bind in {path}"
        );
        Ok(Self {
            path,
            skeleton,
            anchors,
            bind,
            inverse,
            delta: vec![Mat4::IDENTITY; n],
            playback: None,
        })
    }
    pub(in crate::scene) fn append_bone_worlds(&self, bones: &mut Vec<[f32; 16]>, base_inverse: &[Mat4]) {
        for (i, &anchor) in self.anchors.iter().enumerate() {
            let anchor_skin = Mat4::from_cols_array(&bones[anchor]) * base_inverse[anchor];
            bones.push((anchor_skin * self.delta[i] * self.bind[i]).to_cols_array());
        }
    }
    pub(in crate::scene) fn skin_delta(&self, bone: usize) -> Mat4 {
        self.delta[bone]
    }

    pub(in crate::scene) fn set_locals(&mut self, trs: &[f32]) -> Result<()> {
        let rest = self.skeleton.rest_pose.iter()
            .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale));
        if rest.eq(trs.iter().copied()) {
            self.clear();
        } else {
            self.pose(&super::decode_actor_locals(&self.skeleton, trs)?)?;
            self.playback = None;
        }
        Ok(())
    }

    pub(in crate::scene) fn rewind(&mut self) {
        if let Some((_, start, _)) = &mut self.playback { *start = 0; }
    }

    pub(in crate::scene) fn clear(&mut self) {
        self.delta.fill(Mat4::IDENTITY);
        self.playback = None;
    }

    pub(in crate::scene) fn play(&mut self, pap: &[u8], name: &str, looping: bool, tick: u64) -> Result<f32> {
        let clip = PartialClip::load(self, pap, name)?;
        let duration = clip.duration();
        ensure!(duration.is_finite() && duration > 0., "invalid partial clip duration");
        self.pose(&clip.sample(&self.skeleton, 0.)?)?;
        self.playback = Some((Arc::new(clip), tick, looping));
        Ok(duration)
    }

    pub(in crate::scene) fn sample_at(&mut self, tick: u64) -> Result<bool> {
        let Some((clip, start, looping)) = &self.playback else { return Ok(false) };
        let t = tick.saturating_sub(*start) as f64 / 60.;
        let d = f64::from(clip.duration());
        let pose = clip.sample(&self.skeleton, if *looping { t % d } else { t.min(d) } as f32)?;
        self.pose(&pose)?;
        Ok(true)
    }

    fn pose(&mut self, pose: &SkeletonPose) -> Result<()> {
        let d = crate::assets::world_matrices(&self.skeleton, pose)
            .iter()
            .zip(&self.inverse)
            .map(|(m, inv)| Mat4::from_cols_array(m) * *inv)
            .collect::<Vec<_>>();
        ensure!(d.iter().all(|m| m.is_finite()), "partial joint overflow");
        self.delta = d;
        Ok(())
    }
}

struct DecodedPartialClip<'a> {
    spline: havok::SplineAnimation<'a>,
    tracks: Vec<Option<usize>>,
    additive: bool,
}

self_cell::self_cell! {
    struct OwnedPartialClip {
        owner: Vec<u8>,
        #[covariant]
        dependent: DecodedPartialClip,
    }
}

/// Look up the actual named PAP record and follow its Havok container binding.
/// Only accept transform maps explicitly authored for this partial SKLB.
pub(super) struct PartialClip(OwnedPartialClip);

impl std::fmt::Debug for PartialClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartialClip").field("duration", &self.duration()).finish_non_exhaustive()
    }
}

impl PartialClip {
    fn duration(&self) -> f32 {
        self.0.borrow_dependent().spline.duration_seconds
    }

    fn load(r: &PartialRig, pap: &[u8], name: &str) -> Result<Self> {
        ensure!(
            (26..=super::MAX_FILE_BYTES).contains(&pap.len()),
            "invalid partial PAP size"
        );
        let id = r
            .path
            .rsplit('/')
            .next()
            .unwrap_or("")
            .trim_start_matches("skl_")
            .trim_end_matches(".sklb")
            .to_owned();
        let owned = OwnedPartialClip::try_new(pap.to_vec(), |bytes| -> Result<DecodedPartialClip<'_>> {
            let parsed = Pap::parse_with_limits(
                bytes,
                havok::Limits {
                    max_values: 8 << 20,
                    ..Default::default()
                },
            )?;
            let mut entries = parsed
                .records()
                .filter(|record| record.name == name.as_bytes());
            let record = entries.next().context("partial PAP record not found")?;
            ensure!(entries.next().is_none(), "ambiguous partial PAP name");
            let binding = parsed.binding(record.havok_index)?;
            let original = binding
                .original_skeleton_name
                .and_then(|raw| std::str::from_utf8(raw).ok())
                .context("partial clip has no skeleton identity")?;
            let (owner, root) = original
                .split_once("_0:mdl:")
                .context("partial clip has no qualified rig identity")?;
            ensure!(
                owner == id
                    && r.skeleton
                        .bone_index(root)
                        .is_some_and(|i| r.skeleton.parent_indices[i] < 0),
                "PAP targets {original}, not {}",
                r.path
            );
            ensure!(
                matches!(binding.blend_hint, 0 | 1),
                "unsupported partial blend hint {}",
                binding.blend_hint
            );
            let spline = parsed
                .tagfile
                .as_ref()
                .context("missing PAP tagfile")?
                .spline_animation(binding.animation_object_id, Default::default())?;
            let track_count = spline
                .blocks
                .first()
                .map_or(0, |block| block.track_count());
            ensure!(
                binding.transform_track_to_bone.len() == track_count,
                "invalid partial track count"
            );
            let mut used = HashSet::new();
            let tracks = binding
                .transform_track_to_bone
                .iter()
                .map(|&v| {
                    if v == -1 {
                        return Ok(None);
                    }
                    let i = usize::try_from(v)?;
                    ensure!(
                        i < r.skeleton.bone_count() && used.insert(i),
                        "invalid partial track destination"
                    );
                    Ok(Some(i))
                })
                .collect::<Result<_>>()?;
            Ok(DecodedPartialClip {
                spline,
                tracks,
                additive: binding.blend_hint == 1,
            })
        })?;
        Ok(Self(owned))
    }

    fn sample(&self, sk: &ModelSkeleton, t: f32) -> Result<SkeletonPose> {
        let clip = self.0.borrow_dependent();
        let mut pose = SkeletonPose::rest_pose(sk);
        let values = clip.spline.sample(f64::from(t) * 1000., 8 << 20, 8 << 20)?;
        ensure!(
            values.len() == clip.tracks.len(),
            "partial sample size mismatch"
        );
        for (s, &i) in values.iter().zip(&clip.tracks) {
            let Some(i) = i else { continue };
            let q = Quat::from_array(s.rotation);
            ensure!(
                q.is_finite() && q.length_squared() > f32::EPSILON,
                "invalid partial quaternion"
            );
            let q = q.normalize();
            let (mut t, mut scale, mut rot) = (
                Vec3::from_slice(&s.translation),
                Vec3::from_slice(&s.scale),
                q,
            );
            if clip.additive {
                let rest = sk.rest_pose[i];
                t += q * Vec3::from(rest.translation);
                scale *= Vec3::from(rest.scale);
                rot = q * Quat::from_array(rest.rotation).normalize();
            }
            ensure!(
                t.is_finite() && scale.is_finite() && rot.is_finite(),
                "nonfinite partial sample"
            );
            pose.set_transform(
                i,
                BoneTransform {
                    translation: t.into(),
                    rotation: rot.to_array(),
                    scale: scale.into(),
                },
            )?;
        }
        Ok(pose)
    }
}

impl Actor {
    pub(super) fn skin(&self, worlds: &[[f32; 16]]) -> Result<Vec<[f32; 16]>> {
        let m = self
            .palette
            .iter()
            .map(|&(i, inv, partial)| {
                let skin = Mat4::from_cols_array(&worlds[i]) * inv;
                // Partial rest cancels exactly: baseSkin(anchor) * partialSkin(joint).
                partial
                    .map_or(skin, |(r, b)| skin * self.partials[r].delta[b])
                    .to_cols_array()
            })
            .collect::<Vec<_>>();
        ensure!(
            m.iter().flatten().all(|v| v.is_finite()),
            "actor joint overflow"
        );
        Ok(m)
    }
    fn rig(&mut self, path: &str) -> Result<&mut PartialRig> {
        self.partials
            .iter_mut()
            .find(|r| r.path == path)
            .context("partial SKLB is not attached to this actor")
    }
}

impl EffectPlayer {
    pub fn actor_partial_rigs(&self) -> Vec<String> {
        self.actor
            .iter()
            .flat_map(|a| a.partials.iter().map(|r| r.path.clone()))
            .collect()
    }
    pub fn actor_partial_skeleton(&self, path: &str) -> Option<&ModelSkeleton> {
        self.actor
            .as_ref()?
            .partials
            .iter()
            .find(|r| r.path == path)
            .map(|r| &r.skeleton)
    }
    fn upload_partial_pose(&mut self) -> Result<()> {
        let a = self.actor.as_mut().context("no actor attached")?;
        a.mesh
            .update_joint_matrices(self.renderer.context(), &a.skin(&a.worlds)?);
        Ok(())
    }
    /// Full parent-local T3/Q4/S3 rows in this partial SKLB's own order.
    pub fn set_actor_partial_locals(&mut self, path: &str, trs: &[f32]) -> Result<()> {
        let r = self
            .actor
            .as_mut()
            .context("no actor attached")?
            .rig(path)?;
        r.set_locals(trs)?;
        self.upload_partial_pose()
    }
    pub fn clear_actor_partial(&mut self, path: &str) -> Result<()> {
        let r = self
            .actor
            .as_mut()
            .context("no actor attached")?
            .rig(path)?;
        r.clear();
        self.upload_partial_pose()
    }
    pub fn set_actor_partial_clip(
        &mut self,
        path: &str,
        pap: &[u8],
        name: &str,
        looping: bool,
    ) -> Result<f32> {
        let r = self
            .actor
            .as_mut()
            .context("no actor attached")?
            .rig(path)?;
        let duration = r.play(pap, name, looping, self.clock.host_tick)?;
        self.upload_partial_pose()?;
        Ok(duration)
    }
    pub(crate) fn sample_actor_partials(&mut self) -> Result<()> {
        let Some(a) = self.actor.as_mut() else {
            return Ok(());
        };
        let mut changed = false;
        for r in &mut a.partials {
            changed |= r.sample_at(self.clock.host_tick)?;
        }
        if changed {
            self.upload_partial_pose()?;
        }
        Ok(())
    }
    pub(crate) fn rewind_actor_partials(&mut self) {
        if let Some(a) = &mut self.actor {
            for (_, start, _) in a.partials.iter_mut().filter_map(|r| r.playback.as_mut()) {
                *start = 0;
            }
        }
    }
}
