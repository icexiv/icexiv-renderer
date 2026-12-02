use super::{VfxClientRandomState, VfxClientScalarCurveState, scalar_random};
use crate::parser::AvfxColorCurve;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

/// Shared startup descriptors must be supplied by the compiled environment.
/// No Default: controlled probe values are not proof of live startup values.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VfxClientColorCurveDefaults {
    pub empty_random_type: u32,
    pub empty_rgba: [f32; 4],
}

/// Constructor-owned First bytes for RanR/G/B/A/RBri. The compiled Color
/// resource has no scalar-pair lazy cache. Keep the resource unchanged while
/// this state is alive and share the stream with the caller's other consumers.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct VfxClientColorCurveState {
    random_types: [u8; 5],
    first: [i8; 5],
    empty_rgba: [f32; 4],
}

impl VfxClientColorCurveState {
    /// Original 39be90 invokes all five scalar First constructors, including
    /// disabled channels. Missing/empty curves use the shared empty RanT.
    pub fn construct(
        color: &AvfxColorCurve,
        defaults: VfxClientColorCurveDefaults,
        random: &mut VfxClientRandomState,
    ) -> Self {
        let random_types = std::array::from_fn(|i| {
            (color.random[i]
                .as_ref()
                .filter(|curve| !curve.keys.is_empty())
                .map_or(defaults.empty_random_type, |curve| curve.random_type)
                & 7) as u8
        });
        let first = random_types.map(|mode| {
            VfxClientScalarCurveState::construct(u32::from(mode), random).first_percentage()
        });
        Self {
            random_types,
            first,
            empty_rgba: defaults.empty_rgba,
        }
    }

    pub fn first_percentages(self) -> [i8; 5] {
        self.first
    }

    /// Original full Color dispatch: active Always channels draw on every
    /// call, in R/G/B/A then brightness order, even at the same age or zero
    /// sampled amplitude. Single zero and empty channels consume no draw.
    pub fn evaluate(
        self,
        color: &AvfxColorCurve,
        local: f32,
        total: f32,
        random: &mut VfxClientRandomState,
    ) -> [f32; 4] {
        color.compose_at(local, total, true, self.empty_rgba, |i, curve| {
            let mode = u32::from(self.random_types[i]);
            if mode >= 6 {
                return None;
            }
            let amplitude = curve.value_at(local, total, 0.0);
            let draw = if mode >= 3 { random.next_u16() } else { 0 };
            Some(scalar_random::cached_offset(
                mode,
                amplitude,
                self.first[i],
                draw,
            ))
        })
    }
}

pub(super) struct VfxClientColorCurveEnvironment {
    pub(super) particle_construction: bool,
    particle_math: super::VfxClientTrigMode,
    direction_pairs: Arc<Mutex<HashMap<usize, [super::VfxClientScalarPairState; 3]>>>,
    defaults: VfxClientColorCurveDefaults,
    random: super::client_random::VfxClientRandomCell,
    model_skin: Option<super::model_skin_curves::VfxClientModelSkinCurveEnvironment>,
    particle: Option<super::particle_curves::VfxClientParticleCurveEnvironment>,
}

impl Clone for VfxClientColorCurveEnvironment {
    fn clone(&self) -> Self {
        Self {
            defaults: self.defaults,
            direction_pairs: self.direction_pairs.clone(),
            particle_construction: self.particle_construction,
            particle_math: self.particle_math,
            random: self.random.share(),
            model_skin: self.model_skin.as_ref().map(|env| env.share()),
            particle: self.particle.as_ref().map(|env| env.share()),
        }
    }
}

impl VfxClientColorCurveEnvironment {
    pub(super) fn new(
        defaults: VfxClientColorCurveDefaults,
        random: &super::client_random::VfxClientRandomCell,
    ) -> Self {
        Self {
            defaults,
            direction_pairs: Default::default(),
            particle_construction: false,
            particle_math: super::VfxClientTrigMode::Sse2,
            random: random.share(),
            model_skin: None,
            particle: None,
        }
    }

    pub(super) fn emitter_motion_settings(&self) -> (u32, super::VfxClientTrigMode, super::client_random::VfxClientRandomCell) {
        (self.defaults.empty_random_type, self.particle_math, self.random.share())
    }

