//! World-space sampling of timed local AMB records and local ENVB sections.
use super::*;
use crate::assets::formats::lvb::{Layout, Shape};
use glam::Mat4;
use std::{collections::HashMap, sync::Arc};

/// Authored instance and path references for a resolved EnvSet.
pub struct ProbeBinding {
    pub instance: u32,
    pub location: u32,
    pub envb: String,
    pub amb: String,
    pub slot: u16,
}

pub struct LocalProbe {
    binding: Option<ProbeBinding>,
    world: Mat4,
    inverse: Mat4,
    shape: Shape,
    half_size: Vec3,
    fade: f32,
    source: ProbeSource,
}

enum ProbeSource {
    Ambient(Arc<AmbientPhases>),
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
            binding: None,
            world: Mat4::from_translation(center),
            inverse: Mat4::from_translation(-center),
            shape: Shape::Box,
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
            ProbeSource::Ambient(Arc::new(table.phases(slot)?)),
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

    /// Convert normalized volume coordinates (axis intercepts ±1) to world space.
    pub fn point(&self, local: Vec3) -> Vec3 {
        self.world.transform_point3(local * self.half_size)
    }
    pub fn binding(&self) -> Option<&ProbeBinding> {
        self.binding.as_ref()
    }
    pub fn shape(&self) -> Shape {
        self.shape
    }
    pub fn weight(&self, position: Vec3) -> f32 {
        volume_weight(
            self.inverse,
            self.shape,
            self.half_size,
            self.fade,
            position,
        )
    }
}

pub(super) fn volume_weight(
    inverse: Mat4,
    shape: Shape,
    half_size: Vec3,
    fade: f32,
    position: Vec3,
) -> f32 {
    let p = inverse.transform_point3(position).abs();
    let distance = match shape {
        Shape::Box => (half_size - p).min_element(),
        Shape::Ellipsoid => 1. - p.length(),
        Shape::Cylinder => 1. - p.x.hypot(p.z).max(p.y),
    };
    let t = (distance / fade).clamp(0., 1.);
    t * t * (3. - 2. * t)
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

pub(super) async fn layouts(
    source: &impl AsyncResource,
    lvb: &str,
    data: &[u8],
) -> Result<Vec<(Mat4, Arc<Layout>)>> {
    let mut cache = HashMap::from([(lvb.to_owned(), Arc::new(Layout::parse(data)?))]);
    let mut stack = vec![(lvb.to_owned(), Mat4::IDENTITY, 0)];
    let mut layouts = Vec::new();
    let mut budget = 200_000usize;
    while let Some((path, parent, depth)) = stack.pop() {
        ensure!(depth < 32, "cyclic or deep scene graph");
        if !cache.contains_key(&path) {
            let Some(bytes) = source.read_optional(&path).await? else {
                continue;
            };
            cache.insert(
                path.clone(),
                Arc::new(Layout::parse(&bytes).with_context(|| format!("layout {path}"))?),
            );
        }
        let layout = &cache[&path];
        budget = budget
            .checked_sub(layout.children.len() + layout.volumes.len() + layout.reflections.len())
            .context("probe traversal budget")?;
        stack.extend(
            layout
                .children
                .iter()
                .map(|(p, t)| (p.clone(), parent * *t, depth + 1)),
        );
        layouts.push((parent, layout.clone()));
    }
    Ok(layouts)
}

impl RegionWeather {
    /// Resolve a TerritoryType forecast or a manually selected map LVB and weather owner.
    pub async fn local_probes(
        &self,
        source: &impl AsyncResource,
        event_owner: Option<u32>,
    ) -> Result<Vec<LocalProbe>> {
        crate::paths::validate_game_path(&self.lvb)?;
        let data = source.read(&self.lvb).await?;
        let global = lvb::environment_refs(&data)?
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .find(|r| r.index == 0)
            .context("missing global environment")?;
        crate::paths::validate_game_path(global.envb)?;
        let bytes = source.read(global.envb).await?;
        let owner = event_owner.unwrap_or(self.weather_id);
        // AMB slots correspond to ordinal positions in the global weather list.
        let mut slot = None;
        for (i, s) in Envb::parse(&bytes)?.sections(0)?.enumerate() {
            if s?.owner_id == owner {
                ensure!(slot.replace(u16::try_from(i)?).is_none(), "ambiguous owner");
            }
        }
        let slot = slot.context("missing global weather owner")?;
        let mut probes = Vec::new();
        let mut phases = HashMap::new();
        for (parent, layout) in layouts(source, &self.lvb, &data).await? {
            for v in &layout.volumes {
                let Some(amb) = layout.locations.get(&v.location) else {
                    continue;
                };
                if !phases.contains_key(amb) {
                    let Some(bytes) = source.read_optional(amb).await? else {
                        continue;
                    };
                    let table = AmbientTable::parse(&bytes)?;
                    ensure!(
                        matches!(table, AmbientTable::Probe { .. }),
                        "expected probe AMB"
                    );
                    phases.insert(
                        amb.clone(),
                        Arc::new(
                            table
                                .phases(slot)
                                .with_context(|| format!("{amb} slot {slot}"))?,
                        ),
                    );
                }
                let world = parent * v.transform;
                if world.determinant() == 0. {
                    continue;
                }
                let inverse = world.inverse();
                ensure!(inverse.is_finite(), "invalid probe transform");
                let shortest = world
                    .x_axis
                    .length()
                    .min(world.y_axis.length())
                    .min(world.z_axis.length());
                // Preview range in centimeters, limited to the shortest semiaxis.
                let fade = (v.range * 0.01 / shortest).clamp(0.01, 1.);
                probes.push(LocalProbe {
                    binding: Some(ProbeBinding {
                        instance: v.id,
                        location: v.location,
                        envb: v.envb.clone(),
                        amb: amb.clone(),
                        slot,
                    }),
                    world,
                    inverse,
                    shape: v.shape,
                    half_size: Vec3::ONE,
                    fade,
                    source: ProbeSource::Ambient(phases[amb].clone()),
                });
            }
        }
        Ok(probes)
    }
}

#[test]
fn rotated_probe_shape_distances() -> Result<()> {
    let mut p = LocalProbe::new(
        Vec3::ZERO,
        Vec3::ONE,
        0.5,
        ProbeSource::Ambient(Default::default()),
    )?;
    p.world = Mat4::from_rotation_y(1.) * Mat4::from_scale(Vec3::new(2., 3., 4.));
    p.inverse = p.world.inverse();
    for shape in [Shape::Box, Shape::Cylinder, Shape::Ellipsoid] {
        p.shape = shape;
        assert!((p.weight(p.point(Vec3::X * 0.75)) - 0.5).abs() < 1e-5);
        assert_eq!(p.weight(p.point(Vec3::X * 1.1)), 0.);
    }
    assert_eq!(p.weight(p.point(Vec3::new(0.8, 0.8, 0.))), 0.);
    p.shape = Shape::Cylinder;
    assert!(p.weight(p.point(Vec3::new(0.8, 0.8, 0.))) > 0.);
    Ok(())
}
