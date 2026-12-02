use super::{VfxBinderMatrix, VfxBinderObjectSnapshot, VfxBinderTargetSnapshot};
use std::sync::Arc;

/// First scene surface reached along a world-space segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxGroundHit {
    pub position: [f32; 3],
    /// Unit world-space surface normal used by the particle reflection callback.
    pub normal: [f32; 3],
    pub fraction: f32,
}

pub trait VfxGroundRaycast: std::fmt::Debug + Send + Sync {
    fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<VfxGroundHit>;

    fn hit_y(&self, origin: [f32; 3], end_y: f32) -> Option<f32> {
        self.hit_segment(origin, [origin[0], end_y, origin[2]])
            .map(|hit| hit.position[1])
    }
}

#[derive(Debug, Clone)]
pub enum VfxBinderListener {
    /// The resident model listener returns a failed query for both FitGround and DamageCircle.
    Character,
    /// The C012 creation packet stores this matrix at listener +0x10.
    Action {
        command_matrix: VfxBinderMatrix,
        /// C012 signed point selectors. -1 leaves the AVFX selector in control.
        caster_point: i16,
        target_points: Vec<i16>,
        collision: Arc<dyn VfxGroundRaycast>,
    },
}

impl VfxBinderListener {
    /// The ordinary action object's +0x168 returns a world matrix. Its listener
    /// postmultiplies the per-command transform at +0x10 (0x14038da70).
    pub(super) fn apply_command(&self, matrix: VfxBinderMatrix) -> VfxBinderMatrix {
        match self {
            Self::Character => matrix,
            Self::Action { command_matrix, .. } => matrix.transform_matrix(*command_matrix),
        }
    }

    pub(super) fn origin(&self, object: VfxBinderObjectSnapshot) -> VfxBinderMatrix {
        if let Self::Action { .. } = self
            && let Some(position) = object.logical_position
        {
            return VfxBinderMatrix {
                position,
                ..VfxBinderMatrix::IDENTITY
            };
        }
        self.apply_command(object.matrix())
    }

    /// Ordinary action point getter at 0x14038d100. A missing requested ID
    /// takes the direct 46 fallback, which skips the coordinate correction.
    pub(super) fn element(
        &self,
        id: u32,
        coordinate: i32,
        object: Option<VfxBinderObjectSnapshot>,
        elements: &[VfxBinderTargetSnapshot],
    ) -> Option<VfxBinderMatrix> {
        let Some(matrix) = find_element(elements, id) else {
            return find_element(elements, 46).map(|m| self.apply_command(m));
        };
        let adjusted = object
            .and_then(|o| o.logical_position)
            .and_then(|position| {
                let source = match (id, coordinate as u8 & 3) {
                    (29 | 42 | 45 | 46 | 81, _) => id,
                    (25 | 26 | 30, 1) => 42,
                    (25 | 26 | 30, 2) => 46,
                    _ => return None,
                };
                Some((position, source))
            });
        let matrix = if let Some((logical, source)) = adjusted {
            let anchor = find_element(elements, 71)?;
            let mut selected =
                find_element(elements, source).or_else(|| find_element(elements, 46))?;
            selected.position =
                std::array::from_fn(|i| (selected.position[i] - anchor.position[i]) + logical[i]);
            selected
        } else {
            matrix
        };
        Some(self.apply_command(matrix))
    }

    /// Both 0x14038c6d0 and 0x14038c760 try their own override before BPTP.
    /// A missing requested point tries 46, then resumes the authored selector.
    pub(super) fn point_override(
        &self,
        ordinal: i32,
        coordinate: i32,
        object: Option<VfxBinderObjectSnapshot>,
        elements: &[VfxBinderTargetSnapshot],
    ) -> Option<VfxBinderMatrix> {
        let Self::Action {
            caster_point,
            target_points,
            ..
        } = self
        else {
            return None;
        };
        let id = if ordinal < 0 {
            *caster_point
        } else {
            *target_points.get(ordinal as usize)?
        };
        if id == -1 {
            return None;
        }
        self.element(i32::from(id) as u32, coordinate, object, elements)
    }

    pub(super) fn fit_ground(&self, object: VfxBinderObjectSnapshot) -> Option<VfxBinderMatrix> {
        let Self::Action { collision, .. } = self else {
            return None;
        };
        // 38cae0, ordinary draw object. Apply the listener transform before
        // casting. A miss still succeeds with the entire original matrix.
        let mut matrix = self.origin(object);
        let [x, y, z] = matrix.position;
        if let Some(hit) = collision.hit_y([x, y + 1.0, z], y - 10.0) {
            matrix.position[1] = hit;
        }
        Some(matrix)
    }
}

