//! Model VFX attachment data and skeleton bind-point resolution.
use crate::assets::avfx::{AvfxFile, VfxBindPoint, VfxBinderTargetSnapshot, VfxRuntime, VfxTextureRgba};

/// Resolve ElementId targets for a single skeleton pose. Results match `points`
/// order and use the skeleton's model coordinates; preview mount offsets are
/// applied separately. These are bone world matrices, not skinning matrices
/// (world * inverse bind). Preserve the complete affine basis, including shear.
/// An unresolved parent uses bone 0, as in the client's attach cache; without
/// any skeleton bones the local matrix remains the preview fallback.
pub fn vfx_bind_point_matrices(
    points: &[VfxBindPoint],
    skeleton: &crate::assets::skeleton::ModelSkeleton,
    pose: &crate::assets::skeleton::SkeletonPose,
) -> Vec<[f32; 16]> {
    let world = crate::assets::skeleton::world_matrices(skeleton, pose);
    points
        .iter()
        .map(|point| bind_point_world_matrix(point, Some(skeleton), &world))
        .collect()
}

pub(crate) fn bind_point_world_matrix(
    point: &VfxBindPoint,
    skeleton: Option<&crate::assets::skeleton::ModelSkeleton>,
    bones: &[[f32; 16]],
) -> [f32; 16] {
    let parent = point
        .parent_bone
        .as_deref()
        .and_then(|name| skeleton?.bone_index(name))
        .unwrap_or(0);
    let local = point.local_matrix();
    bones.get(parent).map_or(local, |bone| {
        crate::assets::skeleton::mat4_mul(*bone, local)
    })
}

/// Convert bone world * ElementId local matrices into an explicit target
/// provider. Preserve all affine columns, including mirrored/sheared axes.
pub fn bind_point_pose_targets(
    points: &[VfxBindPoint],
    skeleton: &crate::assets::skeleton::ModelSkeleton,
    pose: &crate::assets::skeleton::SkeletonPose,
) -> Result<Vec<VfxBinderTargetSnapshot>, String> {
    let matrices = vfx_bind_point_matrices(points, skeleton, pose);
    VfxRuntime::bind_point_matrix_targets(points, &matrices)
}

/// 模型挂载的常驻 VFX 数据：解析后的 avfx 子集 + 解码好的颜色贴图。
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVfxData {
    /// 命中的 avfx 资源路径（例如 `chara/weapon/.../vfx/eff/vw####.avfx`）。
    pub avfx_path: String,
    /// IMC 里的 VfxId。
    pub vfx_id: u8,
    /// 目标 MDL 的绑点表（ElementId id → 模型空间偏移）。
    /// avfx Binder 的 `BPID` 经它解析成位置；空表时全部按原点。
    pub bind_points: Vec<VfxBindPoint>,
    /// This MDL owner's base skeleton, loaded from game resources. Transient
    /// pose data is not part of serialized asset snapshots.
    #[serde(skip)]
    pub skeleton: Option<crate::assets::skeleton::ModelSkeleton>,
    pub file: AvfxFile,
    /// 按文件 `Tex` 块顺序解码的贴图（RGBA8，数组贴图取第 0 层，cube 保留六面）；解码失败的项以
    /// `diagnostics` 记录、此处缺位（渲染端按索引回退程序化贴图）。
    pub textures: Vec<Option<VfxTextureRgba>>,
    pub diagnostics: Vec<String>,
}

impl ModelVfxData {
    /// Resolve raw ElementId matrices in the owning model's coordinates. The
    /// Binder applies bFTO/query scaling later; do not normalize here or use
    /// skinning matrices. Preview layout translation is applied when drawing.
    pub fn binder_targets_for_pose(
        &self,
        pose: &crate::assets::skeleton::SkeletonPose,
    ) -> Result<Vec<crate::assets::avfx::VfxBinderTargetSnapshot>, String> {
        let skeleton = self
            .skeleton
            .as_ref()
            .ok_or("VFX owner skeleton unavailable")?;
        bind_point_pose_targets(
            &self.bind_points,
            skeleton,
            pose,
        )
    }

    /// 构建常驻采样运行时（携带模型绑点表）。
    pub fn runtime(&self) -> crate::assets::avfx::VfxRuntime {
        crate::assets::avfx::VfxRuntime::with_bind_points(&self.file, &self.bind_points)
    }
}

