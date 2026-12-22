//! Per-SKLB joint namespaces and partial animation layers. No partial layer can
//! change the base skeleton, weapon grip or offhand clock.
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
    pub(super) model_to_actor: Vec<Mat4>,
    pub(in crate::scene) bind: Vec<Mat4>,
    inverse: Vec<Mat4>,
    delta: Vec<Mat4>,
    local_pose: Option<SkeletonPose>,
    action: Option<ActionPose>,
    visor_angles: [f32; 3],
    playback: Option<(Arc<PartialClip>, u64, bool)>,
}
#[derive(Debug, Clone)]
struct ActionPose {
    // Keep unmodified locals so an immediate toggle can be evaluated between samples.
    pose: SkeletonPose,
    delta: Vec<Mat4>,
    wrinkles: [[f32; 2]; 6],
}

impl PartialRig {
    pub(in crate::scene) fn new(
        path: String,
        skeleton: ModelSkeleton,
        base: &ModelSkeleton,
        connection: Option<usize>,
        donor: bool,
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
                                return Ok((b, i));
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
                        return Ok((b, i));
                    }
                    i = usize::try_from(skeleton.parent_indices[i]).with_context(|| {
                        format!("no base anchor for {} in {path}", skeleton.bone_names[i])
                    })?;
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let bind: Vec<_> = bind.iter().map(Mat4::from_cols_array).collect();
        // Each branch has its own shared joint. Preserve the donor's offset
        // from that joint when moving the branch into the wearer's bind space.
        let model_to_actor: Vec<_> = anchors.iter().map(|&(base_joint, partial_joint)| {
            if donor {
                Mat4::from_cols_array(&base_bind[base_joint]) * bind[partial_joint].inverse()
            } else {
                Mat4::IDENTITY
            }
        }).collect();
        let anchors = anchors.into_iter().map(|(base_joint, _)| base_joint).collect();
        let bind: Vec<_> = bind.into_iter().zip(&model_to_actor)
            .map(|(world, transform)| *transform * world).collect();
        let inverse: Vec<_> = bind.iter().map(|m| m.inverse()).collect();
        ensure!(
            inverse.iter().all(|m| m.is_finite()),
            "singular partial bind in {path}"
        );
        Ok(Self {
            path,
            skeleton,
            anchors,
            model_to_actor,
            bind,
            inverse,
            delta: vec![Mat4::IDENTITY; n],
            local_pose: None,
            action: None,
            visor_angles: [0.; 3],
            playback: None,
        })
    }
    pub(in crate::scene) fn append_bone_worlds(&self, bones: &mut Vec<[f32; 16]>, base_inverse: &[Mat4]) {
        for (i, &anchor) in self.anchors.iter().enumerate() {
            let anchor_skin = Mat4::from_cols_array(&bones[anchor]) * base_inverse[anchor];
            bones.push((anchor_skin * self.skin_delta(i) * self.bind[i]).to_cols_array());
        }
    }
    // Client RVA 276850 reads the blended local transform, before skinning.
    // PS14 applies saturation only after taking the maximum of the six products.
    fn wrinkle_channels(&self, pose: Option<&SkeletonPose>) -> [[f32; 2]; 6] {
        let mut weights = [[0.; 2]; 6];
        for (side, name) in ["j_f_wrinkle_a_r", "j_f_wrinkle_a_l"].iter().enumerate() {
            let Some(i) = self.skeleton.bone_index(name) else { continue };
            let trs = pose.and_then(|p| p.transform(i)).unwrap_or(self.skeleton.rest_pose[i]);
            for (group, v) in trs.translation.into_iter().chain(trs.scale).enumerate() {
                weights[group][side] = v - 1.;
            }
        }
        weights
    }

    pub(in crate::scene) fn wrinkle_weights(&self) -> [[f32; 2]; 6] {
        self.action.as_ref().map_or_else(
            || self.wrinkle_channels(self.local_pose.as_ref()),
            |action| action.wrinkles,
        )
    }

    pub(in crate::scene) fn skin_delta(&self, bone: usize) -> Mat4 {
        self.action.as_ref().map_or(&self.delta, |action| &action.delta)[bone]
    }

    pub(in crate::scene) fn set_locals(&mut self, trs: &[f32]) -> Result<()> {
        let rest = self.skeleton.rest_pose.iter()
            .flat_map(|b| b.translation.into_iter().chain(b.rotation).chain(b.scale));
        if rest.eq(trs.iter().copied()) {
            self.clear()?;
        } else {
            self.pose(super::decode_actor_locals(&self.skeleton, trs)?)?;
            self.playback = None;
        }
        Ok(())
    }

    pub(in crate::scene) fn rewind(&mut self) {
        if let Some((_, start, _)) = &mut self.playback { *start = 0; }
    }

    pub(in crate::scene) fn clear(&mut self) -> Result<()> {
        self.delta = self.rest_delta()?;
        self.local_pose = None;
        self.playback = None;
        Ok(())
    }

    pub(in crate::scene) fn play(&mut self, pap: &[u8], name: &str, looping: bool, tick: u64) -> Result<f32> {
        let clip = PartialClip::load(&self.path, &self.skeleton, pap, name)?;
        let duration = clip.duration();
        ensure!(duration.is_finite() && duration > 0., "invalid partial clip duration");
        self.pose(clip.sample(&self.skeleton, 0.)?)?;
        self.playback = Some((Arc::new(clip), tick, looping));
        Ok(duration)
    }

    pub(in crate::scene) fn sample_at(&mut self, tick: u64) -> Result<bool> {
        let Some((clip, start, looping)) = &self.playback else { return Ok(false) };
        let t = tick.saturating_sub(*start) as f64 / 60.;
        let d = f64::from(clip.duration());
        let pose = clip.sample(&self.skeleton, if *looping { t % d } else { t.min(d) } as f32)?;
        self.pose(pose)?;
        Ok(true)
    }

    pub(in crate::scene) fn sample_action<'a>(
        &mut self,
        samples: impl Iterator<Item = (&'a PartialClip, f32, f32)>,
    ) -> Result<bool> {
        let mut samples = samples.peekable();
        if samples.peek().is_none() {
            return Ok(self.action.take().is_some());
        }
        let mut pose = self
            .local_pose
            .clone()
            .unwrap_or_else(|| SkeletonPose::rest_pose(&self.skeleton));
        for (clip, time, weight) in samples {
            pose = clip.sample_over(pose, time, weight)?;
        }
        self.action = Some(ActionPose {
            delta: self.pose_delta(&pose)?,
            wrinkles: self.wrinkle_channels(Some(&pose)),
            pose,
        });
        Ok(true)
    }

    fn pose(&mut self, pose: SkeletonPose) -> Result<()> {
        self.delta = self.pose_delta(&pose)?;
        self.local_pose = Some(pose);
        Ok(())
    }

    fn rest_delta(&self) -> Result<Vec<Mat4>> {
        if self.visor_angles == [0.; 3] {
            return Ok(vec![Mat4::IDENTITY; self.bind.len()]);
        }
        self.pose_delta(&SkeletonPose::rest_pose(&self.skeleton))
    }

    pub(in crate::scene) fn set_visor_angles(&mut self, angles: [f32; 3]) -> Result<()> {
        if self.visor_angles == angles
            || !crate::scene::visor::JOINTS
                .iter()
                .any(|name| self.skeleton.bone_index(name).is_some())
        {
            return Ok(());
        }
        self.visor_angles = angles;
        self.delta = if let Some(pose) = &self.local_pose {
            self.pose_delta(pose)?
        } else {
            self.rest_delta()?
        };
        if let Some(mut action) = self.action.take() {
            action.delta = self.pose_delta(&action.pose)?;
            self.action = Some(action);
        }
        Ok(())
    }

    fn pose_delta(&self, pose: &SkeletonPose) -> Result<Vec<Mat4>> {
        let posed = crate::scene::visor::posed(&self.skeleton, pose, self.visor_angles);
        let d = crate::assets::world_matrices(&self.skeleton, &posed)
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let world = self.model_to_actor[i] * Mat4::from_cols_array(m);
                // Preserve exact identity on untouched branches. Some IMC
                // variants omit the entire articulated part.
                if self.visor_angles != [0.; 3] && world == self.bind[i] {
                    Mat4::IDENTITY
                } else {
                    world * self.inverse[i]
                }
            })
            .collect::<Vec<_>>();
        ensure!(d.iter().all(|m| m.is_finite()), "partial joint overflow");
        Ok(d)
    }


}

