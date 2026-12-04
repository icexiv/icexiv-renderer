/// The scene has three deliberately different clocks.
///
/// * material time advances even while VFX playback is disabled;
/// * host time advances on every fixed host step;
/// * simulation time advances only while effects are enabled.
///
/// Keeping them explicit prevents a future `Scene::advance` refactor from
/// accidentally changing the legacy `EffectPlayer` replay semantics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneClock {
    pub material_seconds: f64,
    pub host_tick: u64,
    pub tick: u64,
    pub remainder: f64,
}

impl SceneClock {
    pub fn advance_material(&mut self, delta: f64) {
        self.material_seconds += delta.clamp(0., 0.1);
    }

    pub fn push_delta(&mut self, delta: f64) {
        self.remainder += delta.clamp(0., 0.1);
    }

    /// Consume one 60 Hz host step. Returns whether simulation also advanced.
    pub fn next_step(&mut self, enabled: bool) -> bool {
        if self.remainder + 1e-10 < 1. / 60. {
            return false;
        }
        self.host_tick += 1;
        if enabled {
            self.tick += 1;
        }
        self.remainder -= 1. / 60.;
        true
    }

    pub fn has_step(&self) -> bool {
        self.remainder + 1e-10 >= 1. / 60.
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_effects_advance_host_and_material_but_not_simulation() {
        let mut clock = SceneClock::default();
        clock.advance_material(1. / 60.);
        clock.push_delta(1. / 60.);
        assert!(clock.next_step(false));
        assert_eq!(clock.host_tick, 1);
        assert_eq!(clock.tick, 0);
        assert_eq!(clock.material_seconds, 1. / 60.);
    }

    #[test]
    fn enabled_effects_advance_all_clocks() {
        let mut clock = SceneClock::default();
        clock.advance_material(1. / 60.);
        clock.push_delta(1. / 60.);
        assert!(clock.next_step(true));
        assert_eq!(clock.host_tick, 1);
        assert_eq!(clock.tick, 1);
    }

    #[test]
    fn remainder_accumulates_without_consuming_early_steps() {
        let mut clock = SceneClock::default();
        clock.push_delta(1. / 120.);
        assert!(!clock.has_step());
        assert!(!clock.next_step(true));
        clock.push_delta(1. / 120.);
        assert!(clock.has_step());
        assert!(clock.next_step(true));
        assert_eq!(clock.host_tick, 1);
        assert_eq!(clock.tick, 1);
        assert!(clock.remainder.abs() < 1e-10);
    }
}