pub(super) fn find_element(
    elements: &[VfxBinderTargetSnapshot],
    id: u32,
) -> Option<VfxBinderMatrix> {
    elements
        .iter()
        .find(|point| point.id == id)
        .map(|point| point.matrix)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[derive(Debug)]
    struct Ray(Option<f32>);

    impl VfxGroundRaycast for Ray {
        fn hit_segment(&self, origin: [f32; 3], end: [f32; 3]) -> Option<VfxGroundHit> {
            assert_eq!(origin, [1.0, 14.0, 10.0]);
            assert_eq!(end, [1.0, 3.0, 10.0]);
            self.0.map(|y| VfxGroundHit {
                position: [origin[0], y, origin[2]],
                normal: [0., 1., 0.],
                fraction: (y - origin[1]) / (end[1] - origin[1]),
            })
        }
    }

    #[test]
    fn c012_point_overrides_match_native_caster_and_target_dispatch() {
        use crate::{AvfxBinderProperties, AvfxFile, VfxBinderTargetObjectSnapshot, VfxRuntime};
        // Original 14038c6d0/14038c760, including 14038d100, the base game
        // object +0x168, and the ordinary draw object's origin getter.
        let file = AvfxFile::default();
        let object = VfxBinderObjectSnapshot {
            position: [10., 20., 30.],
            ..VfxBinderObjectSnapshot::IDENTITY
        };
        for (caster_id, target_id, ordinal, selector, ids, expected) in [
            (9, 7, -1, 2, &[7, 9, 46][..], [7., 15.5, 6.]),
            (9, 7, 0, 1, &[7, 9, 46], [5., 13.5, 6.]),
            (9, 7, 0, 2, &[46], [44., 52.5, 6.]),
            (9, 7, 0, 3, &[4], [2., 10.5, 6.]),
            (9, 7, 0, 3, &[], [12., 23., 34.]),
            (-1, 7, -1, 3, &[4, 7, 46], [2., 10.5, 6.]),
            (9, -1, 0, 0, &[9, 46], [12., 23., 34.]),
        ] {
            let points: Vec<_> = ids
                .iter()
                .map(|&id| VfxBinderTargetSnapshot {
                    id,
                    matrix: VfxBinderMatrix {
                        basis: [[-1., 0.25, 0.], [0., 2., 0.], [0., 0., 1.5]],
                        position: [id as f32, id as f32, 0.],
                    },
                })
                .collect();
            let runtime = VfxRuntime::new(&file)
                .with_binder_object_snapshot(object)
                .unwrap()
                .with_binder_target_snapshot(&points)
                .unwrap()
                .with_binder_target_objects(&[VfxBinderTargetObjectSnapshot {
                    object: Some(object),
                    targets: points,
                    vfx_scale: 1.,
                }])
                .unwrap()
                .with_binder_listener(VfxBinderListener::Action {
                    caster_point: caster_id,
                    target_points: vec![target_id],
                    command_matrix: VfxBinderMatrix {
                        position: [2., 3., 4.],
                        ..VfxBinderMatrix::IDENTITY
                    },
                    collision: Arc::new(Ray(None)),
                })
                .unwrap();
            let p = AvfxBinderProperties {
                bind_target_point_type: selector,
                bind_point_id: 4,
                ..Default::default()
            };
            let result = runtime.resolved_point_target(&p, false, ordinal).unwrap();
            assert_eq!(result.position, expected);
            if selector == 2 {
                assert!(runtime.supports_damage_circle(ordinal >= 0, 0));
            }
        }
    }

    #[test]
    fn native_element_coordinate_modes_use_the_flagged_game_objects_logical_position() {
        let points = [29, 30, 42, 46, 71].map(|id| VfxBinderTargetSnapshot {
            id,
            matrix: VfxBinderMatrix {
                basis: [[-1., 0.25, 0.], [0., 2., 0.], [0., 0., 1.5]],
                position: [id as f32, id as f32, 0.],
            },
        });
        let listener = VfxBinderListener::Action {
            caster_point: -1,
            target_points: vec![],
            command_matrix: VfxBinderMatrix {
                position: [2., 3., 4.],
                ..VfxBinderMatrix::IDENTITY
            },
            collision: Arc::new(Ray(None)),
        };
        for coordinate in 0..4 {
            for logical_position in [None, Some([100., 150., 200.])] {
                let object = VfxBinderObjectSnapshot {
                    logical_position,
                    ..VfxBinderObjectSnapshot::IDENTITY
                };
                let result = listener
                    .element(30, coordinate, Some(object), &points)
                    .unwrap();
                // Captured from 14038c6d0 and 14038c760 with draw+0x90 bit 20 clear/set.
                let expected = match (logical_position.is_some(), coordinate) {
                    (true, 1) => [69., 127.5, 206.],
                    (true, 2) => [73., 131.5, 206.],
                    _ => [28., 36.5, 6.],
                };
                assert_eq!(result.position, expected);
                assert_eq!(result.basis, points[0].matrix.basis);
            }
        }
    }

    #[test]
    fn native_fit_ground_preserves_the_full_listener_matrix_on_hit_and_miss() {
        // Execute 14038cae0, including the ordinary draw-object transform
        // and 14038da70. Only the game object and raycast callbacks are supplied.
        let command_matrix = VfxBinderMatrix {
            basis: [[1.0, 0.5, 0.0], [0.0, 2.0, 0.0], [0.0, 0.0, 3.0]],
            position: [1.0, 2.0, 3.0],
        };
        let object = VfxBinderObjectSnapshot {
            logical_position: None,
            position: [3.0, 7.0, -2.0],
            quaternion: [0.0, 0.0, 1.0, 0.0],
            scale: [2.0, -3.0, 4.0],
        };
        for (hit, expected_y) in [(None, 13.0), (Some(11.25), 11.25)] {
            let listener = VfxBinderListener::Action {
                command_matrix,
                caster_point: -1,
                target_points: vec![],
                collision: Arc::new(Ray(hit)),
            };
            let actual = listener.fit_ground(object).unwrap();
            assert_eq!(
                actual.basis,
                [[-2.0, 1.5, 0.0], [0.0, 6.0, 0.0], [0.0, 0.0, 12.0]]
            );
            assert_eq!(actual.position, [1.0, expected_y, 10.0]);
        }
        assert_eq!(VfxBinderListener::Character.fit_ground(object), None);
    }
}