    pub(super) fn with_model_skin(
        mut self,
        environment: Option<&super::model_skin_curves::VfxClientModelSkinCurveEnvironment>,
    ) -> Self {
        self.model_skin = environment.map(|env| env.share());
        self
    }

    pub(super) fn with_particle_constructor(
        mut self,
        environment: Option<&super::particle_curves::VfxClientParticleCurveEnvironment>,
    ) -> Self {
        self.particle = environment.map(|env| env.share());
        self.particle_construction = environment.is_some();
        self
    }
    pub(super) fn evaluate_particle_gravity(
        &self,
        index: usize,
        state: super::particle_curves::VfxClientParticleCurveState,
        p: &crate::parser::AvfxParticle,
        ages: [f32; 2],
    ) -> Option<f32> {
        self.random.with_mut(|random| {
            self.particle
                .as_ref()
                .expect("particle environment retained")
                .gravity(index, state, p, ages, random)
        })
    }
    pub(super) fn with_particle_math(mut self, mode: super::VfxClientTrigMode) -> Self {
        self.particle_math = mode;
        self
    }

    pub(super) fn advance_particle_injection(
        &self,
        index: usize,
        state: super::particle_curves::VfxClientParticleCurveState,
        p: &crate::parser::AvfxParticle,
        ages: [f32; 2],
        delta: f32,
        cache: &super::particle_curves::VfxClientParticleInjectionCache,
    ) -> Result<(), String> {
        self.random.with_mut(|random| {
            cache.advance_motion(
                self.particle
                    .as_ref()
                    .expect("particle environment retained"),
                index,
                state,
                p,
                ages,
                delta,
                self.particle_math,
                random,
            )
        })
    }

    pub(super) fn construct_direction_first(
        &self,
        emitter: &crate::AvfxEmitter,
    ) -> [super::VfxClientScalarCurveState; 3] {
        self.random.with_mut(|random| {
            super::emitter_motion::EmitterFirst::construct(
                emitter,
                self.defaults.empty_random_type,
                random,
            )
            .direction
        })
    }

    pub(super) fn draw_shape_birth(
        &self,
        index: usize,
        emitter: &crate::AvfxEmitter,
        model_count: usize,
        first: Option<[super::VfxClientScalarCurveState; 3]>,
        ages: [f32; 2],
    ) -> Option<super::ShapeBirthDraws> {
        self.random.with_mut(|random| {
            let mut birth =
                super::ShapeBirthDraws::capture(emitter.data.as_ref()?, model_count, random)?;
            if let Some(first) = first {
                let mut cache = self
                    .direction_pairs
                    .lock()
                    .expect("emitter direction cache poisoned");
                birth.direction = Some(super::emitter_shape::injection_direction(
                    emitter,
                    first,
                    ages,
                    cache.entry(index).or_default(),
                    random,
                    self.particle_math,
                ));
            }
            Some(birth)
        })
    }

    pub(super) fn construct_shape_first(
        &self,
        data: &crate::parser::AvfxEmitterData,
    ) -> Option<super::EmitterShapeFirst> {
        self.random.with_mut(|random| {
            super::EmitterShapeFirst::construct(data, self.defaults.empty_random_type, random)
        })
    }

    pub(super) fn parameter_link_settings(
        &self,
    ) -> (
        VfxClientColorCurveDefaults,
        [f32; 3],
        super::client_random::VfxClientRandomCell,
    ) {
        let fallback = self.model_skin.as_ref().map_or([0.; 3], |env| env.defaults.vector_random_fallback);
        (self.defaults, fallback, self.random.share())
    }

    pub(super) fn construct_particle(
        &self,
        particle: &crate::parser::AvfxParticle,
    ) -> Result<
        (
            super::particle_curves::VfxClientParticleCurveState,
            VfxClientColorCurveState,
        ),
        String,
    > {
        self.random.with_mut(|random| {
            super::particle_curves::VfxClientParticleCurveState::construct(
                particle,
                self.defaults,
                random,
            )
        })
    }
    pub(super) fn construct_particle_derived(
        &self,
        state: &mut super::particle_curves::VfxClientParticleCurveState,
        particle: &crate::parser::AvfxParticle,
    ) {
        self.random
            .with_mut(|random| state.construct_derived(particle, self.defaults, random));
    }

