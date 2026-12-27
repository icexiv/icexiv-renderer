//! Eorzea-time sampling of map weather, AMB lighting and sky layers.
pub mod ambient;
pub mod color_filter;
mod probes;
pub(crate) mod reflection;
pub use color_filter::{WeatherColorFilter, WeatherToneMap};
pub use reflection::{EnvProbeMode, EnvProbeSettings, STUDIO_PROBE};
mod region;
use self::ambient::{AmbientPhases, AmbientTable};
use crate::assets::{AsyncResource, Resource, SyncResource};
use anyhow::{Context, Result, ensure};
use glam::Vec3;
use icexiv_data::{
    envb::{self, ColorIntensity, Envb, GlobalLighting, HeightFog},
    lvb,
};
pub use probes::{LocalProbe, ProbeBinding};
pub use region::RegionWeather;

const SKYLIGHT: &str = "bgcommon/nature/sky/ambient/skylight.amb";

/// One ENVS section, with its decoded keyframes and the selected sky's AMB phases.
pub struct WorldEnvironment {
    pub(super) lvb: Option<String>,
    cycle: f32,
    lighting: Keys<GlobalLighting>,
    fog: Option<Keys<(HeightFog, Vec3)>>,
    tone: Option<Keys<envb::ToneMapping>>,
    color_filter: Option<Keys<color_filter::EnvbColorFilterKey>>,
    sky: AmbientPhases,
    latitude: f32,
    cloud: Option<Keys<envb::Cloud>>,
    stars: Option<Keys<envb::Starfield>>,
}

/// Immutable scene-linear sample. Key direction points from the surface toward the light.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherLighting {
    pub direction: Vec3,
    pub sun_direction: Vec3,
    pub moon_direction: Vec3,
    pub solar_altitude_radians: f32,
    pub lunar_altitude_radians: f32,
    pub is_day: bool,
    pub(crate) sky_phase: f32,
    pub cloud_ids: [u32; 2],
    pub(crate) cloud_mix: f32,
    pub(crate) moon_phase: f32,
    full_key: Vec3,
    pub(crate) cloud_cover: f32,
    pub(crate) star_brightness: f32,
    pub(crate) key: Vec3,
    pub(crate) sh: [Vec3; 9],
    pub(crate) ambient_scale: f32,
    pub(crate) ambient_fill: Vec3,
    /// Preview LUT controls derived from track 0 and track 9.
    pub(crate) grade_gain: Vec3,
    pub(crate) grade_saturation: f32,
    pub(crate) grade_gamma: f32,
    /// Decoded ENVB Track 9 (`ToneMapLut`) parameters after client CPU transforms.
    pub tone_map: Option<WeatherToneMap>,
    /// Decoded ENVB Track 10 (`ColorFilter` / `ColorFilter_DarkBlend` `"007V"`) parameters.
    pub color_filter: Option<WeatherColorFilter>,
    pub height_fog: Option<WeatherFog>,
}

impl WeatherLighting {
    /// Angle in radians from full moon. ENVB track 0 supplies the full-moon radiance.
    pub fn with_moon_phase(mut self, radians: f32) -> Result<Self> {
        ensure!(radians.is_finite(), "invalid moon phase");
        if !self.is_day {
            self.key = self.full_key * (0.5 + 0.5 * radians.cos());
        }
        self.moon_phase = radians;
        Ok(self)
    }
}

