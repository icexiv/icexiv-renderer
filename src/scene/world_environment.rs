//! Map lighting from ENVS v6 and the global variant-1 sky AMB.
//! Select the authored weather owner ID explicitly; this module does not schedule weather.
use crate::assets::{AsyncResource, Resource, SyncResource};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use icexiv_data::{
    amb::Amb,
    envb::{self, ColorIntensity, Envb, GlobalLighting, HeightFog},
    lvb,
};

const SKYLIGHT: &str = "bgcommon/nature/sky/ambient/skylight.amb";

/// One ENVS section, with its decoded keyframes and the selected sky's AMB phases.
pub struct WorldEnvironment {
    cycle: f32,
    lighting: Keys<GlobalLighting>,
    fog: Option<Keys<HeightFog>>,
    tone: Option<Keys<envb::ToneMapping>>,
    sky: Vec<[[f32; 9]; 3]>,
}

/// Immutable scene-linear sample. Key direction points from the surface toward the light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherLighting {
    pub(crate) direction: Vec3,
    pub(crate) key: Vec3,
    pub(crate) sh: [Vec3; 9],
    pub(crate) ambient_scale: f32,
    pub(crate) ambient_fill: Vec3,
    /// Preview LUT controls derived from track 0 and track 9.
    pub(crate) grade_gain: Vec3,
    pub(crate) grade_saturation: f32,
    pub(crate) grade_gamma: f32,
    pub height_fog: Option<WeatherFog>,
}

/// ENVB track 13 world fog in the same coordinate system as the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherFog {
    pub color: Vec3,
    pub density: f32,
    pub height: f32,
    pub height_falloff: f32,
    pub start_distance: f32,
    pub second_density_percent: f32,
    pub second_height_delta: f32,
    pub second_height_falloff: f32,
    pub directional_color: Vec3,
    pub directional_start_distance: f32,
    pub directional_exponent: f32,
}

impl WeatherFog {
    fn interpolate(a: HeightFog, b: HeightFog, w: f32) -> Self {
        Self {
            second_density_percent: mix(a.second_density_percent, b.second_density_percent, w)
                .max(0.),
            second_height_delta: mix(a.second_height_delta, b.second_height_delta, w),
            second_height_falloff: mix(a.second_height_falloff, b.second_height_falloff, w).max(0.),
            directional_color: (radiance(a.directional_color) * a.directional_intensity.max(0.))
                .lerp(
                    radiance(b.directional_color) * b.directional_intensity.max(0.),
                    w,
                ),
            directional_start_distance: mix(
                a.directional_start_distance,
                b.directional_start_distance,
                w,
            )
            .max(0.),
            directional_exponent: mix(a.directional_exponent, b.directional_exponent, w).max(0.),
            color: radiance(a.color).lerp(radiance(b.color), w),
            density: mix(a.density, b.density, w).max(0.),
            height: mix(a.height, b.height, w),
            height_falloff: mix(a.height_falloff, b.height_falloff, w).max(0.),
            start_distance: mix(a.start_distance, b.start_distance, w).max(0.),
        }
    }
}

struct Keys<T> {
    times: Vec<f32>,
    values: Vec<T>,
}

impl<T: Copy> Keys<T> {
    fn read(
        track: envb::Track<'_>,
        read: impl Fn(&envb::Track<'_>, usize) -> Result<(f32, T)>,
        cycle: f32,
    ) -> Result<Self> {
        let mut times = Vec::new();
        let mut values = Vec::new();
        for i in 0..track.key_count() {
            let (seconds, value) = read(&track, i)?;
            times.push(seconds);
            values.push(value);
        }
        ensure!(
            envb::periodic_key_span(&times, cycle, 0.).is_some(),
            "invalid ENVB key times in track {}",
            track.id
        );
        Ok(Self { times, values })
    }

    fn span(&self, cycle: f32, seconds: f32) -> (T, T, f32) {
        let (a, b, w) = envb::periodic_key_span(&self.times, cycle, seconds)
            .expect("validated cycle, keys and sample time");
        (self.values[a], self.values[b], w)
    }
}

impl WorldEnvironment {
    /// Follow an LVB environment record by its authored index and load the global skylight AMB.
    pub fn from_lvb(
        source: &mut impl Resource,
        path: &str,
        reference_index: u32,
        environment: usize,
        weather_id: u32,
    ) -> Result<Self> {
        crate::assets::resource::block_on_ready(Self::from_lvb_async(
            &SyncResource::new(source),
            path,
            reference_index,
            environment,
            weather_id,
        ))
    }