fn serialize_opt_mat4<S: serde::Serializer>(
    value: &Option<glam::Mat4>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::Serialize;
    value.map(|m| m.to_cols_array()).serialize(serializer)
}

/// A mounted effect and the successfully loaded MDL that owns its bind points.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVfxAttachment {
    pub model_path: String,
    pub data: ModelVfxData,
    /// Optional model-local affine placement (e.g. composed SGB SharedGroup × VFX transform).
    #[serde(
        default,
        serialize_with = "serialize_opt_mat4",
        skip_serializing_if = "Option::is_none"
    )]
    pub local_transform: Option<glam::Mat4>,
    /// Optional normalized RGBA document color multiplier (e.g. SGB VFX color `[u8; 4]` / 255).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[f32; 4]>,
    /// Optional playback speed multiplier (e.g. SGB VFX `speed`; defaults to 1.0 when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<f32>,
}

/// Effects on distinct loaded primary/secondary models. Each AVFX keeps
/// its own node, texture and model index spaces.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVfxAttachments {
    pub attachments: Vec<ModelVfxAttachment>,
    /// Loaded MDLs belonging to the caster's model slots, including pieces without a mount.
    pub model_skin_targets: ModelVfxModelTargets,
    /// Mount failures retained when another attachment loaded successfully.
    pub diagnostics: Vec<String>,
}

/// One limitation shared by multiple particles or mounts. Keep the original
/// messages with their resource paths for diagnosis; only the summary merges
/// particle indices. Distinct parameter values remain distinct limitations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelVfxDiagnosticGroup {
    pub message: String,
    pub details: Vec<String>,
}

fn diagnostic_without_particle_index(message: &str) -> String {
    let Some(rest) = message.strip_prefix("Ptcl[") else {
        return message.to_owned();
    };
    let Some((index, rest)) = rest.split_once(']') else {
        return message.to_owned();
    };
    if index.is_empty() || !index.bytes().all(|byte| byte.is_ascii_digit()) {
        return message.to_owned();
    }
    format!("Ptcl[]{rest}")
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelVfxModelTargets {
    /// Drawn MDLs composing the character model in target slot zero.
    pub body: Vec<String>,
    pub weapon: Option<String>,
    pub off_hand: Option<String>,
    /// Character summon slot selected by Aura/Dissolve bit 3.
    pub summon: Option<String>,
}

impl ModelVfxModelTargets {
    /// Loaded MDLs selected by the body, hand and summon bits, in slot order.
    pub fn model_skin_target_paths(&self, aura_target: i32) -> impl Iterator<Item = (u8, &str)> {
        let body = self.body.iter().map(|p| (1, p.as_str()));
        body.chain(self.weapon.iter().map(|p| (2, p.as_str())))
            .chain(self.off_hand.iter().map(|p| (4, p.as_str())))
            .chain(self.summon.iter().map(|p| (8, p.as_str())))
            .filter(move |(bit, _)| aura_target & i32::from(*bit) != 0)
    }

    /// A single loaded target, when unambiguous. Use the plural iterator to
    /// route a combined AuraFilter to all of its loaded target slots.
    pub fn model_skin_target_path(&self, aura_target: i32) -> Option<&str> {
        let mut paths = self.model_skin_target_paths(aura_target);
        let (_, first) = paths.next()?;
        paths.next().is_none().then_some(first)
    }

}

impl ModelVfxAttachments {
    pub fn all_diagnostics(&self) -> impl Iterator<Item = String> + '_ {
        self.diagnostics
            .iter()
            .cloned()
            .chain(self.attachments.iter().flat_map(|attachment| {
                attachment
                    .data
                    .diagnostics
                    .iter()
                    .chain(&attachment.data.file.warnings)
                    .map(move |message| {
                        format!(
                            "{} ({}): {message}",
                            attachment.model_path, attachment.data.avfx_path,
                        )
                    })
            }))
    }

    pub fn diagnostic_groups(&self) -> Vec<ModelVfxDiagnosticGroup> {
        let mut groups: Vec<ModelVfxDiagnosticGroup> = Vec::new();
        let mut add = |message: &str, detail: String| {
            let key = diagnostic_without_particle_index(message);
            if let Some(group) = groups.iter_mut().find(|group| group.message == key) {
                group.details.push(detail);
            } else {
                groups.push(ModelVfxDiagnosticGroup {
                    message: key,
                    details: vec![detail],
                });
            }
        };
        for message in &self.diagnostics {
            add(message, message.clone());
        }
        for attachment in &self.attachments {
            for message in attachment
                .data
                .diagnostics
                .iter()
                .chain(&attachment.data.file.warnings)
            {
                add(
                    message,
                    format!(
                        "{} ({}): {message}",
                        attachment.model_path, attachment.data.avfx_path
                    ),
                );
            }
        }
        groups
    }
}

