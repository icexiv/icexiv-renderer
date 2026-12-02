/// Raw words drawn at concrete emitter construction. Each shape uses its own
/// native field order. First curves reuse these words for births and bindings.
#[derive(Clone, Copy, Debug)]
pub(super) enum EmitterShapeFirst {
    Cone([u16; 7]),
    ConeModel([u16; 6]),
    SphereModel([u16; 5]),
    CylinderModel([u16; 6]),
    Model([u16; 3]),
}

impl EmitterShapeFirst {
    /// Concrete factories call the scalar First constructor in class-specific
    /// order, including empty descriptors. Model initializes its speed byte to
    /// zero without drawing. The common emitter's curves have separate storage.
    pub(super) fn construct(
        data: &crate::parser::AvfxEmitterData,
        empty_random_type: u32,
        random: &mut super::VfxClientRandomState,
    ) -> Option<Self> {
        use crate::parser::AvfxEmitterData as Data;
        let mut draw = |curve: Option<&crate::parser::AvfxCurve>| {
            let mode = curve
                .filter(|curve| !curve.keys.is_empty())
                .map_or(empty_random_type, |curve| curve.random_type);
            if mode & 7 <= 2 { random.next_u16() } else { 0 }
        };
        Some(match data {
            Data::Cone(d) => {
                let [x, y, z] = d.rotation.angles_random.each_ref().map(|c| draw(Some(c)));
                Self::Cone([
                    x,
                    y,
                    z,
                    draw(Some(&d.inner_size_random)),
                    draw(Some(&d.outer_size_random)),
                    draw(Some(&d.injection_speed_random)),
                    draw(Some(&d.injection_angle_random)),
                ])
            }
            Data::ConeModel(d) => {
                let [x, y, z] = d.rotation.angles_random.each_ref().map(|c| draw(Some(c)));
                Self::ConeModel([
                    x,
                    y,
                    z,
                    draw(Some(&d.radius_random)),
                    draw(Some(&d.injection_angle_random)),
                    draw(Some(&d.injection_speed_random)),
                ])
            }
            Data::SphereModel(d) => {
                let [x, y, z] = d.rotation.angles_random.each_ref().map(|c| draw(Some(c)));
                Self::SphereModel([x, y, z, draw(None), draw(Some(&d.injection_speed_random))])
            }
            Data::CylinderModel(d) => {
                let [x, y, z] = d.rotation.angles_random.each_ref().map(|c| draw(Some(c)));
                Self::CylinderModel([
                    x,
                    y,
                    z,
                    draw(None),
                    draw(None),
                    draw(Some(&d.injection_speed_random)),
                ])
            }
            Data::Model(d) => {
                Self::Model(d.rotation.angles_random.each_ref().map(|c| draw(Some(c))))
            }
            _ => return None,
        })
    }
}
/// One accepted shape callback runs before its particle or child-emitter
/// factory. Capture its TLS words once so render sampling and ancestry replay
/// can reconstruct the same injection without advancing the shared stream.
#[derive(Clone, Copy, Debug)]
pub(super) struct ShapeBirthDraws {
    pub(super) direction: Option<[f32; 3]>,
    pub(super) speed: Option<u16>,
    pub(super) coordinates: [u16; 3],
}

/// Model's signed MdNo is checked against the Document model table at
/// construction. An unavailable slot clears both native vertex pointers.
pub(super) fn model_slot(data: &crate::ModelEmitterData, count: usize) -> Option<usize> {
    usize::try_from(data.model_index as i8)
        .ok()
        .filter(|&i| i < count)
}

/// All four model shape families replace the emission normal with the common
/// XYZ direction only when spawning on a vertex and bAD is set.
pub(super) fn uses_vertex_injection(emitter: &crate::AvfxEmitter) -> bool {
    use crate::AvfxEmitterData as Data;
    let method = match &emitter.data {
        Some(Data::Model(d)) => d.generate_method,
        Some(Data::SphereModel(d)) => d.generate_method,
        Some(Data::ConeModel(d)) => d.generate_method,
        Some(Data::CylinderModel(d)) => d.generate_method,
        _ => return false,
    };
    emitter.any_direction && method & 2 != 0
}

