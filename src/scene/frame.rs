use anyhow::{Result, ensure};

/// All host-controlled inputs for one rendered frame.
///
/// The legacy `EffectPlayer::frame` entry point still accepts the individual
/// scalar arguments and adapts them into this value. New code should prefer a
/// structured input so simulation and rendering cannot disagree about the
/// viewport, camera, delta, or effect visibility.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FrameInput {
    pub viewport: [u32; 2],
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub delta: f64,
    pub enabled: bool,
}

impl FrameInput {
    pub(crate) fn validate(self) -> Result<()> {
        ensure!(
            !self.viewport.contains(&0)
                && self.delta.is_finite()
                && self.yaw.is_finite()
                && self.pitch.is_finite()
                && self.zoom.is_finite(),
            "invalid effect frame"
        );
        Ok(())
    }

    pub(crate) fn clamped_delta(self) -> f64 {
        self.delta.clamp(0., 0.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_viewport_camera_and_delta() {
        let valid = FrameInput {
            viewport: [640, 480],
            yaw: 0.,
            pitch: 0.,
            zoom: 1.,
            delta: 1. / 60.,
            enabled: true,
        };
        assert!(valid.validate().is_ok());
        assert!(
            FrameInput {
                viewport: [0, 480],
                ..valid
            }
            .validate()
            .is_err()
        );
        assert!(
            FrameInput {
                delta: f64::NAN,
                ..valid
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn delta_is_clamped_for_legacy_frame_semantics() {
        let mut input = FrameInput {
            viewport: [1, 1],
            yaw: 0.,
            pitch: 0.,
            zoom: 1.,
            delta: 10.,
            enabled: true,
        };
        assert_eq!(input.clamped_delta(), 0.1);
        input.delta = -1.;
        assert_eq!(input.clamped_delta(), 0.);
    }
}