struct DecodedPartialClip<'a> {
    spline: havok::SplineAnimation<'a>,
    tracks: Vec<Option<usize>>,
    additive: bool,
    motion_line: u16,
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
pub(in crate::scene) struct PartialClip(OwnedPartialClip);

impl std::fmt::Debug for PartialClip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PartialClip").field("duration", &self.duration()).finish_non_exhaustive()
    }
}

impl PartialClip {
    pub(in crate::scene) fn duration(&self) -> f32 {
        self.0.borrow_dependent().spline.duration_seconds
    }

    pub(super) fn motion_line(&self) -> u16 {
        self.0.borrow_dependent().motion_line
    }

    pub(super) fn frame_duration(&self) -> f32 {
        self.0.borrow_dependent().spline.frame_duration_seconds
    }

    pub(in crate::scene) fn load_face(path: &str, sk: &ModelSkeleton, pap: &[u8], name: &str) -> Result<Self> {
        ensure!(path.contains("/skeleton/face/"), "expected a facial skeleton: {path}");
        let clip = Self::load(path, sk, pap, name)?;
        ensure!(clip.0.borrow_dependent().additive, "facial C010 requires an additive record");
        Ok(clip)
    }

    #[cfg(feature = "assembly-audit")]
    pub(in crate::scene) fn frame_count(&self) -> usize {
        self.0.borrow_dependent().spline.num_frames
    }