pub(super) fn injection_direction(
    emitter: &crate::AvfxEmitter,
    states: [super::VfxClientScalarCurveState; 3],
    ages: [f32; 2],
    pairs: &mut [super::VfxClientScalarPairState; 3],
    random: &mut super::VfxClientRandomState,
    mode: super::VfxClientTrigMode,
) -> [f32; 3] {
    let sample =
        |c: &crate::AvfxCurve| (!c.keys.is_empty()).then(|| c.value_at(ages[0], ages[1], 0.0));
    let mut angles = [0.; 3];
    // 0x1403d05e0 reads Z/Y/X, then applies fixed XYZ Euler order to +Z.
    for i in (0..3).rev() {
        angles[i] = states[i].evaluate(
            &mut pairs[i],
            sample(&emitter.injection_angle[i]),
            sample(&emitter.injection_angle_random[i]),
            random,
        );
    }
    if angles.into_iter().all(super::client_trig::supports) {
        super::motion::rotate_positive_z(1., angles, mode)
    } else {
        super::motion::direction_angles(angles)
    }
}

impl ShapeBirthDraws {
    pub(super) fn capture(
        data: &crate::parser::AvfxEmitterData,
        model_count: usize,
        random: &mut super::VfxClientRandomState,
    ) -> Option<Self> {
        use crate::parser::AvfxEmitterData as Data;
        let mut always = |c: &crate::AvfxCurve| {
            (!c.keys.is_empty() && matches!(c.random_type & 7, 3..=5)).then(|| random.next_u16())
        };
        let (speed, method) = match data {
            Data::Cone(d) => {
                always(&d.inner_size_random);
                always(&d.outer_size_random);
                let speed = always(&d.injection_speed_random);
                always(&d.injection_angle_random);
                for curve in d.rotation.angles_random.iter().rev() {
                    always(curve);
                }
                return Some(Self {
                    direction: None,
                    speed,
                    coordinates: std::array::from_fn(|_| random.next_u16()),
                });
            }
            Data::ConeModel(d) => {
                always(&d.injection_angle_random);
                if d.generate_method & 2 != 0 {
                    always(&d.radius_random);
                }
                let speed = always(&d.injection_speed_random);
                for curve in d.rotation.angles_random.iter().rev() {
                    always(curve);
                }
                (speed, d.generate_method)
            }
            Data::SphereModel(d) => {
                let speed = always(&d.injection_speed_random);
                for curve in d.rotation.angles_random.iter().rev() {
                    always(curve);
                }
                (speed, d.generate_method)
            }
            Data::CylinderModel(d) => {
                let speed = always(&d.injection_speed_random);
                for curve in d.rotation.angles_random.iter().rev() {
                    always(curve);
                }
                (speed, d.generate_method)
            }
            Data::Model(d) => {
                model_slot(d, model_count)?;
                let speed = always(&d.injection_speed_random);
                for curve in d.rotation.angles_random.iter().rev() {
                    always(curve);
                }
                (speed, d.generate_method)
            }
            _ => return None,
        };
        let vertex = if method & 1 == 0 {
            random.next_u16()
        } else {
            0
        };
        Some(Self {
            direction: None,
            speed,
            coordinates: [vertex, 0, 0],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{SplitMix64, VfxClientRandomState, cone, scalar_random};
    use crate::{AvfxCurve, AvfxCurveKey, AvfxEmitterData as Shape};

    fn curve(mode: u32, value: f32) -> AvfxCurve {
        AvfxCurve {
            random_type: mode,
            keys: vec![AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: 0.,
                y: 0.,
                z: value,
            }],
            ..Default::default()
        }
    }

    #[test]
    fn injection_direction_matches_native_first_and_repeated_numeric_calls() {
        use crate::{
            AvfxEmitter, VfxClientColorCurveDefaults, VfxClientColorCurveState,
            VfxClientScalarPairState, VfxClientTrigMode,
        };
        let native = [
            [
                (
                    [82, -55, -89],
                    [723553448, 3932869644, 449460396, 2728332712],
                    [
                        [0x3e5dd49b, 0x3f6f9cbd, 0x3e8e1383],
                        [0x3ebac06a, 0x3f37045a, 0x3f18b6ee],
                        [0x3ebac06a, 0x3f37045a, 0x3f18b6ee],
                        [0x3eed744b, 0x3e2e0462, 0x3f5e9794],
                    ],
                    [723553448, 3932869644, 449460396, 2728332712],
                ),
                (
                    [76, -51, -94],
                    [3120566707, 4181181390, 3137093107, 821167952],
                    [
                        [0x3e5e8b44, 0x3f704419, 0x3e894d09],
                        [0x3ebbd60e, 0x3f386caa, 0x3f16acdb],
                        [0x3ebbd60e, 0x3f386caa, 0x3f16acdb],
                        [0x3eef3fa5, 0x3e363a84, 0x3f5db305],
                    ],
                    [3120566707, 4181181390, 3137093107, 821167952],
                ),
            ],
            [
                (
                    [0, 0, 0],
                    [448488982, 643481932, 934407046, 723553448],
                    [
                        [0x3cc96fc0, 0x3f7fe3d8, 0x3c82a432],
                        [0x3ec1d712, 0x3f4749d3, 0x3f002a9d],
                        [0x3ea16eaa, 0x3f586990, 0x3edcc92e],
                        [0x3f011b08, 0x3e7880d0, 0x3f5426b5],
                    ],
                    [795757459, 1755102565, 811349640, 3380790346],
                ),
                (
                    [0, 0, 0],
                    [2531467698, 915111097, 2496082361, 93322358],
                    [
                        [0x3e3073fe, 0x3f755a46, 0x3e68f7ac],
                        [0x3ebbc98b, 0x3f3e629f, 0x3f0f15e1],
                        [0x3ebe0820, 0x3f426878, 0x3f08cc16],
                        [0x3f055667, 0x3ecacf9a, 0x3f419505],
                    ],
                    [3677928846, 803679970, 3134234209, 815741160],
                ),
            ],
        ];
        for (modes, owners) in [[1, 0, 0], [3, 4, 5]].into_iter().zip(native) {
            let mut emitter = AvfxEmitter {
                injection_angle: [-1.39626336, 0.52359879, 0.].map(|v| curve(0, v)),
                injection_angle_random: std::array::from_fn(|i| {
                    curve(modes[i], [0.17453292, 0.085, 0.08726646][i])
                }),
                ..Default::default()
            };
            emitter.injection_angle[0].keys.push(AvfxCurveKey {
                time: 5,
                interpolation: 1,
                z: -0.35,
                ..emitter.injection_angle[0].keys[0]
            });
            let mut random =
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]);
            let mut pairs = [VfxClientScalarPairState::default(); 3];
            for (first, constructed, results, finished) in owners {
                // 0x1403cc828..0x1403cca03 and 0x1403d05e0. Owners share the TLS and the compiled scalar dispatch.
                VfxClientColorCurveState::construct(
                    &emitter.color,
                    VfxClientColorCurveDefaults {
                        empty_random_type: 0,
                        empty_rgba: [1.; 4],
                    },
                    &mut random,
                );
                let state =
                    crate::sim::emitter_motion::EmitterFirst::construct(&emitter, 0, &mut random);
                assert_eq!(state.direction.map(|s| s.first_percentage()), first);
                assert_eq!(random.words(), constructed);
                for (age, bits) in [0., 2., 2., 5.].into_iter().zip(results) {
                    let direction = injection_direction(
                        &emitter,
                        state.direction,
                        [age; 2],
                        &mut pairs,
                        &mut random,
                        VfxClientTrigMode::Sse2,
                    );
                    assert_eq!(direction.map(f32::to_bits), bits, "{age} {modes:?}");
                }
                assert_eq!(random.words(), finished);
            }
        }
    }

