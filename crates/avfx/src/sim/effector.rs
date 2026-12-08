//! Scene-space output from live Effector owners. The renderer resolves camera
//! distance and screen projection after placing the Document in its scene.
use super::*;
use crate::parser::{AvfxEffector, AvfxEffectorData};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxSceneEffect {
    pub origin: [f32; 3],
    /// Distance from the Effector to this point, or to the viewing camera.
    pub distance_reference: Option<[f32; 3]>,
    pub fade_distances: Option<[f32; 2]>,
    pub kind: VfxSceneEffectKind,
    pub affect_game: bool,
    pub affect_other_vfx: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VfxSceneEffectKind {
    PointLight {
        intensity: [f32; 3],
        reach: f32,
        decay: f32,
        shadow: Option<VfxPointShadow>,
    },
    DirectionalLight {
        direction: [f32; 3],
        ambient: [f32; 3],
        intensity: [f32; 3],
    },
    CameraQuake {
        translation: [f32; 3],
        rotation_radians: [f32; 3],
        attenuation: f32,
    },
    GaussianBlur {
        length: f32,
        strength: f32,
        mask: VfxScreenMask,
    },
    RadialBlur {
        length: f32,
        strength: f32,
        mask: VfxScreenMask,
    },
    DirectionalBlur {
        length: f32,
        strength: f32,
        angle_radians: f32,
        angle_strength: f32,
        one_side: bool,
    },
    ChromaticAberration {
        refraction: f32,
        separation: f32,
        effect_strength: f32,
        strength: f32,
        mask: VfxScreenMask,
    },
}

/// Scene::Light flags and projection range carried by a game-affecting point light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxPointShadow {
    pub character: bool,
    pub map: bool,
    pub moving: bool,
    pub near: f32,
    pub far: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxScreenMask {
    pub inner_radius: f32,
    pub outer_radius: f32,
    pub gradation: f32,
}

impl AvfxEffector {
    /// Radial blur writes the shared postprocessing slot independent of bAOV.
    pub(super) fn supports_other_vfx(&self) -> bool {
        matches!(self.data, Some(AvfxEffectorData::PointLight { .. }
            | AvfxEffectorData::DirectionalLight { .. }
            | AvfxEffectorData::RadialBlur(_)))
    }

    /// Whether this definition produces a scene light, camera shake or filter.
    pub fn has_scene_output(&self) -> bool {
        !matches!(self.data, None | Some(AvfxEffectorData::Other))
    }
}

pub(super) fn sample(
    definition: &AvfxEffector,
    total: f32,
    owner: EmitterBase,
    caster: impl FnOnce() -> Option<[f32; 3]>,
    seed: u64,
) -> Option<VfxSceneEffect> {
    let ages = CurveAges {
        local: loop_age(total, definition.loop_start, definition.loop_end),
        total,
    };
    let scalar = |c: &Option<AvfxCurve>, default: f32| {
        c.as_ref()
            .map_or(default, |c| c.value_at(ages.local, total, default))
    };
    let random = |c: &Option<AvfxCurve>, r: &Option<AvfxCurve>, default, salt| {
        scalar(c, default)
            + r.as_ref()
                .filter(|r| !r.keys.is_empty() && r.random_type & 7 < 6)
                .map_or(0., |r| curve_random_value_at(r, ages, seed ^ salt))
    };
    let vector = |c: &Option<crate::parser::AvfxCurve3Axis>, salt| {
        c.as_ref()
            .map_or([0.; 3], |c| eval3_seeded_at(c, ages, 0., seed ^ salt))
    };
    let mask = |inner, outer, gradation| VfxScreenMask {
        inner_radius: scalar(inner, 0.),
        outer_radius: scalar(outer, 0.),
        gradation: scalar(gradation, 0.),
    };
    use AvfxEffectorData as Data;
    use VfxSceneEffectKind as Kind;
    let intensity = |c, salt| {
        let [r, g, b, a] = color_curve_seeded_at(c, ages, seed ^ salt);
        [r * a, g * a, b * a]
    };
    let mut origin = owner.position;
    let (kind, fade_distances, base) = match definition.data.as_ref()? {
        Data::PointLight {
            position,
            color,
            distance_scale,
            attenuation,
            enable_shadow,
            enable_character_shadow,
            enable_map_shadow,
            enable_move_shadow,
            shadow_create_distance_near,
            shadow_create_distance_far,
            ..
        } => {
            origin = owner.transform_point(vector(position, 1));
            let distance = scalar(distance_scale, 0.);
            let decay =
                attenuation.map_or(1., |value| if value >= 3 { 0. } else { value as f32 + 1. });
            (
                Kind::PointLight {
                    intensity: intensity(color, 2),
                    reach: if distance > 0. { distance } else { 1.0e6 },
                    decay,
                    shadow: (definition.affect_game && *enable_shadow && (*enable_character_shadow || *enable_map_shadow)).then(|| {
                        let near = shadow_create_distance_near.unwrap_or(0.5).max(0.1);
                        VfxPointShadow {
                            character: *enable_character_shadow,
                            map: *enable_map_shadow,
                            moving: *enable_move_shadow,
                            near,
                            far: shadow_create_distance_far.unwrap_or(15.).max(near + 0.1),
                        }
                    }),
                },
                None,
                None,
            )
        }
        Data::DirectionalLight {
            ambient,
            color,
            power,
            power_random,
            rotation,
        } => {
            let power = random(power, power_random, 1., 3);
            let rotation = quat_from_euler(
                definition.rotation_order,
                vector(rotation, 1).map(f32::to_radians),
            );
            let direction = basis_transform(owner.linear, quat_rotate(rotation, [0., 0., 1.]));
            (
                Kind::DirectionalLight {
                    direction,
                    ambient: intensity(ambient, 4),
                    intensity: intensity(color, 5).map(|v| v * power),
                },
                None,
                None,
            )
        }
        Data::CameraQuake {
            attenuation,
            attenuation_random,
            radius_in,
            radius_in_random,
            radius_out,
            radius_out_random,
            rotation,
            position,
        } => (
            Kind::CameraQuake {
                translation: vector(position, 1),
                rotation_radians: vector(rotation, 2).map(f32::to_radians),
                attenuation: random(attenuation, attenuation_random, 1., 3),
            },
            radius_out.as_ref().map(|_| {
                [
                    random(radius_in, radius_in_random, 0., 4),
                    random(radius_out, radius_out_random, 0., 5),
                ]
            }),
            None,
        ),
        Data::GaussianBlur(b) | Data::RadialBlur(b) | Data::DirectionalBlur(b) => {
            let length = scalar(&b.length, 0.);
            let strength = scalar(&b.strength, 0.);
            let region = mask(&b.inner_radius, &b.outer_radius, &b.gradation);
            let kind = match definition.data.as_ref()? {
                Data::GaussianBlur(_) => Kind::GaussianBlur {
                    length,
                    strength,
                    mask: region,
                },
                Data::RadialBlur(_) => Kind::RadialBlur {
                    length,
                    strength,
                    mask: region,
                },
                _ => Kind::DirectionalBlur {
                    length,
                    strength,
                    angle_radians: scalar(&b.angle, 0.).to_radians(),
                    angle_strength: scalar(&b.angle_strength, 0.),
                    one_side: b.one_side,
                },
            };
            (
                kind,
                Some([
                    b.fade_start_distance.unwrap_or(50.),
                    b.fade_end_distance.unwrap_or(75.),
                ]),
                b.fade_base_point,
            )
        }
        Data::ChromaticAberration {
            refraction_strength,
            separation_strength,
            effect_strength,
            strength,
            gradation,
            inner_radius,
            outer_radius,
            fade_start_distance,
            fade_end_distance,
            fade_base_point,
        } => (
            Kind::ChromaticAberration {
                refraction: scalar(refraction_strength, 0.),
                separation: scalar(separation_strength, 0.),
                effect_strength: scalar(effect_strength, 0.),
                strength: scalar(strength, 0.),
                mask: mask(inner_radius, outer_radius, gradation),
            },
            Some([
                fade_start_distance.unwrap_or(50.),
                fade_end_distance.unwrap_or(75.),
            ]),
            *fade_base_point,
        ),
        _ => return None,
    };
    Some(VfxSceneEffect {
        origin,
        distance_reference: match base {
            None | Some(0) => None,
            Some(1) => caster(),
            // The native callback clears the vector before the selector switch.
            Some(_) => Some([0.; 3]),
        },
        fade_distances,
        kind,
        affect_game: definition.affect_game,
        affect_other_vfx: definition.affect_other_vfx,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{AvfxCurveKey, AvfxEffectorBlurData, AvfxTimelineItem};

    #[test]
    fn owner_basis_places_point_light_and_orients_directional_light() {
        let mut owner = EmitterBase::root([1., 2., 3.]);
        owner.linear = [[0., 2., 0.], [-1., 0., 0.], [0., 0., 1.]];
        let constant = |z| AvfxCurve {
            keys: vec![AvfxCurveKey {
                time: 0,
                interpolation: 1,
                x: 0.,
                y: 0.,
                z,
            }],
            ..Default::default()
        };
        let mut effector = AvfxEffector {
            affect_game: true,
            affect_other_vfx: false,
            data: Some(AvfxEffectorData::PointLight {
                color: Default::default(),
                distance_scale: Some(constant(12.)),
                position: Some(crate::parser::AvfxCurve3Axis {
                    x: Some(constant(2.)),
                    ..Default::default()
                }),
                rotation: None,
                attenuation: Some(2),
                enable_shadow: false,
                enable_character_shadow: false,
                enable_map_shadow: false,
                enable_move_shadow: false,
                shadow_create_distance_near: None,
                shadow_create_distance_far: None,
            }),
            ..Default::default()
        };
        let light = sample(&effector, 0., owner, || Some([0.; 3]), 0).unwrap();
        assert_eq!(light.origin, [1., 6., 3.]);
        assert!(light.affect_game && !light.affect_other_vfx);
        assert_eq!(
            light.kind,
            VfxSceneEffectKind::PointLight {
                intensity: [1.; 3],
                reach: 12.,
                decay: 3.,
                shadow: None,
            }
        );
        effector.data = Some(AvfxEffectorData::DirectionalLight {
            ambient: Default::default(),
            color: Default::default(),
            power: Some(constant(2.)),
            power_random: None,
            rotation: Some(crate::parser::AvfxCurve3Axis {
                y: Some(constant(90.)),
                ..Default::default()
            }),
        });
        let VfxSceneEffectKind::DirectionalLight {
            direction,
            intensity,
            ..
        } = sample(&effector, 0., owner, || Some([0.; 3]), 0).unwrap().kind
        else {
            panic!()
        };
        assert!((direction[1] - 2.).abs() < 1e-5);
        assert_eq!(intensity, [2.; 3]);
    }

    #[test]
    fn retail_radial_blur_curves_match_the_native_scene_submission() {
        let curve = |points: &[(i16, f32)]| Some(AvfxCurve {
            keys: points.iter().map(|&(time, z)| AvfxCurveKey {
                time, interpolation: 1, x: 1., y: 1., z,
            }).collect(),
            ..Default::default()
        });
        let data = AvfxEffectorBlurData {
            length: curve(&[(0, 0.1), (6, 0.9)]),
            strength: curve(&[(0, 0.), (3, 0.35), (7, 0.)]),
            gradation: curve(&[(0, 1.)]),
            inner_radius: curve(&[(0, 0.09)]),
            outer_radius: curve(&[(0, 2.)]),
            fade_start_distance: Some(35.),
            fade_end_distance: Some(50.),
            fade_base_point: Some(0),
            ..Default::default()
        };
        // The original callback receives the same packet for each flag combination.
        let samples = [
            (0., 0x3dcccccd, 0x00000000),
            (0.5, 0x3e2aaaaa, 0x3d6eeeef),
            (1., 0x3e6eeeee, 0x3deeeeef),
            (2., 0x3ebbbbbb, 0x3e6eeeef),
            (3., 0x3effffff, 0x3eb33333),
            (4., 0x3f222222, 0x3e866666),
            (5., 0x3f444444, 0x3e333333),
            (6., 0x3f666666, 0x3db33334),
            (7., 0x3f666666, 0x00000000),
            (8., 0x3f666666, 0x00000000),
        ];
        for flags in 0..4 {
            let effect = AvfxEffector {
                raw_effector_type: 7,
                data: Some(AvfxEffectorData::RadialBlur(data.clone())),
                affect_game: flags & 2 != 0,
                affect_other_vfx: flags & 1 != 0,
                ..Default::default()
            };
            assert!(effect.supports_other_vfx());
            for (age, expected_length, expected_strength) in samples {
                let e = sample(&effect, age, EmitterBase::root([1., 2., 3.]), || Some([4., 5., 6.]), 0).unwrap();
                let VfxSceneEffectKind::RadialBlur { length, strength, mask } = e.kind else { panic!() };
                assert!(length.to_bits().abs_diff(expected_length) <= 1);
                assert!(strength.to_bits().abs_diff(expected_strength) <= 1);
                assert_eq!(mask, VfxScreenMask { inner_radius: 0.09, outer_radius: 2., gradation: 1. });
                assert_eq!(e.fade_distances, Some([35., 50.]));
                assert_eq!(e.origin, [1., 2., 3.]);
                assert_eq!(e.distance_reference, None);
            }
        }
    }

    #[test]
    fn unknown_blur_fade_base_keeps_the_zero_vector_without_querying_the_caster() {
        let effect = AvfxEffector {
            data: Some(AvfxEffectorData::RadialBlur(AvfxEffectorBlurData {
                fade_base_point: Some(2),
                ..Default::default()
            })),
            ..Default::default()
        };
        let packet = sample(&effect, 0., EmitterBase::root([4.; 3]), || panic!("unexpected caster query"), 0).unwrap();
        assert_eq!(packet.distance_reference, Some([0.; 3]));
    }

    #[test]
    fn scene_effect_uses_each_direct_timeline_item_clock_and_loop_tail() {
        let blur = AvfxEffectorBlurData {
            fade_base_point: Some(1),
            length: Some(AvfxCurve {
                keys: [0, 10]
                    .map(|t| AvfxCurveKey {
                        time: t,
                        interpolation: 1,
                        x: 0.,
                        y: 0.,
                        z: f32::from(t),
                    })
                    .to_vec(),
                ..Default::default()
            }),
            ..Default::default()
        };
        let file = AvfxFile {
            timelines: vec![AvfxTimeline {
                loop_start: 1,
                loop_end: 5,
                binder_index: -1,
                items: vec![AvfxTimelineItem {
                    enabled: true,
                    start_time: 2,
                    end_time: 8,
                    binder_index: -1,
                    emitter_index: -1,
                    clip_index: -1,
                    effector_index: 0,
                    platform: 0,
                }],
                ..Default::default()
            }],
            effectors: vec![AvfxEffector {
                raw_effector_type: 7,
                affect_other_vfx: true,
                data: Some(AvfxEffectorData::RadialBlur(blur)),
                ..Default::default()
            }],
            ..Default::default()
        };
        #[derive(Debug)]
        struct EmptyWorld;
        impl crate::VfxGroundRaycast for EmptyWorld {
            fn hit_segment(&self, _: [f32; 3], _: [f32; 3]) -> Option<crate::VfxGroundHit> { None }
        }
        let matrix = |position| crate::VfxBinderMatrix { position, ..crate::VfxBinderMatrix::IDENTITY };
        let runtime = VfxRuntime::new(&file).with_document_matrix(matrix([90., 0., 0.])).unwrap();
        let lengths = |player: &VfxPlayback, reference| {
            let mut samples = vec![];
            player.visit_scene_effects(|effect| {
                assert_eq!(effect.distance_reference, reference);
                samples.push(effect);
            });
            samples
                .into_iter()
                .filter_map(|s| match s.kind {
                    VfxSceneEffectKind::RadialBlur { length, .. } => Some(length.round() as i32),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let overridden = runtime.clone()
            .with_binder_listener(crate::VfxBinderListener::Action {
                command_matrix: matrix([1., 0., 0.]),
                caster_point: 16, target_points: vec![], collision: std::sync::Arc::new(EmptyWorld),
            }).unwrap()
            .with_binder_target_snapshot(&[crate::VfxBinderTargetSnapshot {
                id: 16, matrix: matrix([3., 2., 1.]),
            }]).unwrap();
        for (runtime, reference) in [(runtime, None), (overridden, Some([4., 2., 1.]))] {
            let mut player = VfxPlayback::new(runtime);
            for _ in 0..2 {
                player.update_to(0.);
                assert!(lengths(&player, reference).is_empty());
                player.update_to(7. / AVFX_FPS);
                assert_eq!(lengths(&player, reference), [5, 1]);
                player.update_to(9. / AVFX_FPS);
                assert_eq!(lengths(&player, reference), [3]);
                player.reset();
            }
        }
    }
}
