//! Explicit result of a scene object's directional Binder query.
use super::*;

#[derive(Deserialize)]
pub struct DirectionalGoalFrame {
    pub occurrence: usize,
    pub binder: usize,
    pub ordinal: usize,
    /// Final listener query matrix, after target virtual +0x1a8 and the
    /// listener transform. Not a bone, ElementId or target object's origin.
    #[serde(flatten)]
    pub result: DirectionalQuery,
}

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum DirectionalQuery {
    Matrix {
        basis: [[f32; 3]; 3],
        position: [f32; 3],
    },
    Missing {
        missing: bool,
    },
}

pub(super) fn targets_directional_point(file: &AvfxFile, index: usize) -> bool {
    file.binders.get(index).is_some_and(|b| {
        b.binder_type != 3
            && [&b.properties_start, &b.properties_goal]
                .into_iter()
                .flatten()
                .any(|p| p.bind_point_type as u8 & 3 == 1 && p.bind_target_point_type == 2)
    })
}

impl DirectionalGoalFrame {
    pub(super) fn resolved(&self) -> Result<Option<VfxBinderMatrix>> {
        ensure!(self.ordinal == 0, "C012 has one target-list ordinal");
        match self.result {
            DirectionalQuery::Matrix { basis, position } => {
                ensure!(
                    basis
                        .into_iter()
                        .flatten()
                        .chain(position)
                        .all(f32::is_finite),
                    "nonfinite directional goal matrix"
                );
                Ok(Some(VfxBinderMatrix { basis, position }))
            }
            DirectionalQuery::Missing { missing } => {
                ensure!(
                    missing,
                    "an unsuccessful directional query must specify missing:true"
                );
                Ok(None)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserves_original_listener_return_and_rejects_unrepresentable_frames() {
        // Lifted original 14033a240 with finalizer 14038da70: provider Y+90,
        // T=(1,2,3), listener diag=(2,3,4), T=(5,6,7).
        let basis = [[0., 0., -2.], [0., 3., 0.], [4., 0., 0.]];
        let position = [8., 8., -2.];
        let mut f = DirectionalGoalFrame {
            occurrence: 0,
            binder: 0,
            ordinal: 0,
            result: DirectionalQuery::Matrix { basis, position },
        };
        let m = f.resolved().unwrap().unwrap();
        assert_eq!(m.position, position);
        for (a, b) in m
            .basis
            .into_iter()
            .flatten()
            .zip(basis.into_iter().flatten())
        {
            assert!((a - b).abs() < 2e-6);
        }
        let mut shear = basis;
        shear[1][2] = 1.;
        f.result = DirectionalQuery::Matrix {
            basis: shear,
            position,
        };
        assert_eq!(f.resolved().unwrap().unwrap().basis, shear);
        shear[1][2] = f32::NAN;
        f.result = DirectionalQuery::Matrix {
            basis: shear,
            position,
        };
        assert!(f.resolved().is_err());
        f.result = DirectionalQuery::Missing { missing: true };
        assert!(f.resolved().unwrap().is_none());
        f.ordinal = 1;
        assert!(f.resolved().is_err());
    }
}
