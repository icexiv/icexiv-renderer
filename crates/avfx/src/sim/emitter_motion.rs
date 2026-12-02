//! Active emitter VR integrates one rotated birth velocity per Numeric callback.
//! The separate straight callback multiplies velocity by the instance delta.
use super::motion::{InjectionInput, injection_add, rotated_injection};
use super::{
    VfxClientRandomState, VfxClientScalarCurveState, VfxClientScalarPairState, VfxClientTrigMode,
};
use crate::parser::{AvfxCurve, AvfxEmitter};

pub(super) fn has_inheriting_items(emitter: &AvfxEmitter) -> bool {
    emitter
        .particle_items
        .iter()
        .chain(&emitter.emitter_items)
        .any(|item| item.enabled && item.inherit_parent_velocity)
}

fn neutral(curve: &AvfxCurve, value: f32) -> bool {
    curve.keys.is_empty() || (curve.keys.len() == 1 && curve.keys[0].z == value)
}

pub(super) fn active(emitter: &AvfxEmitter) -> bool {
    emitter
        .rotation_velocity
        .iter()
        .chain(&emitter.rotation_velocity_random)
        .any(|curve| !neutral(curve, 0.0))
}

#[derive(Clone, Copy)]
pub(super) struct EmitterFirst {
    resistance: VfxClientScalarCurveState,
    rotation: [VfxClientScalarCurveState; 3],
    pub(super) direction: [VfxClientScalarCurveState; 3],
}

impl EmitterFirst {
    pub(super) fn construct(
        emitter: &AvfxEmitter,
        empty: u32,
        random: &mut VfxClientRandomState,
    ) -> Self {
        // 3cc87c..3cc9fd follows the five Color First values captured by
        // the common constructor. Each scalar reads its own descriptor.
        let mut first = |curve: Option<&AvfxCurve>| {
            VfxClientScalarCurveState::construct(
                curve
                    .filter(|c| !c.keys.is_empty())
                    .map_or(empty, |c| c.random_type),
                random,
            )
        };
        for vector in [&emitter.scale, &emitter.rotation, &emitter.position] {
            for axis in [&vector.random_x, &vector.random_y, &vector.random_z] {
                first(axis.as_ref());
            }
        }
        first(Some(&emitter.gravity_random));
        let ars = first(Some(&emitter.air_resistance_random));
        first(Some(&emitter.create_count_random));
        first(Some(&emitter.create_interval_random));
        let rotation = emitter
            .rotation_velocity_random
            .each_ref()
            .map(|curve| first(Some(curve)));
        let direction = emitter
            .injection_angle_random
            .each_ref()
            .map(|curve| first(Some(curve)));
        Self {
            resistance: ars,
            rotation,
            direction,
        }
    }
}

pub(super) struct EmitterMotion {
    input: InjectionInput,
    rotating: bool,
    resistance: Option<VfxClientScalarCurveState>,
    rotation: [VfxClientScalarCurveState; 3],
    pub(super) direction: [VfxClientScalarCurveState; 3],
    pub displacement: [f32; 3],
}

impl EmitterMotion {
    pub(super) fn new(
        emitter: &AvfxEmitter,
        input: InjectionInput,
        empty: u32,
        random: &mut VfxClientRandomState,
    ) -> Self {
        let first = EmitterFirst::construct(emitter, empty, random);
        Self {
            input,
            rotating: active(emitter),
            resistance: (!(neutral(&emitter.air_resistance, 1.0)
                && neutral(&emitter.air_resistance_random, 0.0)))
            .then_some(first.resistance),
            rotation: first.rotation,
            direction: first.direction,
            displacement: [0.0; 3],
        }
    }

    pub(super) fn advance(
        &mut self,
        emitter: &AvfxEmitter,
        ages: [f32; 2],
        delta: f32,
        pairs: &mut [VfxClientScalarPairState; 4],
        mode: VfxClientTrigMode,
        random: &mut VfxClientRandomState,
    ) -> Result<(), String> {
        let mut value =
            |slot: usize, state: VfxClientScalarCurveState, main: &AvfxCurve, rand: &AvfxCurve| {
                let sample =
                    |c: &AvfxCurve| (!c.keys.is_empty()).then(|| c.value_at(ages[0], ages[1], 0.0));
                state.evaluate(&mut pairs[slot], sample(main), sample(rand), random)
            };
        let [x, y, z] = self.input.velocity;
        let length = ((y * y + x * x) + z * z).sqrt();
        let mut change = self.input.velocity;
        if !self.rotating {
            // Straight +348 (1403d0960) applies +1d0 before the ARs callback.
            change = change.map(|component| component * delta);
        } else if length > 0.0 {
            let angles = std::array::from_fn(|axis| {
                value(
                    axis,
                    self.rotation[axis],
                    &emitter.rotation_velocity[axis],
                    &emitter.rotation_velocity_random[axis],
                )
            });
            if !angles.into_iter().all(super::client_trig::supports) {
                return Err("staged emitter VR exceeds verified client CRT angle domain".into());
            }
            change = rotated_injection(change, length, angles, self.input, mode);
        }
        let resistance = self.resistance.map(|state| {
            value(
                3,
                state,
                &emitter.air_resistance,
                &emitter.air_resistance_random,
            )
        });
        injection_add(&mut self.displacement, change, resistance);
        if self.displacement.iter().any(|v| !v.is_finite()) {
            return Err("staged emitter VR displacement overflow".into());
        }
        Ok(())
    }
}

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub(super) struct Environment {
    empty: u32,
    mode: VfxClientTrigMode,
    random: super::client_random::VfxClientRandomCell,
    pairs: Arc<Mutex<HashMap<usize, [VfxClientScalarPairState; 4]>>>,
}