    /// Resolve the same map resources through an asynchronous asset backend.
    pub async fn from_lvb_async(
        source: &impl AsyncResource,
        path: &str,
        reference_index: u32,
        environment: usize,
        weather_id: u32,
    ) -> Result<Self> {
        let layout = source.read(path).await?;
        let mut envb_path = None;
        for entry in lvb::environment_refs(&layout)? {
            let entry = entry?;
            if entry.index == reference_index {
                ensure!(
                    envb_path.replace(entry.envb).is_none(),
                    "ambiguous LVB environment reference {reference_index} in {path}"
                );
            }
        }
        let envb_path = envb_path.with_context(|| {
            format!("missing environment reference {reference_index} in {path}")
        })?;
        crate::paths::validate_game_path(envb_path)?;
        Self::parse(
            &source.read(envb_path).await?,
            &source.read(SKYLIGHT).await?,
            environment,
            weather_id,
        )
    }

    /// Select an ENVB environment by ordinal and a section by owner ID. Use the footer parameter
    /// as the sky group ID (verified on the sampled Win32 maps).
    pub fn parse(envb: &[u8], amb: &[u8], environment: usize, weather_id: u32) -> Result<Self> {
        let table = Envb::parse(envb)?;
        let mut selected = None;
        for section in table.sections(environment)? {
            let section = section?;
            if section.owner_id == weather_id {
                ensure!(
                    selected.replace(section).is_none(),
                    "ambiguous ENVB weather owner {weather_id}"
                );
            }
        }
        let section =
            selected.with_context(|| format!("missing ENVB weather owner {weather_id}"))?;
        let cycle = section.cycle_seconds;
        let amb = Amb::parse(amb)?;
        let group = amb
            .group(section.parameter.try_into()?)
            .context("missing AMB sky group")?;
        ensure!(group.record_count() > 0, "empty AMB sky group");
        let sky = (0..group.record_count())
            .map(|i| Ok(group.coefficients(i)?.context("missing AMB phase")?))
            .collect::<Result<Vec<_>>>()?;
        let mut lighting = None;
        let mut fog = None;
        let mut tone = None;
        for track in section.tracks() {
            let track = track?;
            match track.id {
                0 => {
                    lighting = Some(Keys::read(
                        track,
                        |t, i| {
                            let v = t.global_lighting(i)?;
                            Ok((v.seconds, v))
                        },
                        cycle,
                    )?)
                }
                9 => {
                    tone = Some(Keys::read(track, |t, i| {
                        let v = t.tone_mapping(i)?;
                        Ok((v.seconds, v))
                    }, cycle)?)
                }
                13 => {
                    fog = Some(Keys::read(
                        track,
                        |t, i| {
                            let v = t.height_fog(i)?;
                            Ok((v.seconds, v))
                        },
                        cycle,
                    )?)
                }
                _ => {}
            }
        }
        Ok(Self {
            cycle,
            lighting: lighting.context("section has no global lighting track")?,
            fog,
            tone,
            sky,
        })
    }

