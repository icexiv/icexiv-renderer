use super::{
    SplitMix64, VfxClientColorCurveDefaults, VfxClientColorCurveState, VfxClientRandomState,
    VfxClientVectorCurveState, client_random::VfxClientRandomCell,
    color_curves::VfxClientColorCurveEnvironment,
};
use crate::parser::AvfxParticle;
use std::sync::{Arc, Mutex};

/// One type-8 object per emitter item batch. Recipients reference its cache
/// independently of their transform parent and of their own particle curve clocks.
#[derive(Clone, Copy, Debug)]
pub(super) struct Values {
    pub xyz: [[f32; 3]; 3],
    pub color: [f32; 4],
}

impl Values {
    fn initial() -> Self {
        // 140408510 zeros the vector cache; the base constructor seeds white.
        Self {
            xyz: [[0.; 3]; 3],
            color: [1.; 4],
        }
    }

    pub(super) fn apply_xyz(self, channel: usize, value: [f32; 3]) -> [f32; 3] {
        std::array::from_fn(|i| {
            if channel == 0 {
                self.xyz[channel][i] * value[i]
            } else {
                self.xyz[channel][i] + value[i]
            }
        })
    }

    pub(super) fn apply_color(self, color: [f32; 4]) -> [f32; 4] {
        std::array::from_fn(|i| self.color[i] * color[i])
    }
}

pub(super) type Shared = Arc<Mutex<Values>>;

pub(super) struct Source {
    pub(super) emitter_index: usize,
    color: VfxClientColorCurveState,
    vectors: [VfxClientVectorCurveState; 3],
    random: VfxClientRandomCell,
    fallback: [f32; 3],
}

impl Source {
    pub(super) fn new(
        definition: &AvfxParticle,
        environment: Option<&VfxClientColorCurveEnvironment>,
        id: u64,
        emitter_index: usize,
    ) -> Result<(Self, Shared), String> {
        let (defaults, fallback, random) = environment.map_or_else(
            || {
                let mut seed = SplitMix64::seeded(id, 0, 0, 0x5072_4c6b);
                let words = std::array::from_fn(|_| seed.next_u64() as u32);
                (
                    VfxClientColorCurveDefaults {
                        empty_random_type: 0,
                        empty_rgba: [1.; 4],
                    },
                    [0.; 3],
                    VfxClientRandomCell::new(VfxClientRandomState::from_words(words)),
                )
            },
            VfxClientColorCurveEnvironment::parameter_link_settings,
        );
        let (color, vectors) = random.with_mut(|random| {
            let color = VfxClientColorCurveState::construct(&definition.color, defaults, random);
            let vectors = [
                &definition.scale,
                &definition.rotation,
                &definition.position,
            ]
            .map(|curve| {
                VfxClientVectorCurveState::construct(curve, defaults.empty_random_type, random)
            });
            (color, vectors)
        });
        let [Some(scale), Some(rotation), Some(position)] = vectors else {
            return Err("PrLk requires valid linked particle vector connection modes".into());
        };
        Ok((
            Self {
                emitter_index,
                color,
                vectors: [scale, rotation, position],
                random,
                fallback,
            },
            Arc::new(Mutex::new(Values::initial())),
        ))
    }

    pub(super) fn evaluate(&self, definition: &AvfxParticle, ages: [f32; 2]) -> Values {
        self.random.with_mut(|random| {
            let curves = [
                &definition.scale,
                &definition.rotation,
                &definition.position,
            ];
            let xyz = std::array::from_fn(|i| {
                self.vectors[i].evaluate(
                    curves[i],
                    ages,
                    if i == 0 { 1. } else { 0. },
                    self.fallback,
                    random,
                )
            });
            let color = self
                .color
                .evaluate(&definition.color, ages[0], ages[1], random);
            Values { xyz, color }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires XIV_GAME_DIR Win32 retail data"]
    fn retail_parameter_caches_and_recipient_channels_match_client_bits() {
        let file = crate::retail_tests::file("ffxiv/080000.win32.dat0", 1542955008);
        let golden: serde_json::Value =
            serde_json::from_str(include_str!("fixtures/parameter-retail.json")).unwrap();
        for case in golden.as_array().unwrap() {
            let idx = case["idx"].as_u64().unwrap() as usize;
            let p = &file.particles[idx];
            assert_eq!(p.particle_type, Some(crate::ParticleType::Parameter));
            let rng = VfxClientRandomCell::new(VfxClientRandomState::from_words([
                123456789, 362436069, 521288629, 88675123,
            ]));
            let env = VfxClientColorCurveEnvironment::new(
                VfxClientColorCurveDefaults {
                    empty_random_type: 0,
                    empty_rgba: [1.; 4],
                },
                &rng,
            );
            let (source, _) = Source::new(p, Some(&env), 0, 7).unwrap();
            let first: Vec<_> = source
                .vectors
                .iter()
                .flat_map(|vector| vector.first_percentages())
                .chain(source.color.first_percentages())
                .collect();
            assert_eq!(serde_json::json!(first), case["first"]);
            assert_eq!(serde_json::json!(rng.get().words()), case["rand"]);
            for step in case["steps"].as_array().unwrap() {
                let age = step["age"].as_f64().unwrap() as f32;
                let values = source.evaluate(p, [age; 2]);
                assert_eq!(
                    serde_json::json!(values.xyz.map(|v| v.map(f32::to_bits))),
                    step["xyz"]
                );
                assert_eq!(
                    serde_json::json!(values.color.map(f32::to_bits)),
                    step["col"]
                );
                for (channel, input) in [[2., 3., 4.], [0.25, 0.5, 0.75], [10., 11., 12.]]
                    .into_iter()
                    .enumerate()
                {
                    assert_eq!(
                        serde_json::json!(values.apply_xyz(channel, input).map(f32::to_bits)),
                        step["changed"][channel]
                    );
                }
                assert_eq!(
                    serde_json::json!(values.apply_color([0.2, 0.4, 0.6, 0.8]).map(f32::to_bits)),
                    step["changed"][3]
                );
                assert_eq!(serde_json::json!(rng.get().words()), step["rand"]);
            }
        }
    }
}
