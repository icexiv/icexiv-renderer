//! PAP 骨骼动画：委托 `icexiv_data::pap::Pap` 与 `icexiv_data::havok::SplineAnimation`
//! 解析与采样到 `SkeletonPose`。
//!
//! 采样时间入参是**毫秒**（采样器内部换算成秒）。
//! 与 skeleton 一样刻意不实现 serde——动画集随用随加载，不进 IndexedDB/快照。

use std::fmt;

use icexiv_data::{havok, pap::Pap};

use crate::assets::chara_models::{CharaModelType, PackedCharaModelId};
use crate::assets::skeleton::{BoneTransform, ModelSkeleton, SkeletonInverseBindCache, SkeletonPose};

/// 常用 emote pap 探测名（存在性探测，缺失静默跳过）。
const EMOTE_PAP_PROBES: &[&str] = &[
    "joy", "wave", "beckon", "dance", "salute", "point", "laugh", "doze",
];

/// 单条动画的展示元数据（`ModelAnimationSet.animations` 元素）。
#[derive(Clone, Debug, PartialEq)]
pub struct ModelAnimation {
    pub name: String,
    /// 时长（毫秒）；采样时间按 `[0, duration_ms]` 钳制。
    pub duration_ms: f32,
}

struct DecodedPap<'a> {
    bindings: Vec<Option<havok::SplineAnimation<'a>>>,
    track_bone_maps: Vec<Vec<Option<usize>>>,
    entries: Vec<(String, usize, f32)>,
}

self_cell::self_cell! {
    struct OwnedPap {
        owner: Vec<u8>,
        #[covariant]
        dependent: DecodedPap,
    }
}

/// 一个（或合并多个 pap 文件的）动画集。`animations` 公开供 UI 列表；
/// 采样上下文（`icexiv_data` 解码后的 spline + track→bone 映射）私有，随加载内存存活。
pub struct ModelAnimationSet {
    pub animations: Vec<ModelAnimation>,
    paps: Vec<OwnedPap>,
    /// `animations[i]` 对应的 `(pap_index, binding_index)`。
    animation_bindings: Vec<(usize, usize)>,
}

impl fmt::Debug for ModelAnimationSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bindings: usize = self
            .paps
            .iter()
            .map(|pap| pap.borrow_dependent().bindings.len())
            .sum();
        f.debug_struct("ModelAnimationSet")
            .field("animations", &self.animations)
            .field("bindings", &bindings)
            .finish()
    }
}

impl ModelAnimationSet {
    fn empty() -> Self {
        Self {
            animations: Vec::new(),
            paps: Vec::new(),
            animation_bindings: Vec::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.animations.is_empty()
    }

    /// 合并另一个解析结果（多 pap 候选探测命中多个文件时累加）。
    pub fn append(&mut self, other: ModelAnimationSet) {
        let pap_offset = self.paps.len();
        self.animations.extend(other.animations);
        self.paps.extend(other.paps);
        self.animation_bindings.extend(
            other
                .animation_bindings
                .into_iter()
                .map(|(pap_index, binding_index)| (pap_index + pap_offset, binding_index)),
        );
    }
}

/// 动画来源模型：决定 pap 路径探测的目录模板。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimationSourceKind {
    /// 玩家角色（chara/human）：race code（如 101 = 中原人男）。
    Character { race_code: u16 },
    /// 宠物/坐骑（chara/monster、chara/demihuman）。
    Chara { model: PackedCharaModelId },
}

