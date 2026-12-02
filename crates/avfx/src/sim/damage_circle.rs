//! Action-listener BPTP=2. The character draw object queries its posed model
//! bounds along the segment from the incoming reference point to ElementId 29.
use super::{VfxBinderListener, VfxBinderMatrix, VfxBinderObjectSnapshot, cross};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub struct VfxDamageCircleBox {
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Posed bone-to-world matrix. Box coordinates are bone-local.
    pub transform: VfxBinderMatrix,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VfxDamageCircleModel {
    pub center: [f32; 3],
    pub rotation: [f32; 4],
    pub bounds: VfxDamageCircleGeometry,
}

#[derive(Clone, Debug, PartialEq)]
pub enum VfxDamageCircleGeometry {
    BoneBoxes(Vec<VfxDamageCircleBox>),
    /// Human draw object's +0xa0 implementation when draw+0x2ac exceeds two.
    HumanSphere {
        center: [f32; 3],
        radius: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum VfxDamageCircleSource {
    /// An observed final listener result, including the command matrix.
    Resolved(Option<VfxBinderMatrix>),
    Model(Arc<VfxDamageCircleModel>),
}

impl VfxDamageCircleSource {
    pub(super) fn query(
        &self,
        listener: Option<&VfxBinderListener>,
        caster: Option<VfxBinderObjectSnapshot>,
        target: Option<VfxBinderObjectSnapshot>,
    ) -> Option<VfxBinderMatrix> {
        if matches!(listener, Some(VfxBinderListener::Character)) {
            return None;
        }
        match self {
            Self::Resolved(result) => *result,
            Self::Model(model) => {
                let VfxBinderListener::Action { command_matrix, .. } = listener? else {
                    return None;
                };
                let target = target?;
                let position = target.logical_position.unwrap_or(target.position);
                let reference = if let Some(caster) =
                    caster.map(|o| o.logical_position.unwrap_or(o.position))
                    && length(sub(caster, position)) > 0.05
                {
                    caster
                } else {
                    // The client builds a horizontal unit vector from game-object yaw.
                    let [x, y, z, w] = target.quaternion;
                    let yaw = (2. * (w * y + x * z)).atan2(1. - 2. * (x * x + y * y));
                    let (sin, cos) = yaw.sin_cos();
                    [
                        position[0] + 1000. * sin,
                        position[1],
                        position[2] + 1000. * cos,
                    ]
                };
                Some(model.frame(reference).transform_matrix(*command_matrix))
            }
        }
    }
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(v: [f32; 3]) -> f32 {
    dot(v, v).sqrt()
}

impl VfxDamageCircleBox {
    // 0x1402737c0. Transform both endpoints into the box's local space.
    // Entering at t=0 counts when the reference lies inside.
    fn entry(&self, reference: [f32; 3], center: [f32; 3]) -> Option<f32> {
        let [x, y, z] = self.transform.basis;
        if length(x) * length(y) * length(z) <= f32::EPSILON {
            return None;
        }
        let rows = [cross(y, z), cross(z, x), cross(x, y)];
        let determinant = dot(x, rows[0]);
        if determinant == 0. {
            return None;
        }
        let local = |p| rows.map(|row| dot(row, sub(p, self.transform.position)) / determinant);
        let start = local(reference);
        let delta = sub(local(center), start);
        let mut enter = 0.0_f32;
        let mut exit = 1.0_f32;
        for i in 0..3 {
            if delta[i].abs() <= f32::EPSILON {
                if !(self.min[i]..=self.max[i]).contains(&start[i]) {
                    return None;
                }
            } else {
                let inv = delta[i].recip();
                let a = (self.min[i] - start[i]) * inv;
                let b = (self.max[i] - start[i]) * inv;
                enter = enter.max(a.min(b));
                exit = exit.min(a.max(b));
                if enter > exit {
                    return None;
                }
            }
        }
        Some(enter)
    }
}

impl VfxDamageCircleModel {
    pub fn validate(&self) -> Result<(), String> {
        VfxBinderObjectSnapshot {
            position: self.center,
            quaternion: self.rotation,
            ..VfxBinderObjectSnapshot::IDENTITY
        }
        .validate()?;
        let valid = match &self.bounds {
            VfxDamageCircleGeometry::BoneBoxes(boxes) => boxes.iter().all(|b| {
                b.min
                    .into_iter()
                    .zip(b.max)
                    .all(|(min, max)| min.is_finite() && max.is_finite() && min <= max)
                    && b.transform
                        .basis
                        .into_iter()
                        .flatten()
                        .chain(b.transform.position)
                        .all(f32::is_finite)
            }),
            VfxDamageCircleGeometry::HumanSphere { center, radius } => {
                center.iter().all(|x| x.is_finite()) && radius.is_finite() && *radius >= 0.
            }
        };
        if !valid {
            return Err("invalid DamageCircle model bounds".into());
        }
        Ok(())
    }

    fn frame(&self, reference: [f32; 3]) -> VfxBinderMatrix {
        let delta = sub(self.center, reference);
        let entry = match &self.bounds {
            VfxDamageCircleGeometry::BoneBoxes(boxes) => boxes
                .iter()
                .filter_map(|b| b.entry(reference, self.center))
                .reduce(f32::min),
            VfxDamageCircleGeometry::HumanSphere { center, radius } => {
                // 0x1404414ec checks both intersections against the finite
                // segment. Two endpoints inside the sphere produce a miss.
                let distance = length(delta);
                let direction = delta.map(|x| x / distance);
                let from_center = sub(reference, *center);
                let b = dot(direction, from_center);
                let c = dot(from_center, from_center) - radius * radius;
                let discriminant = b * b - c;
                if distance > 0.0 && !(c > 0.0 && b > 0.0) && discriminant >= 0.0 {
                    let root = discriminant.sqrt();
                    [-b - root, -b + root]
                        .into_iter()
                        .any(|t| (0.0..=distance).contains(&t))
                        .then(|| 1.0 - 0.4 * radius / distance)
                } else {
                    None
                }
            }
        };
        let position = entry.map_or(self.center, |t| {
            std::array::from_fn(|i| reference[i] + t * delta[i])
        });
        let z = [
            position[0] - self.center[0],
            0.,
            position[2] - self.center[2],
        ];
        let norm2 = dot(z, z);
        let basis = if norm2 <= f32::EPSILON {
            VfxBinderObjectSnapshot {
                quaternion: self.rotation,
                ..VfxBinderObjectSnapshot::IDENTITY
            }
            .matrix()
            .basis
        } else {
            let z = z.map(|a| a * norm2.sqrt().recip());
            let right = [z[2], 0., -z[0]];
            let inv_right_length = length(right).recip();
            let right = right.map(|a| a * inv_right_length);
            [right, cross(z, right), z]
        };
        VfxBinderMatrix { basis, position }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_sphere_uses_native_segment_crossings_and_surface_offset() {
        // Full 14038cdb0 -> Human 140441250, draw+0x2ac = 3, EID29
        // at (0.25,1,-0.3), draw rotated 90 degrees about Y.
        let center = [0.25, 1., -0.3];
        let rotation = [0., 0.70710677, 0., 0.70710677];
        for (reference, sphere_center, radius, expected, forward) in [
            (
                [3., 2., 6.],
                center,
                1.5,
                [0.4875331, 1.0863757, 0.24416637],
                [0.40005574, 0., 0.91649073],
            ),
            (
                [-8., 0., 3.],
                [-3., 0.5, 1.],
                0.8,
                [-0.04524851, 0.9642123, -0.1819005],
                [-0.92847657, 0., 0.37139097],
            ),
            ([0.4, 1., -0.3], center, 1.5, center, [1., 0., 0.]),
            ([-8., 0., 3.], [10., 2., 10.], 1.5, center, [1., 0., 0.]),
            (center, center, 0.5, center, [1., 0., 0.]),
        ] {
            let model = VfxDamageCircleModel {
                center,
                rotation,
                bounds: VfxDamageCircleGeometry::HumanSphere {
                    center: sphere_center,
                    radius,
                },
            };
            let frame = model.frame(reference);
            for (value, observed) in frame
                .position
                .into_iter()
                .chain(frame.basis[2])
                .zip(expected.into_iter().chain(forward))
            {
                assert!((value - observed).abs() < 2e-5, "{reference:?}: {frame:?}");
            }
        }
    }

    #[test]
    fn posed_model_output_matches_the_native_action_listener() {
        // Captured by executing 0x14038cdb0 through the real GameObject,
        // CharacterBase and Model intersection routines with supplied poses.
        let bounds = vec![
            VfxDamageCircleBox {
                min: [-1., 0., -1.],
                max: [1., 2., 1.],
                transform: VfxBinderMatrix::IDENTITY,
            },
            VfxDamageCircleBox {
                min: [-1., -0.5, -0.5],
                max: [0.5, 1., 0.5],
                transform: VfxBinderMatrix {
                    basis: [[-1., 0.2, 0.], [0., 2., 0.], [0.1, 0., 1.]],
                    position: [0.75, 1., -0.5],
                },
            },
        ];
        #[derive(Debug)]
        struct Empty;
        impl super::super::VfxGroundRaycast for Empty {
            fn hit_segment(&self, _: [f32; 3], _: [f32; 3]) -> Option<super::super::VfxGroundHit> {
                None
            }
        }
        let listener = VfxBinderListener::Action {
            caster_point: -1,
            target_points: vec![],
            command_matrix: VfxBinderMatrix::IDENTITY,
            collision: Arc::new(Empty),
        };
        for (name, caster, rot, yaw, expected) in [
            (
                "front",
                [3.0, 2.0, 6.0],
                [0.0, 0.0, 0.0, 1.0],
                0.0_f32,
                [
                    0.91649085,
                    0.0,
                    -0.40005571,
                    0.0,
                    1.0000001,
                    0.0,
                    0.40005571,
                    0.0,
                    0.91649085,
                    0.81746054,
                    1.2063493,
                    1.0,
                ],
            ),
            (
                "mirror",
                [9.0, 1.4, -0.42],
                [0.0, 0.0, 0.0, 1.0],
                0.0_f32,
                [
                    -0.013712997,
                    0.0,
                    -0.99990606,
                    0.0,
                    1.0,
                    0.0,
                    0.99990594,
                    0.0,
                    -0.013712995,
                    1.7679181,
                    1.0693905,
                    -0.32081717,
                ],
            ),
            (
                "side",
                [-8.0, 0.0, 3.0],
                [0.0, 0.0, 0.0, 1.0],
                0.0_f32,
                [
                    0.3713907,
                    0.0,
                    0.92847669,
                    0.0,
                    1.0,
                    0.0,
                    -0.92847669,
                    0.0,
                    0.3713907,
                    -1.0,
                    0.84848487,
                    0.20000005,
                ],
            ),
            (
                "above",
                [0.0, 9.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
                0.0_f32,
                [
                    0.76822126,
                    0.0,
                    0.64018446,
                    0.0,
                    1.0,
                    0.0,
                    -0.64018446,
                    0.0,
                    0.76822126,
                    0.21875,
                    2.0,
                    -0.26250002,
                ],
            ),
            (
                "inside",
                [0.25, 1.45, -0.3],
                [0.0, 0.0, 0.0, 1.0],
                0.0_f32,
                [
                    1.0,
                    0.0,
                    0.0,
                    0.0,
                    1.0,
                    0.0,
                    0.0,
                    0.0,
                    1.0,
                    0.25,
                    1.45,
                    -0.30000001,
                ],
            ),
            (
                "empty",
                [2.0, 4.0, 3.0],
                [0.0, 0.70710677, 0.0, 0.70710677],
                0.0_f32,
                [
                    5.9604645e-08,
                    0.0,
                    -0.99999994,
                    0.0,
                    1.0,
                    0.0,
                    0.99999994,
                    0.0,
                    5.9604645e-08,
                    0.25,
                    1.0,
                    -0.30000001,
                ],
            ),
            (
                "coincident",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0],
                0.8_f32,
                [
                    0.6970036,
                    0.0,
                    -0.71706772,
                    0.0,
                    1.0000001,
                    0.0,
                    0.71706772,
                    0.0,
                    0.6970036,
                    0.99993896,
                    0.99895418,
                    0.42895508,
                ],
            ),
        ] {
            let model = VfxDamageCircleModel {
                center: [0.25, 1., -0.3],
                rotation: rot,
                bounds: VfxDamageCircleGeometry::BoneBoxes(if name == "empty" {
                    vec![]
                } else {
                    bounds.clone()
                }),
            };
            let (sin, cos) = (yaw * 0.5).sin_cos();
            let target = VfxBinderObjectSnapshot {
                quaternion: [0., sin, 0., cos],
                ..VfxBinderObjectSnapshot::IDENTITY
            };
            let caster = VfxBinderObjectSnapshot {
                position: caster,
                ..VfxBinderObjectSnapshot::IDENTITY
            };
            let result = VfxDamageCircleSource::Model(Arc::new(model))
                .query(Some(&listener), Some(caster), Some(target))
                .unwrap();
            for (value, reference) in result
                .basis
                .into_iter()
                .flatten()
                .chain(result.position)
                .zip(expected)
            {
                assert!(
                    (value - reference).abs() < 2e-4,
                    "{name}: {result:?} differs from {expected:?}"
                );
            }
        }
    }
}