    #[test]
    fn retail_water_emitter_angle_reuses_its_first_for_every_vertex() {
        use crate::sim::{
            VfxClientColorCurveDefaults, VfxClientColorCurveState, VfxClientTrigMode,
        };
        let mut emitter = crate::AvfxEmitter::default();
        // m0347_show002_c0m1 Emit[4] and m0563_cbbm_ded_c0e1 Emit[7] use
        // this same -80 degree X angle and a positive First amplitude of 10 degrees.
        emitter.injection_angle[0] = curve(0, f32::from_bits(0xbfb2b8c2));
        emitter.injection_angle_random[0] = curve(1, f32::from_bits(0x3e32b8c2));
        let mut random =
            VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]);
        let mut pairs = Default::default();
        for (first, expected) in [
            (82, [0, 0x3f73315e, 0x3e9fea5d]),
            (76, [0, 0x3f74044e, 0x3e9ad03b]),
        ] {
            VfxClientColorCurveState::construct(
                &emitter.color,
                VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.; 4],
                },
                &mut random,
            );
            let state =
                crate::sim::emitter_motion::EmitterFirst::construct(&emitter, 0, &mut random);
            assert_eq!(state.direction[0].first_percentage(), first);
            let initial = random;
            for frames in [0., 2., 2., 5.] {
                let dir = injection_direction(
                    &emitter,
                    state.direction,
                    [frames; 2],
                    &mut pairs,
                    &mut random,
                    VfxClientTrigMode::Sse2,
                );
                assert_eq!(dir.map(f32::to_bits), expected);
            }
            assert_eq!(random, initial);
        }
    }

    #[test]
    fn concrete_factories_match_client_first_fields_and_exit_streams() {
        let seed = [123456789, 362436069, 521288629, 88675123];
        let input = [
            Shape::Cone(Default::default()),
            Shape::ConeModel(Default::default()),
            Shape::SphereModel(Default::default()),
            Shape::CylinderModel(Default::default()),
            Shape::Model(Default::default()),
        ];
        let expected: &[(&[i8], [u32; 4])] = &[
            (
                &[-45, -82, -42, -99, 1, -49, -84],
                [3633119408, 516391518, 2377269574, 2599949379],
            ),
            (
                &[-45, -82, -42, -99, 1, -49],
                [2500872618, 3633119408, 516391518, 2377269574],
            ),
            (
                &[-45, -82, -42, -99, 1],
                [458299110, 2500872618, 3633119408, 516391518],
            ),
            (
                &[-45, -82, -42, -99, 1, -49],
                [2500872618, 3633119408, 516391518, 2377269574],
            ),
            (
                &[-45, -82, -42],
                [88675123, 3701687786, 458299110, 2500872618],
            ),
        ];
        for (data, (percentages, exit)) in input.iter().zip(expected) {
            let mut random = VfxClientRandomState::from_words(seed);
            let first = EmitterShapeFirst::construct(data, 0, &mut random).unwrap();
            let words: &[u16] = match &first {
                EmitterShapeFirst::Cone(f) => f,
                EmitterShapeFirst::ConeModel(f) | EmitterShapeFirst::CylinderModel(f) => f,
                EmitterShapeFirst::SphereModel(f) => f,
                EmitterShapeFirst::Model(f) => f,
            };
            assert_eq!(
                words
                    .iter()
                    .map(|&word| scalar_random::offset(0, 100., word).round() as i8)
                    .collect::<Vec<_>>(),
                *percentages
            );
            assert_eq!(random.words(), *exit);
        }
    }

    #[test]
    fn two_cone_and_ordered_model_births_reproduce_native_speed_and_coordinates() {
        // Original Cone 0x1403d2910 and Model 0x1403dc4b0, consecutive
        // entries at the same age, with IjS=2.5 and IjSR=1.5.
        for (data, expected) in [
            (
                Shape::Cone(crate::ConeEmitterData {
                    injection_speed: curve(0, 2.5),
                    injection_speed_random: curve(4, 1.5),
                    ..Default::default()
                }),
                [
                    (
                        0x40279928,
                        [3884, 44376, 25961],
                        [2599949379, 717229868, 137866584, 395339113],
                    ),
                    (
                        0x4032af93,
                        [60965, 54000, 24297],
                        [1301295572, 1728310821, 3538670320, 1187274473],
                    ),
                ],
            ),
            (
                Shape::Model(crate::ModelEmitterData {
                    generate_method: 3,
                    injection_speed: curve(0, 2.5),
                    injection_speed_random: curve(3, 1.5),
                    ..Default::default()
                }),
                [
                    (
                        0x3f810801,
                        [0; 3],
                        [3701687786, 458299110, 2500872618, 3633119408],
                    ),
                    (
                        0x4021c6e2,
                        [0; 3],
                        [458299110, 2500872618, 3633119408, 516391518],
                    ),
                ],
            ),
        ] {
            let mut random =
                VfxClientRandomState::from_words([123456789, 362436069, 521288629, 88675123]);
            EmitterShapeFirst::construct(&data, 0, &mut random).unwrap();
            let (main, companion) = match &data {
                Shape::Cone(d) => (&d.injection_speed, &d.injection_speed_random),
                Shape::Model(d) => (&d.injection_speed, &d.injection_speed_random),
                _ => unreachable!(),
            };
            for (speed, coordinates, exit) in expected {
                let captured = ShapeBirthDraws::capture(&data, 1, &mut random).unwrap();
                assert_eq!(captured.coordinates, coordinates);
                let mut fallback = SplitMix64::seeded(7, 4, 2, 1);
                let ages = crate::sim::CurveAges {
                    local: 0.,
                    total: 0.,
                };
                assert_eq!(
                    cone::curve_value_at_draw(
                        main,
                        companion,
                        ages,
                        0,
                        captured.speed,
                        &mut fallback
                    )
                    .to_bits(),
                    speed
                );
                assert_eq!(random.words(), exit);
            }
        }
    }

    #[test]
    fn sphere_speed_reuses_the_native_constructor_byte_across_callback_ages() {
        let seed = [123456789, 362436069, 521288629, 88675123];
        // Constructor 0x1403dd6d0, followed by the actual GeMT 0 speed
        // dispatch inside 0x1403de9d0 using main 2.5 and amplitude 1.5.
        for (angles, speed_mode, expected, exit) in [
            (
                [0, 0, 0],
                0,
                0x4020f5c3,
                [458299110, 2500872618, 3633119408, 516391518],
            ),
            (
                [1, 2, 5],
                1,
                0x40200000,
                [3701687786, 458299110, 2500872618, 3633119408],
            ),
        ] {
            let mut data = crate::SphereModelEmitterData::default();
            data.rotation.angles_random = angles.map(|mode| curve(mode, 1.));
            data.injection_speed = curve(0, 2.5);
            data.injection_speed_random = curve(speed_mode, 1.5);
            let mut random = VfxClientRandomState::from_words(seed);
            let Some(EmitterShapeFirst::SphereModel([_, _, _, _, speed])) =
                EmitterShapeFirst::construct(&Shape::SphereModel(data.clone()), 0, &mut random)
            else {
                unreachable!()
            };
            let mut preview_random = SplitMix64::seeded(1, 2, 3, 4);
            for age in [0., 1., 1., 30.] {
                assert_eq!(
                    cone::curve_value(
                        &data.injection_speed,
                        &data.injection_speed_random,
                        age,
                        speed,
                        &mut preview_random
                    )
                    .to_bits(),
                    expected
                );
            }
            assert_eq!(random.words(), exit);
        }
    }
}
