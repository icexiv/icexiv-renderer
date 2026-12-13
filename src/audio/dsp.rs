//! Stereo biquads with independent transposed direct-form II channel state.
use anyhow::{Result, ensure};

#[derive(Clone, Copy)]
pub enum Pass {
    Low,
    High,
    Band,
}

pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    state: [[f64; 2]; 2],
}

impl Biquad {
    /// Cutoff as a fraction of Nyquist, linear post-filter gain.
    pub fn new(pass: Pass, cutoff: f32, q: f32, gain: f32) -> Result<Self> {
        ensure!(
            cutoff > 0. && cutoff < 1. && q.is_finite() && q > 0. && gain.is_finite(),
            "invalid biquad parameters"
        );
        let (s, c) = (std::f64::consts::PI * f64::from(cutoff)).sin_cos();
        let alpha = s / (2. * f64::from(q));
        let b = match pass {
            Pass::Low => [(1. - c) / 2., 1. - c, (1. - c) / 2.],
            Pass::High => [(1. + c) / 2., -1. - c, (1. + c) / 2.],
            Pass::Band => [alpha, 0., -alpha],
        };
        Ok(Self {
            b: b.map(|v| v * f64::from(gain) / (1. + alpha)),
            a: [-2. * c / (1. + alpha), (1. - alpha) / (1. + alpha)],
            state: Default::default(),
        })
    }
    pub fn process(&mut self, mut frame: [f32; 2]) -> [f32; 2] {
        for (sample, z) in frame.iter_mut().zip(&mut self.state) {
            let x = f64::from(*sample);
            let y = self.b[0] * x + z[0];
            z[0] = self.b[1] * x - self.a[0] * y + z[1];
            z[1] = self.b[2] * x - self.a[1] * y;
            *sample = y as f32;
        }
        frame
    }
}

#[test]
fn biquad_bands_preserve_channel_isolation() -> Result<()> {
    for (pass, band) in [(Pass::Low, 0), (Pass::Band, 1), (Pass::High, 2)] {
        for (i, f) in [0.01, 0.25, 0.99].into_iter().enumerate() {
            let mut filter = Biquad::new(pass, 0.25, 2., 0.5)?;
            let power = (0..4096)
                .map(|n| {
                    let [left, right] =
                        filter.process([(n as f32 * std::f32::consts::PI * f).sin(), 0.]);
                    assert_eq!(right, 0.);
                    left * left
                })
                .sum::<f32>()
                / 4096.;
            if i == band {
                assert!((power - 0.125).abs() < 0.01)
            } else if i != 1 {
                assert!(power < 0.001)
            }
        }
    }
    Ok(())
}
