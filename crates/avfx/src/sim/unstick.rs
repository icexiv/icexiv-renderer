use super::{EmitterBase, cross, lerp, quat_from_euler, rotation_scale_basis};

/// The three vectors returned by the emitter's +d8 getter for PICd=8/9.
/// Detachment interpolates these independently, including the Euler angles.
#[derive(Clone, Copy, Debug)]
pub(super) struct ParentSrt {
    scale: [f32; 3],
    rotation: [f32; 3],
    position: [f32; 3],
}

impl ParentSrt {
    /// 2026.11.03 client, 14037df10. The determinant sign belongs to X.
    /// Both asin inputs use the signed X length, even for nonuniform scales.
    pub(super) fn read(parent: EmitterBase) -> Self {
        let [x, y, z] = parent.linear;
        let mut scale = parent
            .linear
            .map(|[a, b, c]| ((a * a + b * b) + c * c).sqrt());
        let normal = cross(y, z);
        if (normal[0] * x[0] + normal[1] * x[1]) + normal[2] * x[2] < 0.0 {
            scale[0] = -scale[0];
        }
        let pitch = (-x[2] / scale[0]).clamp(-1.0, 1.0).asin();
        let cosine = pitch.cos();
        let rotation = if cosine.abs() < 1e-4 {
            [0.0, pitch, (-y[0]).atan2(y[1])]
        } else {
            let roll = (y[2] / scale[0] / cosine).clamp(-1.0, 1.0).asin();
            [
                if z[2] < 0.0 {
                    std::f32::consts::PI - roll
                } else {
                    roll
                },
                pitch,
                x[1].atan2(x[0]),
            ]
        };
        Self {
            scale,
            rotation,
            position: parent.position,
        }
    }

    /// 1403cdd9d (emitter), 1403e2f81 (particle). A particle snaps to the
    /// target rotation when the Euler delta crosses 3 radians.
    pub(super) fn advance(
        self,
        target: Self,
        age: f32,
        life: f32,
        unstick: f32,
        particle: bool,
    ) -> Self {
        let weight = 1.0 - (age * unstick) / life;
        if particle {
            if weight <= 0.0 {
                return self;
            }
            if weight >= 1.0 {
                return target;
            }
        }
        let weight = if weight < 0.0 { 0.0 } else { weight };
        let blend = |a: [f32; 3], b: [f32; 3]| std::array::from_fn(|i| lerp(a[i], b[i], weight));
        let mut rotation = blend(self.rotation, target.rotation);
        if particle {
            let [x, y, z] = std::array::from_fn(|i| target.rotation[i] - self.rotation[i]);
            if ((x * x + y * y) + z * z).sqrt() > 3.0 {
                rotation = target.rotation;
            }
        }
        Self {
            scale: blend(self.scale, target.scale),
            rotation,
            position: blend(self.position, target.position),
        }
    }

    pub(super) fn apply(self, parent: EmitterBase) -> EmitterBase {
        let orientation = quat_from_euler(0, self.rotation);
        EmitterBase {
            position: self.position,
            scale: self.scale,
            orientation,
            rotation_z: self.rotation[2],
            linear: rotation_scale_basis(orientation, self.scale),
            ..parent
        }
    }
}

/// Latest input retained for a continuously scheduled child. The clock is
/// elapsed time since this particular birth, before local loop writeback.
#[derive(Clone, Copy, Debug)]
pub(super) struct InputSample {
    frame: f32,
    value: ParentSrt,
}

#[derive(Clone, Copy)]
pub(super) struct ContinuousLink {
    pub(super) coefficient: f32,
    pub(super) prior: Option<InputSample>,
    pub(super) advance: bool,
}

impl ContinuousLink {
    pub(super) fn sample(
        self,
        frame: f32,
        clock: super::InstanceClock,
        birth: EmitterBase,
        now: EmitterBase,
        particle: bool,
    ) -> InputSample {
        if let Some(previous) = self.prior {
            if !self.advance && previous.frame == frame {
                return previous;
            }
        }
        let old = self
            .prior
            .filter(|step| step.frame <= frame)
            .map_or_else(|| ParentSrt::read(birth), |step| step.value);
        let value = old.advance(
            ParentSrt::read(now),
            clock.age(frame),
            clock.life,
            self.coefficient,
            particle,
        );
        InputSample { frame, value }
    }
}

impl InputSample {
    pub(super) fn value(self) -> ParentSrt {
        self.value
    }
}

pub(super) type SampleMap = std::collections::HashMap<(bool, u64), InputSample>;

pub(super) fn enabled(item: &crate::parser::AvfxEmitterItem) -> bool {
    matches!(item.parent_influence_coord, 8 | 9) && item.influence_coord_unstickiness != 0.0
}

pub(super) struct InputHistory<'a> {
    pub(super) previous: &'a SampleMap,
    pub(super) next: Option<&'a mut SampleMap>,
}

impl InputHistory<'_> {
    pub(super) fn link(
        &self,
        item: &crate::parser::AvfxEmitterItem,
        particle: bool,
        seed: u64,
    ) -> Option<ContinuousLink> {
        enabled(item).then(|| ContinuousLink {
            coefficient: item.influence_coord_unstickiness,
            prior: self.previous.get(&(particle, seed)).copied(),
            advance: self.next.is_some(),
        })
    }

    pub(super) fn retain(&mut self, particle: bool, seed: u64, sample: InputSample) {
        if let Some(next) = self.next.as_mut() {
            if next.len() < super::trace::OPERATION_LIMIT {
                next.insert((particle, seed), sample);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_x_mirror_and_normalizes_euler_inputs_with_signed_x_length() {
        let mut parent = EmitterBase::root([1.0, 2.0, 3.0]);
        parent.linear = [[-2.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 4.0]];
        let value = ParentSrt::read(parent);
        assert_eq!(value.scale, [-2.0, 3.0, 4.0]);
        assert_eq!(value.rotation, [0.0, 0.0, std::f32::consts::PI]);
        assert_eq!(value.position, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn emitter_extrapolates_negative_coefficients_and_particle_snaps_euler_discontinuity() {
        let initial = ParentSrt::read(EmitterBase::root([0.0; 3]));
        let target = ParentSrt {
            position: [8.0; 3],
            rotation: [3.1, 0.0, 0.0],
            scale: [2.0; 3],
        };
        let particle = initial.advance(target, 1.0, 2.0, 1.0, true);
        assert_eq!(particle.rotation, target.rotation);
        assert_eq!(particle.position, [4.0; 3]);
        assert_eq!(particle.scale, [1.5; 3]);
        assert_eq!(
            initial.advance(target, 1.0, 2.0, 1.0, false).rotation[0],
            1.55
        );
        assert_eq!(
            initial.advance(target, 1.0, 2.0, -1.0, false).position,
            [12.0; 3]
        );
        assert_eq!(
            initial.advance(target, 1.0, 2.0, -1.0, true).position,
            [8.0; 3]
        );
    }
}