    pub(super) fn construct_simple_slots(
        &self,
        particle: &crate::parser::AvfxParticle,
        models: &[crate::parser::VfxModelGeometry],
    ) -> Option<super::powder::client::Constructor> {
        use crate::parser::ParticleType;
        if !particle.simple_anim_enable
            || !matches!(
                particle.particle_type,
                Some(ParticleType::Powder | ParticleType::Line)
            )
        {
            return None;
        }
        let simple = particle.simple.as_ref()?;
        Some(
            self.random.with_mut(|random| {
                super::powder::client::Constructor::capture(simple, models, random)
            }),
        )
    }

    pub(super) fn prewarm_line_slots(
        &self,
        slots: &mut super::powder::SpawnerState,
        simple: &crate::parser::AvfxParticleSimple,
        delta: f32,
    ) -> super::VfxClientRandomState {
        self.random.with_mut(|random| {
            let start = *random;
            // Line lifetime and phase depend on time and first-birth delay.
            // World-space geometry is reconstructed later from the saved parent.
            slots
                .advance(
                    simple,
                    delta,
                    simple.injection_position_type as i8 != 2,
                    Some(random),
                    |_, _, _| ([0.; 3], [0.; 3]),
                )
                .expect("Line has no movement-triggered Powder update");
            start
        })
    }

    pub(super) fn construct_powder_lifetimes(
        &self,
        slots: &mut super::powder::client::Constructor,
        simple: &crate::parser::AvfxParticleSimple,
    ) {
        self.random
            .with_mut(|random| slots.capture_powder_life(simple, random));
    }
    pub(super) fn evaluate_particle_shape_properties(
        &self,
        state: &mut super::particle_curves::VfxClientParticleCurveState,
        particle: &crate::parser::AvfxParticle,
        ages: [f32; 2],
    ) {
        self.random
            .with_mut(|random| state.evaluate_shape_properties(particle, ages, random));
    }
    pub(super) fn evaluate_particle_textures(
        &self,
        index: usize,
        state: super::particle_curves::VfxClientParticleCurveState,
        particle: &crate::parser::AvfxParticle,
        ages: [f32; 2],
    ) -> Option<super::particle_curves::VfxClientParticleTextureValues> {
        self.particle.as_ref().map(|env| {
            self.random
                .with_mut(|random| env.textures(index, state, particle, ages, random))
        })
    }

    pub(super) fn evaluate_particle(
        &self,
        state: &mut super::particle_curves::VfxClientParticleCurveState,
        particle: &crate::parser::AvfxParticle,
        ages: [f32; 2],
    ) {
        let fallback = self
            .model_skin
            .as_ref()
            .map_or([0.0; 3], |env| env.defaults.vector_random_fallback);
        self.random
            .with_mut(|random| state.evaluate(particle, ages, fallback, random));
    }

    pub(super) fn construct_model_skin(
        &self,
        data: &crate::parser::AvfxParticleDataModelSkin,
    ) -> Result<Option<super::model_skin_curves::VfxClientModelSkinCurveState>, String> {
        self.model_skin
            .as_ref()
            .map(|_| {
                self.random.with_mut(|random| {
                    super::model_skin_curves::VfxClientModelSkinCurveState::construct(
                        data,
                        self.defaults,
                        random,
                    )
                })
            })
            .transpose()
    }

    pub(super) fn construct_model_skin_uv(
        &self,
        sets: &[crate::parser::AvfxUvSet],
    ) -> Result<Option<Vec<super::uv_curves::VfxClientUvCurveState>>, String> {
        if self.model_skin.is_none() {
            return Ok(None);
        }
        if sets.len() > 4
            || sets
                .iter()
                .any(|set| set.scale.axis_connect as u8 > 2 || set.scroll.axis_connect as u8 > 2)
        {
            return Err(
                "ModelSkin UV replay requires at most four sets and valid byte XY ACT".into(),
            );
        }
        self.random.with_mut(|random| {
            sets.iter()
                .map(|set| {
                    super::uv_curves::VfxClientUvCurveState::construct(
                        set,
                        self.defaults.empty_random_type,
                        random,
                    )
                })
                .collect::<Result<Vec<_>, _>>()
                .map(Some)
        })
    }