impl Clone for Environment {
    fn clone(&self) -> Self {
        Self {
            empty: self.empty,
            mode: self.mode,
            random: self.random.share(),
            pairs: Arc::clone(&self.pairs),
        }
    }
}

impl Environment {
    pub(super) fn new(
        settings: Option<(
            u32,
            VfxClientTrigMode,
            super::client_random::VfxClientRandomCell,
        )>,
    ) -> Self {
        let (empty, mode, random) = settings.unwrap_or_else(|| {
            (
                0,
                VfxClientTrigMode::Sse2,
                super::client_random::VfxClientRandomCell::new(VfxClientRandomState::from_words([
                    123456789, 362436069, 521288629, 88675123,
                ])),
            )
        });
        Self {
            empty,
            mode,
            random,
            pairs: Default::default(),
        }
    }

    pub(super) fn construct(&self, emitter: &AvfxEmitter, input: InjectionInput) -> EmitterMotion {
        self.random
            .with_mut(|random| EmitterMotion::new(emitter, input, self.empty, random))
    }

    pub(super) fn advance(
        &self,
        index: usize,
        emitter: &AvfxEmitter,
        ages: [f32; 2],
        delta: f32,
        motion: &mut EmitterMotion,
    ) -> Result<(), String> {
        let mut pairs = self.pairs.lock().expect("emitter motion pairs poisoned");
        self.random.with_mut(|random| {
            motion.advance(
                emitter,
                ages,
                delta,
                pairs.entry(index).or_default(),
                self.mode,
                random,
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::AvfxCurveKey;

    #[derive(serde::Deserialize)]
    struct Case {
        local: bool,
        velocity: [f32; 3],
        mixed: bool,
        first: [i8; 4],
        birthrng: [u32; 4],
        steps: [[u32; 7]; 7],
    }

    fn curve(keys: &[(i16, f32)], random_type: u32) -> AvfxCurve {
        AvfxCurve {
            random_type,
            keys: keys
                .iter()
                .map(|&(time, z)| AvfxCurveKey {
                    time,
                    interpolation: 1,
                    z,
                    x: 0.0,
                    y: 0.0,
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn active_emitter_vr_matches_original_injection_and_ars_callbacks() {
        // 2026.11.03, base emitter +348 = 3d09c0, +340 = 3d0890/3d08d0.
        // Real scalar compilation/readers, explicit motion First inputs and SSE2 CRT.
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("fixtures/emitter-vr-steps.json")).unwrap();
        for case in cases {
            let emitter = AvfxEmitter {
                rotation_velocity: [
                    curve(&[(0, 0.0), (4, 0.3125)], 0),
                    curve(&[(0, -0.125)], 0),
                    curve(&[(0, 0.75)], 0),
                ],
                rotation_velocity_random: [0, 4, 2].map(|mode| {
                    if case.mixed {
                        curve(&[(0, 0.25)], mode)
                    } else {
                        AvfxCurve::default()
                    }
                }),
                air_resistance: curve(&[(0, if case.mixed { 0.5 } else { 1.0 })], 0),
                air_resistance_random: if case.mixed {
                    curve(&[(0, 0.125)], 4)
                } else {
                    AvfxCurve::default()
                },
                ..Default::default()
            };
            let input = InjectionInput {
                velocity: case.velocity,
                basis: [[0., 1., 0.], [0., 0., 1.], [1., 0., 0.]],
                local_direction: case.local,
            };
            let mut random =
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]);
            let mut motion = EmitterMotion::new(&emitter, input, 0, &mut random);
            let mut pairs = Default::default();
            let first = motion.rotation.map(|s| s.first_percentage());
            assert_eq!(&first, &case.first[1..]);
            if let Some(ars) = motion.resistance {
                assert_eq!(ars.first_percentage(), case.first[0]);
            }
            assert_eq!(random.words(), case.birthrng);
            for (age, expected) in [0., 0., 0., 2.5, 3., 4., 4.].into_iter().zip(case.steps) {
                motion
                    .advance(
                        &emitter,
                        [age; 2],
                        0.0,
                        &mut pairs,
                        VfxClientTrigMode::Sse2,
                        &mut random,
                    )
                    .unwrap();
                assert_eq!(
                    motion.displacement.map(f32::to_bits),
                    expected[..3],
                    "age={age} local={} mixed={} velocity={:?}",
                    case.local,
                    case.mixed,
                    case.velocity
                );
                assert_eq!(random.words(), expected[3..]);
            }
        }
    }
}