    fn load(path: &str, sk: &ModelSkeleton, pap: &[u8], name: &str) -> Result<Self> {
        ensure!(
            (26..=super::MAX_FILE_BYTES).contains(&pap.len()),
            "invalid partial PAP size"
        );
        let id = path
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
                    && sk
                        .bone_index(root)
                        .is_some_and(|i| sk.parent_indices[i] < 0),
                "PAP targets {original}, not {}",
                path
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
                        i < sk.bone_count() && used.insert(i),
                        "invalid partial track destination"
                    );
                    Ok(Some(i))
                })
                .collect::<Result<_>>()?;
            Ok(DecodedPartialClip {
                spline,
                tracks,
                additive: binding.blend_hint == 1,
                motion_line: u16::from_le_bytes([record.raw[32], record.raw[33]]),
            })
        })?;
        Ok(Self(owned))
    }

    pub(in crate::scene) fn sample(&self, sk: &ModelSkeleton, t: f32) -> Result<SkeletonPose> {
        self.sample_over(SkeletonPose::rest_pose(sk), t, 1.)
    }

    fn sample_over(&self, mut pose: SkeletonPose, t: f32, weight: f32) -> Result<SkeletonPose> {
        let clip = self.0.borrow_dependent();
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
                let base = pose.transform(i).context("partial track outside target pose")?;
                if weight != 1. {
                    t *= weight;
                    scale = Vec3::ONE.lerp(scale, weight);
                    rot = Quat::IDENTITY.lerp(rot, weight);
                }
                t += rot * Vec3::from(base.translation);
                scale *= Vec3::from(base.scale);
                rot *= Quat::from_array(base.rotation).normalize();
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
