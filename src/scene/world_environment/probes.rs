//! World-space sampling of timed local AMB records and local ENVB sections.
use super::*;

pub struct LocalProbe {
    center: Vec3,
    half_size: Vec3,
    fade: f32,
    source: ProbeSource,
}

enum ProbeSource {
    Ambient(AmbientPhases),
    Environment(Box<WorldEnvironment>),
}

impl LocalProbe {
    fn new(center: Vec3, half_size: Vec3, fade: f32, source: ProbeSource) -> Result<Self> {
        ensure!(
            center.is_finite()
                && half_size.is_finite()
                && fade.is_finite()
                && fade > 0.
                && half_size.min_element() >= fade,
            "invalid probe box or fade"
        );
        Ok(Self {
            center,
            half_size,
            fade,
            source,
        })
    }

    /// Slot indices belong to this AMB and are independent of global weather IDs.
    pub fn from_amb(
        bytes: &[u8],
        slot: u16,
        center: Vec3,
        half_size: Vec3,
        fade: f32,
    ) -> Result<Self> {
        let table = AmbientTable::parse(bytes)?;
        ensure!(
            matches!(table, AmbientTable::Probe { .. }),
            "expected local AMB"
        );
        Self::new(
            center,
            half_size,
            fade,
            ProbeSource::Ambient(table.phases(slot)?),
        )
    }

    /// Use the sky SH of a local LVB reference resolved with WorldEnvironment::from_lvb.
    pub fn from_environment(
        env: WorldEnvironment,
        center: Vec3,
        half_size: Vec3,
        fade: f32,
    ) -> Result<Self> {
        Self::new(
            center,
            half_size,
            fade,
            ProbeSource::Environment(Box::new(env)),
        )
    }

    fn weight(&self, position: Vec3) -> f32 {
        let distance = (self.half_size - (position - self.center).abs()).min_element();
        let t = (distance / self.fade).clamp(0., 1.);
        t * t * (3. - 2. * t)
    }
}

impl WorldEnvironment {
    /// Blend the local diffuse/specular SH at the scene's world-space anchor.
    /// Normalize overlaps and retain the global sky in uncovered regions.
    pub fn sample_at(
        &self,
        seconds: f32,
        position: Vec3,
        probes: &[LocalProbe],
    ) -> Result<WeatherLighting> {
        ensure!(position.is_finite(), "invalid probe position");
        let mut sample = self.sample(seconds)?;
        let mut sum = [Vec3::ZERO; 9];
        let mut total = 0.;
        for probe in probes {
            let weight = probe.weight(position);
            if weight == 0. {
                continue;
            }
            let local = match &probe.source {
                ProbeSource::Environment(env) => env.sample(seconds)?.sh,
                ProbeSource::Ambient(amb) => {
                    let rgb = amb.sample(seconds).context("invalid local phase")?;
                    std::array::from_fn(|i| Vec3::new(rgb[0][i], rgb[1][i], rgb[2][i]))
                }
            };
            total += weight;
            for (acc, sh) in sum.iter_mut().zip(local) {
                *acc += sh * weight;
            }
        }
        for (sky, acc) in sample.sh.iter_mut().zip(sum) {
            *sky = *sky * (1. - total).max(0.) + acc / total.max(1.);
        }
        Ok(sample)
    }
}

#[test]
fn probe_box_smoothly_fades_inside_faces() {
    let p = LocalProbe::new(
        Vec3::ZERO,
        Vec3::splat(2.),
        1.,
        ProbeSource::Ambient(Default::default()),
    )
    .unwrap();
    for (x, w) in [
        (0., 1.),
        (1., 1.),
        (1.25, 0.84375),
        (-1.5, 0.5),
        (2., 0.),
        (9., 0.),
    ] {
        assert_eq!(p.weight(Vec3::X * x), w);
    }
}