/// pap 候选路径（按优先级排序）。多候选由调用方逐个探测存在性，全部
/// 缺失返回空集、不报错（动画是 best-effort 增强，不动模型加载成败）。
pub fn pap_path_candidates(kind: AnimationSourceKind) -> Vec<String> {
    match kind {
        AnimationSourceKind::Character { race_code } => {
            let base = format!("chara/human/c{race_code:04}/animation/a0001/bt_common");
            let mut paths = vec![format!("{base}/resident/action.pap")];
            for emote in EMOTE_PAP_PROBES {
                paths.push(format!("{base}/emote/{emote}.pap"));
            }
            paths
        }
        AnimationSourceKind::Chara { model } => {
            if model.model_id == 0 {
                return Vec::new();
            }
            let (category, prefix) = match model.chara_type {
                CharaModelType::Monster => ("monster", "m"),
                CharaModelType::Demihuman => ("demihuman", "d"),
            };
            let base = format!(
                "chara/{category}/{prefix}{:04}/animation/a0001/bt_common/resident",
                model.model_id
            );
            vec![format!("{base}/mount.pap"), format!("{base}/idle.pap")]
        }
    }
}

/// pap 加载/解析错误。所有 Havok 读取都是受检的，`HavokDecode` 表示
/// tagfile 结构或动画数据不合法（不会 panic；WASM 下 panic=abort）。
#[derive(Clone, Debug, PartialEq)]
pub enum AnimationError {
    Truncated {
        len: usize,
    },
    BadMagic,
    HavokDecode(String),
    NoAnimations,
}

impl fmt::Display for AnimationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { len } => write!(f, "pap file too short (len={len})"),
            Self::BadMagic => write!(f, "bad pap magic (expected \"pap \")"),
            Self::HavokDecode(message) => write!(f, "havok decode error: {message}"),
            Self::NoAnimations => write!(f, "pap has no usable animations"),
        }
    }
}

impl std::error::Error for AnimationError {}

fn map_pap_error(error: havok::Error) -> AnimationError {
    match error {
        havok::Error::InvalidData("PAP magic") | havok::Error::InvalidData("PAP header") => {
            AnimationError::BadMagic
        }
        other => AnimationError::HavokDecode(other.to_string()),
    }
}

/// 解析 pap 字节为动画集（按 `skeleton` 预解析 track→bone 映射）。
/// 结构错误（magic/表截断/无 tagfile/非法 tagfile）返回 Err；
/// 单个 binding 失败只丢对应动画，全部不可用时返回 `NoAnimations`。
pub fn load_animation_set_from_pap_bytes(
    bytes: &[u8],
    skeleton: &ModelSkeleton,
) -> Result<ModelAnimationSet, AnimationError> {
    if bytes.len() < 4 {
        return Err(AnimationError::Truncated { len: bytes.len() });
    }
    let bone_count = skeleton.bone_count();
    let owned = OwnedPap::try_new(bytes.to_vec(), |raw| -> Result<DecodedPap<'_>, AnimationError> {
        let pap = Pap::parse_with_limits(
            raw,
            havok::Limits {
                max_values: 8 << 20,
                ..Default::default()
            },
        )
        .map_err(map_pap_error)?;
        let Some(tagfile) = pap.tagfile.as_ref() else {
            return Err(AnimationError::NoAnimations);
        };

        let records: Vec<_> = pap.records().collect();
        let max_index = records
            .iter()
            .map(|r| usize::from(r.havok_index))
            .max()
            .map_or(0, |m| m + 1);
        let mut bindings: Vec<Option<havok::SplineAnimation<'_>>> =
            (0..max_index).map(|_| None).collect();
        let mut track_bone_maps: Vec<Vec<Option<usize>>> = vec![Vec::new(); max_index];
        let mut attempted = vec![false; max_index];
        let mut entries = Vec::with_capacity(records.len());

        for (entry_index, record) in records.iter().enumerate() {
            let binding_index = usize::from(record.havok_index);
            if !attempted[binding_index] {
                attempted[binding_index] = true;
                match pap.binding(record.havok_index).and_then(|binding| {
                    let spline = tagfile
                        .spline_animation(binding.animation_object_id, Default::default())?;
                    Ok((binding, spline))
                }) {
                    Ok((binding, spline)) => {
                        let track_count = spline
                            .blocks
                            .first()
                            .map_or(0, |block| block.track_count());
                        if binding.transform_track_to_bone.len() == track_count {
                            let mut dropped_tracks = 0usize;
                            let map: Vec<Option<usize>> = binding
                                .transform_track_to_bone
                                .iter()
                                .map(|&bone| {
                                    let bone = usize::try_from(bone).ok();
                                    if bone.is_some_and(|b| b < bone_count) {
                                        bone
                                    } else {
                                        dropped_tracks += 1;
                                        None
                                    }
                                })
                                .collect();
                            if dropped_tracks > 0 {
                                eprintln!(
                                    "animation: {dropped_tracks} tracks dropped (bone index out of skeleton range)"
                                );
                            }
                            bindings[binding_index] = Some(spline);
                            track_bone_maps[binding_index] = map;
                        } else {
                            eprintln!(
                                "animation: binding skipped: track/bone mapping length {} != transform tracks {track_count}",
                                binding.transform_track_to_bone.len()
                            );
                        }
                    }
                    Err(reason) => {
                        eprintln!("animation: binding skipped: {reason}");
                    }
                }
            }

            let name = String::from_utf8_lossy(record.name).into_owned();
            if let Some(spline) = &bindings[binding_index] {
                entries.push((name, binding_index, spline.duration_seconds * 1000.0));
            } else {
                eprintln!(
                    "animation: name table entry {entry_index} ({name:?}) skipped (binding unusable)"
                );
            }
        }

        if entries.is_empty() {
            return Err(AnimationError::NoAnimations);
        }
        Ok(DecodedPap {
            bindings,
            track_bone_maps,
            entries,
        })
    })?;

    let mut set = ModelAnimationSet::empty();
    for (name, binding_index, duration_ms) in &owned.borrow_dependent().entries {
        set.animations.push(ModelAnimation {
            name: name.clone(),
            duration_ms: *duration_ms,
        });
        set.animation_bindings.push((0, *binding_index));
    }
    set.paps.push(owned);
    Ok(set)
}