/// ENVB track 13 world fog in the same coordinate system as the scene.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WeatherFog {
    /// Track 13 offsets 8, 12 and 16. Start, slope per thousand, secondary start.
    pub distance: Vec3,
    pub distance_opacity: f32,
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
    fn blend(a: Option<Self>, b: Option<Self>, w: f32) -> Option<Self> {
        let clear = |fog: Self| Self { density: 0., distance_opacity: 0., ..fog };
        let a = a.or_else(|| b.map(clear))?;
        let b = b.unwrap_or_else(|| clear(a));
        Some(Self {
            distance: a.distance.lerp(b.distance, w),
            distance_opacity: mix(a.distance_opacity, b.distance_opacity, w),
            color: a.color.lerp(b.color, w),
            directional_color: a.directional_color.lerp(b.directional_color, w),
            density: mix(a.density, b.density, w),
            height: mix(a.height, b.height, w),
            height_falloff: mix(a.height_falloff, b.height_falloff, w),
            start_distance: mix(a.start_distance, b.start_distance, w),
            second_density_percent: mix(a.second_density_percent, b.second_density_percent, w),
            second_height_delta: mix(a.second_height_delta, b.second_height_delta, w),
            second_height_falloff: mix(a.second_height_falloff, b.second_height_falloff, w),
            directional_start_distance: mix(
                a.directional_start_distance,
                b.directional_start_distance,
                w,
            ),
            directional_exponent: mix(a.directional_exponent, b.directional_exponent, w),
        })
    }

    fn interpolate((a, da): (HeightFog, Vec3), (b, db): (HeightFog, Vec3), w: f32) -> Self {
        Self {
            distance: da.lerp(db, w),
            distance_opacity: mix(a.color.rgba[3] as f32, b.color.rgba[3] as f32, w) / 255.,
            second_density_percent: mix(a.second_density, b.second_density, w)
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
        let mut env = Self::parse(
            &source.read(envb_path).await?,
            &source.read(SKYLIGHT).await?,
            environment,
            weather_id,
        )?;
        // SCN1 general +0x10 supplies a signed map environment parameter. Treat it as orbit tilt
        // in degrees (preview calibration, not a confirmed client field name).
        let general = i32::from_le_bytes(layout[20..24].try_into()?);
        let at = 20usize
            .checked_add_signed(general as isize)
            .and_then(|p| p.checked_add(16))
            .context("invalid orbit offset")?;
        let degrees = i32::from_le_bytes(
            layout
                .get(at..at + 4)
                .context("truncated map orbit")?
                .try_into()?,
        );
        env.latitude = (degrees as f32).to_radians();
        env.lvb = Some(path.to_owned());
        Ok(env)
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
        let table = AmbientTable::parse(amb)?;
        ensure!(
            matches!(&table, AmbientTable::Skylight(_)),
            "ENVB sky sets require the global skylight AMB"
        );
        let sky = table.phases(section.parameter.try_into()?)?;
        let mut cloud = None;
        let mut stars = None;
        let mut lighting = None;
        let mut fog = None;
        let mut tone = None;
        let mut color_filter = None;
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
                2 => {
                    cloud = Some(Keys::read(
                        track,
                        |t, i| {
                            let v = t.cloud(i)?;
                            Ok((v.seconds, v))
                        },
                        cycle,
                    )?)
                }
                12 => {
                    stars = Some(Keys::read(
                        track,
                        |t, i| {
                            let v = t.starfield(i)?;
                            Ok((v.seconds, v))
                        },
                        cycle,
                    )?)
                }
                9 => {
                    tone = Some(Keys::read(
                        track,
                        |t, i| {
                            let v = t.tone_mapping(i)?;
                            Ok((v.seconds, v))
                        },
                        cycle,
                    )?)
                }
                10 => {
                    color_filter = Some(Keys::read(
                        track,
                        |t, i| color_filter::parse_track10_key(envb, t, i),
                        cycle,
                    )?)
                }
                13 => {
                    fog = Some(Keys::read(
                        track,
                        |t, i| {
                            let v = t.height_fog(i)?;
                            // height_fog checked the complete 88-byte V700 record.
                            let at = t.key_offset(i)? + 8;
                            let distance = Vec3::from_array(std::array::from_fn(|j| {
                                let offset = at + 4 * j;
                                f32::from_le_bytes(envb[offset..offset + 4].try_into().unwrap())
                            }));
                            anyhow::ensure!(distance.is_finite(), "invalid distance fog");
                            Ok((v.seconds, (v, distance)))
                        },
                        cycle,
                    )?)
                }
                _ => {}
            }
        }
        Ok(Self {
            lvb: None,
            cycle,
            latitude: 30_f32.to_radians(),
            cloud,
            stars,
            lighting: lighting.context("section has no global lighting track")?,
            fog,
            tone,
            color_filter,
            sky,
        })
    }

    /// Blend the two selected weather sections at the same ET instant.
    pub fn transition(&self, next: &Self, seconds: f32, weight: f32) -> Result<WeatherLighting> {
        ensure!(
            (0.0..=1.0).contains(&weight),
            "weather weight outside [0,1]"
        );
        let mut a = self.sample(seconds)?;
        if weight == 0. {
            return Ok(a);
        }
        let b = next.sample(seconds)?;
        if weight == 1. {
            return Ok(b);
        }
        let w = weight;
        a.sun_direction = a.sun_direction.slerp(b.sun_direction, w).normalize();
        a.moon_direction = -a.sun_direction;
        a.solar_altitude_radians = a.sun_direction.y.clamp(-1., 1.).asin();
        a.lunar_altitude_radians = -a.solar_altitude_radians;
        a.is_day = a.sun_direction.y >= 0.;
        a.direction = if a.is_day {
            a.sun_direction
        } else {
            a.moon_direction
        };
        a.key = a.key.lerp(b.key, w);
        a.full_key = a.key;
        a.sh = std::array::from_fn(|i| a.sh[i].lerp(b.sh[i], w));
        a.ambient_fill = a.ambient_fill.lerp(b.ambient_fill, w);
        a.ambient_scale = mix(a.ambient_scale, b.ambient_scale, w);
        a.grade_gain = a.grade_gain.lerp(b.grade_gain, w);
        a.grade_saturation = mix(a.grade_saturation, b.grade_saturation, w);
        a.grade_gamma = mix(a.grade_gamma, b.grade_gamma, w);
        a.tone_map = if a.tone_map.is_some() || b.tone_map.is_some() {
            WeatherToneMap::blend(a.tone_map, b.tone_map, w)
        } else {
            None
        };
        a.color_filter = WeatherColorFilter::blend(a.color_filter, b.color_filter, w);
        if w >= 0.5 {
            a.cloud_ids = b.cloud_ids;
            a.cloud_mix = b.cloud_mix;
        }
        a.cloud_cover = mix(a.cloud_cover, b.cloud_cover, w);
        a.star_brightness = mix(a.star_brightness, b.star_brightness, w);
        a.height_fog = WeatherFog::blend(a.height_fog, b.height_fog, w);
        Ok(a)
    }

    /// Sample a game-day time in seconds. Negative and multi-day values wrap.
    pub fn sample(&self, seconds: f32) -> Result<WeatherLighting> {
        ensure!(seconds.is_finite(), "nonfinite environment time");
        let phase = f64::from(seconds).rem_euclid(self.cycle.into()) / f64::from(self.cycle);
        let (a, b, w) = self.lighting.span(self.cycle, seconds);
        let sun = radiance(a.sunlight).lerp(radiance(b.sunlight), w);
        let moon = radiance(a.moonlight).lerp(radiance(b.moonlight), w);
        let hour_angle = ((phase - 0.5) * std::f64::consts::TAU) as f32;
        let (sin, cos) = hour_angle.sin_cos();
        let solar = Vec3::new(-sin, self.latitude.cos() * cos, self.latitude.sin() * cos);
        let (direction, key) = if solar.y >= 0. {
            (solar, sun)
        } else {
            (-solar, moon)
        };
        let coeff = self
            .sky
            .sample((phase * 86400.) as f32)
            .context("invalid AMB phase")?;
        let sh = std::array::from_fn(|i| Vec3::from_array(std::array::from_fn(|c| coeff[c][i])));
        let mut cloud_ids = [0; 2];
        let mut cloud_mix = 0.;
        let cloud_cover = self.cloud.as_ref().map_or(0., |keys| {
            let (a, b, w) = keys.span(self.cycle, seconds);
            let key = if w < 0.5 { a } else { b };
            cloud_ids = [key.primary, key.secondary];
            let primary = if key.primary == 0 {
                0.
            } else {
                key.primary_intensity.max(0.)
            };
            let secondary = if key.secondary == 0 {
                0.
            } else {
                key.secondary_intensity.max(0.)
            };
            cloud_mix = secondary / (primary + secondary).max(0.00001);
            let coverage = |c: envb::Cloud| {
                let primary = if c.primary != 0 {
                    c.primary_intensity
                } else {
                    0.
                };
                let secondary = if c.secondary != 0 {
                    c.secondary_intensity
                } else {
                    0.
                };
                (0.45 * (primary + secondary)).clamp(0., 1.)
            };
            mix(coverage(a), coverage(b), w)
        });
        let star_brightness = self.stars.as_ref().map_or(0., |keys| {
            let (a, b, w) = keys.span(self.cycle, seconds);
            let weight = |s: envb::Starfield| s.layer_intensity.into_iter().sum::<f32>() / 3.;
            mix(weight(a), weight(b), w).max(0.) * (-solar.y * 6.).clamp(0., 1.)
        });
        let mut sample = WeatherLighting {
            sky_phase: phase as f32,
            cloud_ids,
            cloud_mix,
            moon_phase: 0.,
            star_brightness,
            cloud_cover,
            sun_direction: solar,
            moon_direction: -solar,
            solar_altitude_radians: solar.y.clamp(-1., 1.).asin(),
            lunar_altitude_radians: (-solar.y).clamp(-1., 1.).asin(),
            is_day: solar.y >= 0.,
            direction,
            key,
            full_key: key,
            sh,
            ambient_scale: mix(a.ambient_scale, b.ambient_scale, w).max(0.),
            ambient_fill: (radiance(a.extra_ambient) * a.extra_ambient_weight)
                .lerp(radiance(b.extra_ambient) * b.extra_ambient_weight, w),
            // Track 9 exposes raw scalars, not a display transform. Use its
            // authored middle grey and tone scale to shape this preview LUT.
            grade_gamma: self.tone.as_ref().map_or(1., |keys| {
                let (a, b, w) = keys.span(self.cycle, seconds);
                let gamma = |t: envb::ToneMapping| {
                    (t.adapted_luminance_wxy[0].max(0.01) / 0.18).powf(-0.25)
                        * t.tone_map_yx[0].clamp(0.5, 2.)
                };
                mix(gamma(a), gamma(b), w).clamp(0.5, 2.)
            }),
            grade_saturation: mix(a.ambient_saturation, b.ambient_saturation, w).clamp(0., 2.),
            grade_gain: if key.max_element() > 0.001 {
                Vec3::ONE.lerp(key / key.max_element(), 0.4)
            } else {
                Vec3::ONE
            },
            tone_map: self.tone.as_ref().map(|keys| {
                let (a, b, w) = keys.span(self.cycle, seconds);
                WeatherToneMap::from_track9_keys(a, b, w)
            }),
            color_filter: self.color_filter.as_ref().map(|keys| {
                let (a, b, w) = keys.span(self.cycle, seconds);
                WeatherColorFilter::interpolate(a, b, w)
            }),
            height_fog: None,
        };
        if let Some(fog) = &self.fog {
            let (a, b, w) = fog.span(self.cycle, seconds);
            if a.0.update_height_fog {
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
        let white = ColorIntensity {
            rgba: [255; 4],
            intensity: 1.,
        };
        let a = HeightFog {
            seconds: 0.,
            color: white,
            distance_start: 0.,
            distance_slope_per_km: 0.,
            second_distance_start: 0.,
            density: 0.5,
            height: -10.,
            height_falloff: 1.,
            start_distance: 12.,
            second_density: 0.8,
            second_height_delta: 10.,
            second_height_falloff: 5.,
            directional_color: white,
            directional_intensity: 2.,
            directional_start_distance: 20.,
            directional_exponent: 1.,
            update_height_fog: true,
        };
        let b = HeightFog {
            second_density: 0.,
            second_height_delta: -10.,
            second_height_falloff: 1.,
            directional_intensity: 0.,
            directional_start_distance: 40.,
            directional_exponent: 9.,
            ..a
        };
        let mid = WeatherFog::interpolate((a, Vec3::ZERO), (b, Vec3::ONE), 0.5);
        assert_eq!(mid.second_density_percent, 0.4);
        assert_eq!(
            (mid.second_height_delta, mid.second_height_falloff),
            (0., 3.)
        );
        assert_eq!(
            (mid.directional_start_distance, mid.directional_exponent),
            (30., 5.)
        );
        assert_eq!(mid.directional_color, Vec3::ONE);
    }

    #[test]
    fn weather_transition_fades_absent_fog_without_moving_the_layer() {
        let fog = WeatherFog {
            distance: Vec3::ZERO,
            distance_opacity: 1.,
            color: Vec3::ONE,
            density: 2.,
            height: 12.,
            height_falloff: 3.,
            start_distance: 15.,
            second_density_percent: 0.5,
            second_height_delta: -4.,
            second_height_falloff: 0.2,
            directional_color: Vec3::X,
            directional_start_distance: 30.,
            directional_exponent: 2.,
        };
        let entering = WeatherFog::blend(None, Some(fog), 0.25).unwrap();
        assert_eq!(entering.density, 0.5);
        assert_eq!(entering.height, fog.height);
        assert_eq!(entering.directional_color, fog.directional_color);
        assert_eq!(Some(entering), WeatherFog::blend(Some(fog), None, 0.75));
        assert_eq!(WeatherFog::blend(None, None, 0.5), None);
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
            lvb: None,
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
            sky: AmbientPhases {
                times: vec![0., 43200.],
                values: vec![[[0.; 9]; 3], [[1.; 9]; 3]],
            },
            latitude: 30_f32.to_radians(),
            cloud: None,
            stars: None,
            fog: None,
            tone: None,
            color_filter: None,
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
        let env = std::sync::Arc::new(env);
        let mut scene = crate::scene::Scene::new();
        scene.play_weather(env.clone(), 0.).unwrap();
        assert_eq!(scene.weather(), Some(midnight));
        scene
            .step_ticks(&crate::assets::Assets::default(), 60)
            .unwrap();
        assert_eq!(
            scene.weather(),
            Some(env.sample((86400. / 4200.) as f32).unwrap())
        );
        scene.reset();
        assert_eq!(scene.weather(), Some(midnight));
    }
}