#[cfg(test)]
mod diagnostic_group_tests {
    use super::*;

    #[test]
    fn repeated_particle_limitations_merge_across_mounts_without_losing_sources() {
        let mut effects = ModelVfxAttachments::default();
        for path in ["main.mdl", "offhand.mdl"] {
            let mut attachment = ModelVfxAttachment::default();
            attachment.model_path = path.to_owned();
            attachment.data.avfx_path = format!("{path}.avfx");
            attachment.data.file.warnings = vec![
                "Ptcl[0].bATM=1 tone-map stage not connected".to_owned(),
                "Ptcl[17].bATM=1 tone-map stage not connected".to_owned(),
                "Ptcl[1].DOTy/DpOf=(2, 0.1) unsupported".to_owned(),
                "Ptcl[2].DOTy/DpOf=(2, 0.2) unsupported".to_owned(),
            ];
            effects.attachments.push(attachment);
        }
        let groups = effects.diagnostic_groups();
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].details.len(), 4);
        assert!(groups[0].details[0].contains("main.mdl (main.mdl.avfx): Ptcl[0]"));
        assert!(groups[0].details[3].contains("offhand.mdl (offhand.mdl.avfx): Ptcl[17]"));
        assert_eq!(
            groups
                .iter()
                .flat_map(|group| group.details.iter())
                .cloned()
                .collect::<std::collections::BTreeSet<_>>(),
            effects.all_diagnostics().collect()
        );
    }

    #[test]
    fn mount_failures_and_malformed_particle_indices_are_preserved() {
        let effects = ModelVfxAttachments {
            diagnostics: vec![
                "main.mdl: missing resource".into(),
                "offhand.mdl: missing resource".into(),
                "Ptcl[x].unknown".into(),
            ],
            ..Default::default()
        };
        let groups = effects.diagnostic_groups();
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[2].message, "Ptcl[x].unknown");
    }
}

#[cfg(test)]
mod bind_point_skeleton_tests {
    use super::*;