    pub(super) fn evaluate_model_skin_uv(
        &self,
        index: usize,
        states: &mut [super::uv_curves::VfxClientUvCurveState],
        sets: &[crate::parser::AvfxUvSet],
        ages: [f32; 2],
    ) {
        self.random.with_mut(|random| {
            self.model_skin
                .as_ref()
                .expect("retained ModelSkin environment")
                .evaluate_uv(index, states, sets, ages, random)
        });
    }

    pub(super) fn evaluate_model_skin_properties(
        &self,
        state: &mut super::model_skin_curves::VfxClientModelSkinCurveState,
        data: &crate::parser::AvfxParticleDataModelSkin,
        ages: [f32; 2],
    ) {
        let environment = self
            .model_skin
            .as_ref()
            .expect("retained ModelSkin environment");
        self.random.with_mut(|random| {
            state.evaluate_properties(
                data,
                ages,
                self.defaults.empty_rgba,
                environment.defaults,
                random,
            )
        });
    }

    pub(super) fn evaluate_model_skin_numeric(
        &self,
        index: usize,
        state: &mut super::model_skin_curves::VfxClientModelSkinCurveState,
        data: &crate::parser::AvfxParticleDataModelSkin,
        ages: [f32; 2],
    ) {
        self.random.with_mut(|random| {
            self.model_skin
                .as_ref()
                .expect("retained ModelSkin environment")
                .evaluate_numeric(index, state, data, ages, self.defaults.empty_rgba, random)
        });
    }

    pub(super) fn construct(&self, color: &AvfxColorCurve) -> VfxClientColorCurveState {
        self.random
            .with_mut(|random| VfxClientColorCurveState::construct(color, self.defaults, random))
    }

    pub(super) fn evaluate(
        &self,
        state: VfxClientColorCurveState,
        color: &AvfxColorCurve,
        local: f32,
        total: f32,
    ) -> [f32; 4] {
        self.random
            .with_mut(|random| state.evaluate(color, local, total, random))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{AvfxCurve, AvfxCurveKey};

    fn zero_random(animated: bool) -> AvfxCurve {
        let mut keys = vec![AvfxCurveKey {
            time: 0,
            interpolation: 1,
            x: 0.0,
            y: 0.0,
            z: -0.0,
        }];
        if animated {
            keys.push(AvfxCurveKey {
                time: 10,
                ..keys[0]
            });
        }
        AvfxCurve {
            keys,
            random_type: 4,
            ..Default::default()
        }
    }

    #[test]
    fn color_always_draws_for_animated_zero_at_repeated_age_but_skips_single_zero() {
        let defaults = VfxClientColorCurveDefaults {
            empty_random_type: 4,
            empty_rgba: [1.0; 4],
        };
        let mut color = AvfxColorCurve::default();
        color.random[0] = Some(zero_random(false));
        color.random[1] = Some(zero_random(true));
        color.random[4] = Some(zero_random(true));
        let mut random = VfxClientRandomState::from_words([1, 2, 3, 4]);
        let state = VfxClientColorCurveState::construct(&color, defaults, &mut random);
        assert_eq!(random.words(), [1, 2, 3, 4]);
        let mut expected = random;
        for _ in 0..2 {
            expected.next_u16();
            expected.next_u16();
            assert_eq!(state.evaluate(&color, 5.0, 5.0, &mut random), [1.0; 4]);
            assert_eq!(random, expected);
        }
    }

    #[test]
    fn color_first_initializes_disabled_channels_from_shared_empty_descriptor() {
        let mut color = AvfxColorCurve::default();
        // An authored empty Always descriptor is replaced with shared RanT=0.
        color.random[0] = Some(AvfxCurve {
            random_type: 4,
            ..Default::default()
        });
        let mut random = VfxClientRandomState::from_words([1, 2, 3, 4]);
        let state = VfxClientColorCurveState::construct(
            &color,
            VfxClientColorCurveDefaults {
                empty_random_type: 0,
                empty_rgba: [0.75, 0.25, 2.0, 0.5],
            },
            &mut random,
        );
        let after_first = random;
        assert_ne!(random.words(), [1, 2, 3, 4]);
        assert_eq!(
            state.evaluate(&color, f32::NAN, f32::INFINITY, &mut random),
            [0.75, 0.25, 2.0, 0.5]
        );
        assert_eq!(random, after_first);
    }
}