    /// Sample a game-day time in seconds. Negative and multi-day values wrap.
    pub fn sample(&self, seconds: f32) -> Result<WeatherLighting> {
        ensure!(seconds.is_finite(), "nonfinite environment time");
        let phase = f64::from(seconds).rem_euclid(self.cycle.into()) / f64::from(self.cycle);
        let (a, b, w) = self.lighting.span(self.cycle, seconds);
        let sun = radiance(a.sunlight).lerp(radiance(b.sunlight), w);
        let moon = radiance(a.moonlight).lerp(radiance(b.moonlight), w);
        // Preview meridian with a fixed 30-degree latitude, noon at phase 0.5.
        // ENVB's global lighting keys contain no azimuth or latitude.
        let hour_angle = ((phase - 0.5) * std::f64::consts::TAU) as f32;
        let (sin, cos) = hour_angle.sin_cos();
        let solar = Vec3::new(-sin, 0.8660254 * cos, 0.5 * cos);
        let (direction, key) = if solar.y >= 0. {
            (solar, sun)
        } else {
            (-solar, moon)
        };
        let cursor = phase * self.sky.len() as f64;
        let lo = cursor.floor() as usize % self.sky.len();
        let hi = (lo + 1) % self.sky.len();
        let sh = std::array::from_fn(|i| {
            let color = |idx: usize| Vec3::from_array(std::array::from_fn(|c| self.sky[idx][c][i]));
            color(lo).lerp(color(hi), cursor.fract() as f32)
        });
        let mut sample = WeatherLighting {
            direction,
            key,
            sh,
            ambient_scale: mix(a.ambient_scale, b.ambient_scale, w).max(0.),
            ambient_fill: (radiance(a.extra_ambient) * a.extra_ambient_weight)
                .lerp(radiance(b.extra_ambient) * b.extra_ambient_weight, w),
            // Track 9 exposes raw scalars, not a display transform. Use its
            // authored middle grey and tone scale to shape this preview LUT.
            grade_gamma: self.tone.as_ref().map_or(1., |keys| {
                let (a, b, w) = keys.span(self.cycle, seconds);
                let gamma = |t: envb::ToneMapping| (t.adapted_luminance_wxy[0].max(0.01) / 0.18)
                    .powf(-0.25) * t.tone_map_yx[0].clamp(0.5, 2.);
                mix(gamma(a), gamma(b), w).clamp(0.5, 2.)
            }),
            grade_saturation: mix(a.ambient_saturation, b.ambient_saturation, w).clamp(0., 2.),
            grade_gain: if key.max_element() > 0.001 {
                Vec3::ONE.lerp(key / key.max_element(), 0.4)
            } else { Vec3::ONE },
            height_fog: None,
        };
        if let Some(fog) = &self.fog {
            let (a, b, w) = fog.span(self.cycle, seconds);
            if a.update_height_fog {
                sample.height_fog = Some(WeatherFog::interpolate(a, b, w));
            }
        }
        Ok(sample)
    }
}

fn mix(a: f32, b: f32, w: f32) -> f32 {
    a * (1. - w) + b * w
}
fn radiance(c: ColorIntensity) -> Vec3 {
    let [r, g, b, _] = c.rgba.map(crate::color::srgb_to_linear);
    Vec3::new(r, g, b) * c.intensity.max(0.)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fog_interpolates_second_layer_and_directional_keys() {
        let white = ColorIntensity { rgba: [255; 4], intensity: 1. };
        let a = HeightFog {
            seconds: 0., color: white, density: 0.5, height: -10., height_falloff: 1.,
            start_distance: 12., second_density_percent: 0.8, second_height_delta: 10.,
            second_height_falloff: 5., directional_color: white, directional_intensity: 2.,
            directional_start_distance: 20., directional_exponent: 1., update_height_fog: true,
        };
        let b = HeightFog { second_density_percent: 0., second_height_delta: -10.,
            second_height_falloff: 1., directional_intensity: 0., directional_start_distance: 40.,
            directional_exponent: 9., ..a };
        let mid = WeatherFog::interpolate(a, b, 0.5);
        assert_eq!(mid.second_density_percent, 0.4);
        assert_eq!((mid.second_height_delta, mid.second_height_falloff), (0., 3.));
        assert_eq!((mid.directional_start_distance, mid.directional_exponent), (30., 5.));
        assert_eq!(mid.directional_color, Vec3::ONE);
    }

    #[test]
    fn cyclic_weather_samples_key_and_ambient_across_midnight() {
        let color = |rgba| ColorIntensity {
            rgba,
            intensity: 1.,
        };
        let night = GlobalLighting {
            seconds: 0.,
            ambient_scale: 1.,
            ambient_saturation: 1.,
            ambient_attenuation: 1.,
            extra_ambient_weight: 0.,
            sunlight: color([255, 255, 255, 255]),
            extra_ambient: color([0; 4]),
            moonlight: color([0, 0, 255, 255]),
        };
        let env = WorldEnvironment {
            cycle: 86400.,
            lighting: Keys {
                times: vec![0., 43200.],
                values: vec![
                    night,
                    GlobalLighting {
                        seconds: 43200.,
                        ambient_scale: 3.,
                        ..night
                    },
                ],
            },
            sky: vec![[[0.; 9]; 3], [[1.; 9]; 3]],
            fog: None,
            tone: None,
        };
        let day = env.sample(43200.).unwrap();
        let midnight = env.sample(0.).unwrap();
        assert_eq!(day.key, Vec3::ONE);
        assert_eq!(midnight.key, Vec3::Z);
        let dusk = env.sample(-21600.).unwrap();
        assert_eq!(dusk, env.sample(64800.).unwrap());
        assert_eq!(dusk.ambient_scale, 2.);
        assert_eq!(dusk.sh[0], Vec3::splat(0.5));
        assert!(env.sample(36000.).unwrap().direction.x > 0.);
        assert!(env.sample(50400.).unwrap().direction.x < 0.);
        assert!(env.sample(f32::NAN).is_err());
        assert!(midnight.height_fog.is_none());
    }
}