/// 采样动画 `index` 在 `time_ms` 的局部 TRS 覆盖（未覆盖骨骼保持 rest）。
/// 时间越界按 `[0, duration_ms]` 钳制；未知 index 返回 rest pose。
/// 骨架带体型缩放（`ModelSkeleton::body_scaling`）时，缩放合成在采样结果
/// 之上（逐骨局部 scale 相乘，见 [`SkeletonPose::apply_body_scaling`]）。
pub fn sample_animation_pose(
    set: &ModelAnimationSet,
    index: usize,
    time_ms: f32,
    skeleton: &ModelSkeleton,
) -> SkeletonPose {
    let with_scaling = |mut pose: SkeletonPose| {
        if let Some(scaling) = skeleton.body_scaling {
            pose.apply_body_scaling(skeleton, &scaling);
        }
        pose
    };
    let mut pose = SkeletonPose::rest_pose(skeleton);
    let (Some(animation), Some(&(pap_index, binding_index))) =
        (set.animations.get(index), set.animation_bindings.get(index))
    else {
        return with_scaling(pose);
    };
    let Some(pap) = set.paps.get(pap_index) else {
        return with_scaling(pose);
    };
    let decoded = pap.borrow_dependent();
    let (Some(Some(binding)), Some(map)) = (
        decoded.bindings.get(binding_index).map(Option::as_ref),
        decoded.track_bone_maps.get(binding_index),
    ) else {
        return with_scaling(pose);
    };
    let clamped = f64::from(time_ms.clamp(0.0, animation.duration_ms.max(0.0)));
    let Ok(sampled) = binding.sample(clamped, 8 << 20, 8 << 20) else {
        return with_scaling(pose);
    };
    for (track, transform) in sampled.iter().enumerate() {
        let Some(&Some(bone)) = map.get(track) else {
            continue;
        };
        let _ = pose.set_transform(
            bone,
            BoneTransform {
                translation: transform.translation,
                rotation: transform.rotation,
                scale: transform.scale,
            },
        );
    }
    with_scaling(pose)
}