    #[test]
    fn model_skin_combined_target_flags_select_each_loaded_weapon_slot() {
        let mut mounts = ModelVfxAttachments {
            model_skin_targets: ModelVfxModelTargets {
                weapon: Some("main.mdl".into()),
                off_hand: Some("sub.mdl".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        for (flags, expected) in [
            (2, vec!["main.mdl"]),
            (4, vec!["sub.mdl"]),
            (6, vec!["main.mdl", "sub.mdl"]),
            (7, vec!["main.mdl", "sub.mdl"]),
            (0x406, vec!["main.mdl", "sub.mdl"]),
            (16, vec![]),
        ] {
            assert_eq!(
                mounts.model_skin_targets.model_skin_target_paths(flags).map(|(_, p)| p).collect::<Vec<_>>(),
                expected
            );
        }
        assert_eq!(mounts.model_skin_targets.model_skin_target_path(6), None);
        mounts.model_skin_targets.off_hand = None;
        assert_eq!(
            mounts.model_skin_targets.model_skin_target_paths(6).map(|(_, p)| p).collect::<Vec<_>>(),
            ["main.mdl"]
        );
        assert_eq!(mounts.model_skin_targets.model_skin_target_path(6), Some("main.mdl"));
    }
    #[test]
    fn element_target_pose_keeps_parent_basis_and_uses_root_for_unknown_bones() {
        use crate::assets::skeleton::{BoneTransform, ModelSkeleton, SkeletonPose, quat_from_axis_angle};
        let skeleton = ModelSkeleton {
            body_scaling: None,
            bone_names: vec!["root".into(), "tip".into()],
            parent_indices: vec![-1, 0],
            rest_pose: vec![
                BoneTransform {
                    translation: [10.0, 20.0, 30.0],
                    scale: [2.0, 3.0, 4.0],
                    ..BoneTransform::IDENTITY
                },
                BoneTransform {
                    translation: [1.0, 2.0, 3.0],
                    rotation: quat_from_axis_angle([0.0, 0.0, 1.0], std::f32::consts::FRAC_PI_2),
                    ..BoneTransform::IDENTITY
                },
            ],
        };
        let point = VfxBindPoint {
            id: 3,
            parent_bone: Some("tip".into()),
            translate: [1.0, 2.0, 3.0],
            rotate: [std::f32::consts::FRAC_PI_2, 0.0, 0.0],
        };
        let points = [
            point.clone(),
            VfxBindPoint {
                parent_bone: Some("absent".into()),
                ..point.clone()
            },
            VfxBindPoint {
                parent_bone: None,
                ..point
            },
        ];
        let matrices =
            vfx_bind_point_matrices(&points, &skeleton, &SkeletonPose::rest_pose(&skeleton));
        let expected = [
            [
                0.0, 3.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 2.0, 0.0, 0.0, 0.0, 8.0, 29.0, 54.0, 1.0,
            ],
            [
                2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 4.0, 0.0, 0.0, -3.0, 0.0, 0.0, 12.0, 26.0, 42.0, 1.0,
            ],
        ];
        for (actual, expected) in matrices.iter().zip([expected[0], expected[1], expected[1]]) {
            for (a, e) in actual.iter().zip(expected) {
                assert!((a - e).abs() < 1e-5, "{actual:?}");
            }
        }
        // Skinning matrices at rest would be identity and lose both parents.
        assert_ne!(matrices[0], points[0].local_matrix());
        let empty = ModelSkeleton {
            body_scaling: None,
            bone_names: vec![],
            parent_indices: vec![],
            rest_pose: vec![],
        };
        assert_eq!(
            vfx_bind_point_matrices(&points, &empty, &SkeletonPose::new(0)),
            points
                .iter()
                .map(VfxBindPoint::local_matrix)
                .collect::<Vec<_>>()
        );
    }

    /// 构造块：名字按格式反写存储，不足 4 字节补空格。
    #[test]
    fn bone_pose_provider_preserves_shear_mirrors_and_rejects_invalid_target_identity() {
        use crate::assets::{BoneTransform, ModelSkeleton, SkeletonPose, quat_from_axis_angle};
        let skeleton = ModelSkeleton {
            body_scaling: None,
            bone_names: vec!["root".into(), "tip".into()],
            parent_indices: vec![-1, 0],
            rest_pose: vec![
                BoneTransform {
                    translation: [10.0, 20.0, 30.0],
                    scale: [2.0, 3.0, -4.0],
                    ..BoneTransform::IDENTITY
                },
                BoneTransform {
                    translation: [1.0, 2.0, 0.0],
                    rotation: quat_from_axis_angle([0.0, 0.0, 1.0], std::f32::consts::FRAC_PI_4),
                    ..BoneTransform::IDENTITY
                },
            ],
        };
        let point = VfxBindPoint {
            id: 3,
            parent_bone: Some("tip".into()),
            translate: [2.0, 0.0, 0.0],
            rotate: [0.0; 3],
        };
        let pose = SkeletonPose::rest_pose(&skeleton);
        let data = ModelVfxData {
            skeleton: Some(skeleton.clone()),
            bind_points: vec![point.clone()],
            ..Default::default()
        };
        let target = data.binder_targets_for_pose(&pose).unwrap()[0];
        let expected = [
            12.0 + 2.0_f32.sqrt() * 2.0,
            26.0 + 2.0_f32.sqrt() * 3.0,
            30.0,
        ];
        for (a, b) in target.matrix.position.into_iter().zip(expected) {
            assert!((a - b).abs() < 1e-5);
        }
        let [x, y, z] = target.matrix.basis;
        let dot: f32 = x.into_iter().zip(y).map(|(a, b)| a * b).sum();
        assert!(
            (dot - 2.5).abs() < 1e-5,
            "raw shear must not be orthogonalized"
        );
        assert_eq!(z, [0.0, 0.0, -4.0]);
        assert!(
            bind_point_pose_targets(&[point.clone(), point.clone()], &skeleton, &pose)
                .unwrap_err()
                .contains("duplicate")
        );
        let invalid = VfxBindPoint {
            translate: [f32::INFINITY, 0.0, 0.0],
            ..point
        };
        assert!(
            bind_point_pose_targets(&[invalid], &skeleton, &pose)
                .unwrap_err()
                .contains("finite")
        );
        let serialized = serde_json::to_value(&data).unwrap();
        assert!(
            serialized.get("skeleton").is_none(),
            "transient skeleton must not enter asset snapshots"
        );
    }

}
