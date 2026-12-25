//! An instance owns its actuator, never the immutable model or its cached pose.
use crate::assets::{
    AsyncResource, LoadedModel, ModelSkeleton, SkeletonPose,
    formats::gmp::{Gimmick, Gmp, PATH},
};
use glam::Quat;

pub(super) async fn load(
    source: &impl AsyncResource,
    model: &LoadedModel,
) -> anyhow::Result<Option<Gimmick>> {
    let Some(set) = model
        .meshes
        .iter()
        .find_map(|mesh| crate::assets::model::helmet_set(&mesh.path))
    else {
        return Ok(None);
    };
    load_set(source, set).await
}

pub(super) async fn load_set(
    source: &impl AsyncResource,
    set: u16,
) -> anyhow::Result<Option<Gimmick>> {
    let raw = match source.read(PATH).await {
        Ok(b) => b,
        Err(crate::assets::resource::ResourceError::FileNotFound { .. }) => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    Ok(Gmp::parse(&raw)
        .map_err(anyhow::Error::msg)?
        .lookup(set)
        .filter(|g| g.enabled()))
}

/// Physical state of an enabled helmet mechanism on one entity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VisorState {
    /// Unwrapped local +Z angles in radians, ordered va, vb, vc.
    pub angles: [f32; 3],
    pub scalar: f32,
    pub transitioning: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Visor {
    pub entry: Gimmick,
    pub angles: [f32; 3],
    pub scalar: f32,
    last_tick: u64,
}

impl Visor {
    pub fn new(entry: Gimmick, tick: u64) -> Self {
        Self {
            entry,
            angles: [0.; 3],
            scalar: entry.scalar(false),
            last_tick: tick,
        }
    }
    pub fn state(self, open: bool) -> VisorState {
        let goal = if open { self.entry.radians() } else { [0.; 3] };
        VisorState {
            angles: self.angles,
            scalar: self.scalar,
            transitioning: self.angles != goal || self.scalar != self.entry.scalar(open),
        }
    }
    pub fn step(&mut self, tick: u64, open: bool, immediate: bool) -> bool {
        let dt = tick.saturating_sub(self.last_tick) as f32 / 60.;
        self.last_tick = tick;
        self.advance(dt, open, immediate)
    }
    pub fn advance(&mut self, dt: f32, open: bool, immediate: bool) -> bool {
        let approach = |v: f32, goal: f32, speed: f32| {
            let limit = speed * dt;
            if immediate || speed <= 0. || (goal - v).abs() <= limit {
                goal
            } else {
                v + (goal - v).clamp(-limit, limit)
            }
        };
        let prev = self.angles;
        let targets = if open { self.entry.radians() } else { [0.; 3] };
        let speed = self.entry.angular_speed();
        for (v, goal) in self.angles.iter_mut().zip(targets) {
            *v = approach(*v, goal, speed);
        }
        if self.entry.scalar_byte() != 0xaa {
            self.scalar = approach(
                self.scalar,
                self.entry.scalar(open),
                self.entry.scalar_speed(),
            );
        }
        prev != self.angles
    }
}

pub(super) const JOINTS: [&str; 3] = ["j_ex_met_va", "j_ex_met_vb", "j_ex_met_vc"];

/// The SKLB reader preserves Havok XYZW and local XYZ without a basis flip.
/// Compose in local space before parent multiplication and inverse bind.
pub(super) fn posed<'a>(
    sk: &ModelSkeleton,
    base: &'a SkeletonPose,
    angles: [f32; 3],
) -> std::borrow::Cow<'a, SkeletonPose> {
    let mut pose = std::borrow::Cow::Borrowed(base);
    for (name, theta) in JOINTS.into_iter().zip(angles) {
        if theta == 0. {
            continue;
        }
        let Some(index) = sk.bone_index(name) else {
            continue;
        };
        let Some(rotation) = base.transform(index).map(|t| t.rotation) else {
            continue;
        };
        let q = Quat::from_array(rotation) * Quat::from_rotation_z(theta);
        pose.to_mut()
            .set_rotation(index, q.to_array())
            .expect("resolved visor joint");
    }
    pose
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visor_unwrapped_and_reversible() {
        let mut visor = Visor::new(Gimmick(0xaa000005f3), 0);
        visor.step(8, true, false);
        assert!((visor.angles[0] - 25. * 8. / 60.).abs() < 1e-5);
        visor.step(20, true, false);
        assert!((visor.angles[0].to_degrees() - 380.).abs() < 1e-4);
        visor.step(22, false, false);
        let mid = visor.angles;
        visor.step(22, false, false);
        assert_eq!(visor.angles, mid);
        visor.step(24, true, false);
        assert!((visor.angles[0].to_degrees() - 380.).abs() < 1e-4);
        visor.step(24, false, true);
        assert_eq!(visor.angles, [0.; 3]);
        let mut scalar = Visor::new(Gimmick(0x3a00000003), 0);
        scalar.step(4, true, false);
        assert!((scalar.scalar - 2. / 3.).abs() < 1e-6);
        scalar.step(9, true, false);
        assert_eq!(scalar.scalar, 0.3);
        scalar.step(18, false, false);
        assert_eq!(scalar.scalar, 1.);
    }
    #[test]
    fn visor_local_postmultiply_no_accumulation() {
        let sk = ModelSkeleton {
            bone_names: JOINTS.map(String::from).to_vec(),
            parent_indices: vec![-1; 3],
            rest_pose: vec![crate::assets::BoneTransform::IDENTITY; 3],
            body_scaling: None,
        };
        let mut base = SkeletonPose::rest_pose(&sk);
        let q = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
        base.set_rotation(0, q.to_array()).unwrap();
        let angles = Gimmick(0xaa12c4b16b).radians();
        let a = posed(&sk, &base, angles);
        assert_eq!(a, posed(&sk, &base, angles));
        let w = crate::assets::world_matrices(&sk, &a);
        let x = glam::Mat4::from_cols_array(&w[0]).transform_vector3(glam::Vec3::X);
        assert!(x.distance(glam::Vec3::Z) < 1e-5, "{x:?}");
        for i in 1..3 {
            let axis = glam::Mat4::from_cols_array(&w[i]).transform_vector3(glam::Vec3::X);
            assert!((axis.y - 75f32.to_radians().sin()).abs() < 1e-5);
        }
        assert_eq!(base.transform(0).unwrap().rotation, q.to_array());
    }
}