/// `sample_animation_pose` + 关节矩阵直出（网页/测试播放驱动的便捷封装；
/// 高频调用方共享一个 `SkeletonInverseBindCache` 缓存 inverse bind）。
pub fn animation_joint_matrices(
    set: &ModelAnimationSet,
    index: usize,
    time_ms: f32,
    skeleton: &ModelSkeleton,
    joint_names: &[String],
    inverse_bind: &mut SkeletonInverseBindCache,
) -> Vec<[f32; 16]> {
    let pose = sample_animation_pose(set, index, time_ms, skeleton);
    inverse_bind.joint_matrices(skeleton, &pose, joint_names)
}

/// 按来源探测全部 pap 候选并合并为一个动画集。逐个候选读取，缺失/
/// 解析失败的候选跳过；全部落空返回空集（`animations` 为空），不报错——
/// 动画是 best-effort 增强，不动模型加载成败。
pub async fn load_animation_set_from_async_resource<R: crate::assets::AsyncGameResource>(
    resource: &mut R,
    kind: AnimationSourceKind,
    skeleton: &ModelSkeleton,
) -> ModelAnimationSet {
    let mut merged = ModelAnimationSet::empty();
    for path in pap_path_candidates(kind) {
        let bytes = match resource.read(&path).await {
            Ok(bytes) => bytes,
            Err(_) => continue,
        };
        match load_animation_set_from_pap_bytes(&bytes, skeleton) {
            Ok(set) => merged.append(set),
            Err(error) => eprintln!("animation: {path}: {error}"),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::skeleton::{BoneTransform, IDENTITY_MAT4};

    fn test_skeleton() -> ModelSkeleton {
        ModelSkeleton {
            bone_names: vec!["root".to_string(), "spine".to_string()],
            parent_indices: vec![-1, 0],
            rest_pose: vec![
                BoneTransform {
                    translation: [0.0, 0.0, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    scale: [1.0; 3],
                },
                BoneTransform {
                    translation: [0.0, 1.0, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    scale: [1.0; 3],
                },
            ],
            body_scaling: None,
        }
    }

    /// 结构合法的最小 Win32 PAP 0x00020001：合法头 + 1 条名表 + 垃圾 havok tagfile。
    fn structurally_valid_pap_with_garbage_havok() -> Vec<u8> {
        let havok_offset = 26u32 + 40;
        let havok_len = 4 + 128;
        let timeline_offset = havok_offset + havok_len;
        let mut bytes = b"pap ".to_vec();
        bytes.extend_from_slice(&0x0002_0001u32.to_le_bytes()); // version
        bytes.extend_from_slice(&1u16.to_le_bytes()); // num_animations
        bytes.extend_from_slice(&0u16.to_le_bytes()); // skeleton_id
        bytes.extend_from_slice(&[0u8; 2]); // model_type/variant
        bytes.extend_from_slice(&26u32.to_le_bytes()); // info_offset
        bytes.extend_from_slice(&havok_offset.to_le_bytes()); // havok_position
        bytes.extend_from_slice(&timeline_offset.to_le_bytes()); // timeline_offset
        let mut name = [0u8; 32];
        name[..3].copy_from_slice(b"joy");
        bytes.extend_from_slice(&name); // name[32]
        bytes.extend_from_slice(&0u16.to_le_bytes()); // type
        bytes.extend_from_slice(&0u16.to_le_bytes()); // havok_index
        bytes.extend_from_slice(&0i32.to_le_bytes()); // face
        bytes.extend_from_slice(&0xCAB0_0D1Eu32.to_le_bytes()); // tagfile magic
        bytes.extend_from_slice(&[0xFFu8; 128]); // 垃圾 tagfile 数据
        bytes
    }

    #[test]
    fn load_rejects_garbage_bytes_without_panic() {
        let skeleton = test_skeleton();
        assert!(matches!(
            load_animation_set_from_pap_bytes(&[], &skeleton),
            Err(AnimationError::Truncated { len: 0 })
        ));
        assert!(matches!(
            load_animation_set_from_pap_bytes(b"not a pap file....", &skeleton),
            Err(AnimationError::BadMagic)
        ));
        match load_animation_set_from_pap_bytes(
            &structurally_valid_pap_with_garbage_havok(),
            &skeleton,
        ) {
            Err(AnimationError::HavokDecode(_)) => {}
            other => panic!("expected HavokDecode, got {other:?}"),
        }
    }

    #[test]
    fn load_rejects_bad_header_fields() {
        let skeleton = test_skeleton();

        let mut bytes = structurally_valid_pap_with_garbage_havok();
        bytes[18..22].copy_from_slice(&0u32.to_le_bytes()); // havok_position = 0
        assert!(matches!(
            load_animation_set_from_pap_bytes(&bytes, &skeleton),
            Err(AnimationError::HavokDecode(_))
        ));

        let mut bytes = structurally_valid_pap_with_garbage_havok();
        bytes[18..22].copy_from_slice(&(i32::MAX as u32).to_le_bytes());
        assert!(matches!(
            load_animation_set_from_pap_bytes(&bytes, &skeleton),
            Err(AnimationError::HavokDecode(_))
        ));

        let mut bytes = structurally_valid_pap_with_garbage_havok();
        bytes.truncate(26 + 20); // 名表截断
        assert!(matches!(
            load_animation_set_from_pap_bytes(&bytes, &skeleton),
            Err(AnimationError::HavokDecode(_))
        ));
    }

    #[test]
    fn load_rejects_missing_tagfile_magic() {
        let skeleton = test_skeleton();
        let mut bytes = structurally_valid_pap_with_garbage_havok();
        bytes[26 + 40] = 0; // 抹掉 tagfile magic
        assert!(matches!(
            load_animation_set_from_pap_bytes(&bytes, &skeleton),
            Err(AnimationError::HavokDecode(_))
        ));
    }

    #[test]
    fn sample_unknown_index_returns_rest_pose() {
        let skeleton = test_skeleton();
        let mut set = ModelAnimationSet::empty();
        set.animations.push(ModelAnimation {
            name: "dummy".to_string(),
            duration_ms: 1000.0,
        });
        let pose = sample_animation_pose(&set, 0, 500.0, &skeleton);
        assert_eq!(pose, SkeletonPose::rest_pose(&skeleton));
        assert_eq!(pose.bone_count(), 2);
    }

    #[test]
    fn sampled_pose_keeps_body_scaling_on_all_fallback_paths() {
        let mut skeleton = test_skeleton();
        skeleton.bone_names[0] = "n_root".to_string();
        skeleton.body_scaling = Some(crate::assets::racial_scaling::BodyScaling {
            height: 1.5,
            ..crate::assets::racial_scaling::BodyScaling::IDENTITY
        });
        let mut set = ModelAnimationSet::empty();
        set.animations.push(ModelAnimation {
            name: "dummy".to_string(),
            duration_ms: 1000.0,
        });
        let pose = sample_animation_pose(&set, 0, 500.0, &skeleton);
        assert_eq!(pose, skeleton.scaled_rest_pose());
        assert_eq!(
            pose.transform(0).unwrap().scale,
            [1.5; 3],
            "n_root 局部 scale 含身高系数"
        );
    }

    #[test]
    fn animation_joint_matrices_falls_back_to_rest() {
        let skeleton = test_skeleton();
        let mut set = ModelAnimationSet::empty();
        set.animations.push(ModelAnimation {
            name: "dummy".to_string(),
            duration_ms: 1000.0,
        });
        let joint_names = vec!["root".to_string(), "spine".to_string()];
        let mut cache = SkeletonInverseBindCache::new();
        let matrices =
            animation_joint_matrices(&set, 0, 500.0, &skeleton, &joint_names, &mut cache);
        assert_eq!(matrices.len(), 2);
        for matrix in &matrices {
            assert!(
                matrix
                    .iter()
                    .zip(IDENTITY_MAT4.iter())
                    .all(|(a, b)| (a - b).abs() <= 1e-5),
                "rest joint matrix must be identity"
            );
        }
    }

    #[test]
    fn pap_path_candidates_follow_model_type() {
        let character = pap_path_candidates(AnimationSourceKind::Character { race_code: 101 });
        assert_eq!(
            character[0],
            "chara/human/c0101/animation/a0001/bt_common/resident/action.pap"
        );
        assert!(
            character
                .iter()
                .any(|path| path.ends_with("/emote/joy.pap"))
        );
        assert!(
            character
                .iter()
                .any(|path| path.ends_with("/emote/wave.pap"))
        );

        let monster = pap_path_candidates(AnimationSourceKind::Chara {
            model: PackedCharaModelId {
                model_id: 512,
                base_id: 1,
                variant_id: 1,
                chara_type: CharaModelType::Monster,
            },
        });
        assert_eq!(
            monster,
            [
                "chara/monster/m0512/animation/a0001/bt_common/resident/mount.pap",
                "chara/monster/m0512/animation/a0001/bt_common/resident/idle.pap",
            ]
        );

        let demihuman = pap_path_candidates(AnimationSourceKind::Chara {
            model: PackedCharaModelId {
                model_id: 1,
                base_id: 1,
                variant_id: 1,
                chara_type: CharaModelType::Demihuman,
            },
        });
        assert_eq!(
            demihuman[0],
            "chara/demihuman/d0001/animation/a0001/bt_common/resident/mount.pap"
        );

        assert!(
            pap_path_candidates(AnimationSourceKind::Chara {
                model: PackedCharaModelId {
                    model_id: 0,
                    base_id: 1,
                    variant_id: 1,
                    chara_type: CharaModelType::Monster,
                },
            })
            .is_empty()
        );
    }

    #[test]
    fn async_resource_probe_merges_candidates_and_tolerates_missing() {
        use std::collections::HashMap;
        use std::pin::Pin;

        struct MockResource {
            files: HashMap<String, Vec<u8>>,
            reads: Vec<String>,
        }

        impl crate::assets::AsyncGameResource for MockResource {
            type Error = String;
            type ReadFuture<'a>
                = Pin<Box<dyn std::future::Future<Output = Result<Vec<u8>, String>> + 'a>>
            where
                Self: 'a;

            fn read<'a>(&'a mut self, path: &'a str) -> Self::ReadFuture<'a> {
                self.reads.push(path.to_string());
                let result = self
                    .files
                    .get(path)
                    .cloned()
                    .ok_or_else(|| "missing".to_string());
                Box::pin(async move { result })
            }

            fn platform(&self) -> crate::assets::resource::Platform {
                crate::assets::resource::Platform::Win32
            }
        }

        let skeleton = test_skeleton();
        let mut files = HashMap::new();
        files.insert(
            "chara/monster/m0512/animation/a0001/bt_common/resident/mount.pap".to_string(),
            b"garbage".to_vec(),
        );
        let mut resource = MockResource {
            files,
            reads: Vec::new(),
        };
        let set = futures_executor::block_on(load_animation_set_from_async_resource(
            &mut resource,
            AnimationSourceKind::Chara {
                model: PackedCharaModelId {
                    model_id: 512,
                    base_id: 1,
                    variant_id: 1,
                    chara_type: CharaModelType::Monster,
                },
            },
            &skeleton,
        ));
        assert!(set.is_empty(), "garbage pap 不应产生动画");
        assert_eq!(resource.reads.len(), 2, "两个候选都探测");

        let mut resource = MockResource {
            files: HashMap::new(),
            reads: Vec::new(),
        };
        let set = futures_executor::block_on(load_animation_set_from_async_resource(
            &mut resource,
            AnimationSourceKind::Character { race_code: 999 },
            &skeleton,
        ));
        assert!(set.is_empty());
        assert_eq!(resource.reads.len(), 1 + EMOTE_PAP_PROBES.len());
    }
}
