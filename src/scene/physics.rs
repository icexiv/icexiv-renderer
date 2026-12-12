//! Secondary motion in world space. Skin corrections are kept separate from
//! the animation pose so the next sample cannot integrate its own output.
use super::actor::partial::PartialRig;
use crate::assets::{
    AsyncResource, ModelSkeleton,
    formats::phyb::{Chain, Phyb, Shape},
};
use anyhow::{Context, Result};
use glam::{Mat4, Quat, Vec3};

#[derive(Default, Clone, Debug)]
pub(super) struct Physics {
    pub wind: Option<Vec3>,
    tick: Option<u64>,
    chains: Vec<Strand>,
    bodies: Vec<Body>,
    pub corrections: Vec<Mat4>,
    pub contacts: usize,
}
#[derive(Clone, Debug)]
struct Body {
    name: String,
    start: (usize, Vec3),
    end: (usize, Vec3),
    radius: f32,
}
#[derive(Clone, Debug)]
struct Strand {
    joints: Vec<usize>,
    chain: Chain,
    gravity: Vec3,
    wind: Vec3,
    filters: Vec<(u32, usize)>,
    points: Vec<Vec3>,
    previous: Vec<Vec3>,
}
#[derive(Clone, Copy, Debug)]
struct Capsule {
    a: Vec3,
    b: Vec3,
    r: f32,
}
impl Capsule {
    fn project(self, p: &mut Vec3, r: f32) -> bool {
        let axis = self.b - self.a;
        let t = ((*p - self.a).dot(axis) / axis.length_squared().max(1e-12)).clamp(0., 1.);
        let center = self.a + axis * t;
        let d = *p - center;
        if d.length_squared() >= (r + self.r).powi(2) {
            return false;
        }
        let normal = d.try_normalize().unwrap_or_else(|| {
            axis.try_normalize()
                .map_or(Vec3::X, |v| v.any_orthonormal_vector())
        });
        *p = center + normal * (r + self.r);
        true
    }
}
impl Physics {
    pub async fn load<R: AsyncResource>(
        source: &R,
        path: String,
        base: &ModelSkeleton,
        partials: &[PartialRig],
    ) -> Result<Self> {
        let mut physics = Self::default();
        let mut offset = 0;
        for (path, sk) in std::iter::once((path.as_str(), base))
            .chain(partials.iter().map(|p| (p.path.as_str(), &p.skeleton)))
        {
            let start = offset;
            offset += sk.bone_count();
            let path = path.replace("/skl_", "/phy_").replace(".sklb", ".phyb");
            let Some(bytes) = source.read_optional(&path).await? else {
                continue;
            };
            let file = Phyb::parse(&bytes).with_context(|| path.clone())?;
            let joint = |name: &str| {
                sk.bone_index(name)
                    .map(|i| start + i)
                    .or_else(|| base.bone_index(name))
            };
            for c in file.colliders {
                let Some(a) = joint(&c.bone) else { continue };
                let end = match c.shape {
                    Shape::Capsule {
                        end_bone,
                        end_offset,
                    } => {
                        let Some(b) = joint(&end_bone) else { continue };
                        (b, end_offset)
                    }
                    Shape::Sphere => (a, c.offset),
                    _ => continue,
                };
                physics.bodies.push(Body {
                    name: c.name,
                    start: (a, c.offset),
                    end,
                    radius: c.radius,
                });
            }
            for sim in file.simulators {
                if sim.flags & 1 == 0 {
                    continue;
                }
                for chain in sim.chains {
                    if chain.nodes.len() < 2 || !chain.nodes.last().unwrap().bone.is_empty() {
                        continue;
                    }
                    let Some(joints) = chain.nodes[..chain.nodes.len() - 1]
                        .iter()
                        .map(|p| joint(&p.bone))
                        .collect::<Option<Vec<_>>>()
                    else {
                        continue;
                    };
                    let names = if chain.filters.is_empty() {
                        &sim.filters
                    } else {
                        &chain.filters
                    };
                    let filters = names
                        .iter()
                        .enumerate()
                        .filter(|(_, f)| f.side != 2 && sim.flags & 2 != 0)
                        .filter_map(|(i, f)| {
                            let id = physics.bodies.iter().rposition(|b| b.name == f.name)?;
                            Some((1 << i, id))
                        })
                        .collect();
                    physics.chains.push(Strand {
                        joints,
                        chain,
                        gravity: sim.gravity,
                        wind: sim.wind,
                        filters,
                        points: vec![],
                        previous: vec![],
                    });
                }
            }
        }
        Ok(physics)
    }
    pub fn needs_step(&self, tick: u64) -> bool {
        self.wind.is_some() && self.tick != Some(tick) && !self.chains.is_empty()
    }

    pub fn reset(&mut self) {
        self.tick = None;
        self.corrections.clear();
        self.contacts = 0;
    }
    pub fn step(&mut self, tick: u64, world: Mat4, mut bones: Vec<Mat4>) -> bool {
        let Some(wind) = self.wind else { return false };
        if self.tick == Some(tick) {
            return false;
        }
        let reset = self.tick.is_none_or(|t| tick.checked_sub(t) != Some(1));
        self.reset();
        let inverse = world.inverse();
        if !inverse.is_finite() {
            return true;
        }
        for b in &mut bones {
            *b = world * *b;
            if !b.is_finite() {
                return true;
            }
        }
        let scale = world.x_axis.truncate().length();
        let point = |(i, p): (usize, Vec3)| bones[i].transform_point3(p);
        let bodies: Vec<_> = self
            .bodies
            .iter()
            .map(|b| Capsule {
                a: point(b.start),
                b: point(b.end),
                r: b.radius * scale,
            })
            .collect();
        self.corrections.resize(bones.len(), Mat4::IDENTITY);
        for strand in &mut self.chains {
            let mut target: Vec<_> = strand
                .joints
                .iter()
                .map(|&j| bones[j].w_axis.truncate())
                .collect();
            target.push(point((*strand.joints.last().unwrap(), strand.chain.tip)));
            if reset || strand.points[0].distance(target[0]) > 0.75 * scale {
                strand.seed(&target);
                continue;
            }
            self.contacts += strand.solve(&target, &bodies, wind, scale);
            if strand
                .points
                .iter()
                .zip(&target)
                .any(|(p, q)| !p.is_finite() || p.distance(*q) > 2. * scale)
            {
                strand.seed(&target);
                continue;
            }
            for (i, &joint) in strand.joints.iter().enumerate() {
                let Some(from) = (target[i + 1] - target[i]).try_normalize() else {
                    continue;
                };
                let Some(to) = (strand.points[i + 1] - strand.points[i]).try_normalize() else {
                    continue;
                };
                let rotation = Quat::from_rotation_arc(from, to);
                let correction = inverse
                    * Mat4::from_rotation_translation(
                        rotation,
                        strand.points[i] - rotation * target[i],
                    )
                    * world;
                if correction.is_finite() {
                    self.corrections[joint] = correction
                }
            }
        }
        self.tick = Some(tick);
        true
    }
}
impl Strand {
    fn seed(&mut self, target: &[Vec3]) {
        self.points = target.to_vec();
        self.previous.clone_from(&self.points);
    }
    fn solve(&mut self, target: &[Vec3], bodies: &[Capsule], wind: Vec3, scale: f32) -> usize {
        // Two Verlet substeps per 60 Hz host tick. Equal dynamic masses, fixed root.
        let dt = 1. / 120.;
        let mut contacts = 0;
        let root = self.points[0];
        for sub in 1..=2 {
            self.points[0] = root.lerp(target[0], sub as f32 * 0.5);
            for i in 1..target.len() {
                let p = self.points[i];
                let node = &self.chain.nodes[i];
                let velocity = (p - self.previous[i])
                    .clamp_length_max(self.chain.speed.clamp(0.1, 30.) * dt * scale);
                self.previous[i] = p;
                let force = self.gravity * node.gravity + (wind + self.wind) * node.wind * 100.;
                self.points[i] = p
                    + velocity * (0.98 - self.chain.damping.clamp(0., 1.) * 0.5)
                    + force * (dt * dt * scale)
                    + (target[i] - p) * (0.008 + node.attraction.clamp(0., 1.) * 0.5);
            }
            for _ in 0..6 {
                for i in 1..target.len() {
                    let origin = self.points[i - 1];
                    let rest = target[i] - target[i - 1];
                    let Some(dir) = rest.try_normalize() else {
                        self.points[i] = origin;
                        continue;
                    };
                    let current = (self.points[i] - origin).try_normalize().unwrap_or(dir);
                    let arc = Quat::from_rotation_arc(dir, current);
                    let limit = self.chain.nodes[i - 1].cone.clamp(0., std::f32::consts::PI);
                    let ratio = (limit / arc.to_axis_angle().1.max(1e-6)).min(1.);
                    let p = &mut self.points[i];
                    *p = origin + Quat::IDENTITY.slerp(arc, ratio) * rest;
                    let node = &self.chain.nodes[i];
                    for &(mask, id) in &self.filters {
                        if node.mask & mask != 0 && bodies[id].project(p, node.radius * scale) {
                            contacts += 1;
                        }
                    }
                }
            }
        }
        contacts
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::formats::phyb::Node;
    fn fixture() -> Physics {
        let n = Node {
            radius: 0.02,
            cone: 1.2,
            gravity: 1.,
            wind: 0.01,
            mask: 1,
            ..Default::default()
        };
        let chain = Chain {
            damping: 0.03,
            speed: 4.,
            friction: 0.,
            collision_damping: 0.,
            repulsion: 1.,
            tip: Vec3::X * 0.2,
            kind: 0,
            filters: vec![],
            nodes: vec![n; 3],
        };
        Physics {
            wind: Some(Vec3::Z),
            chains: vec![Strand {
                chain,
                joints: vec![0, 1],
                gravity: Vec3::NEG_Y * 9.8,
                wind: Vec3::ZERO,
                filters: vec![],
                points: vec![],
                previous: vec![],
            }],
            ..Default::default()
        }
    }
    fn bones() -> Vec<Mat4> {
        vec![Mat4::IDENTITY, Mat4::from_translation(Vec3::X * 0.2)]
    }
    #[test]
    fn verlet_converges_and_resets_after_teleport() {
        let mut a = fixture();
        let mut b = a.clone();
        for tick in 0..240 {
            a.step(tick, Mat4::IDENTITY, bones());
            b.step(tick, Mat4::IDENTITY, bones());
            assert_eq!(a.corrections, b.corrections);
            for pair in a.chains[0].points.windows(2) {
                assert!((pair[0].distance(pair[1]) - 0.2).abs() < 1e-5)
            }
        }
        assert!(a.chains[0].points[2].y < 0. && a.chains[0].points[2].z > 0.);
        assert!(!a.step(239, Mat4::IDENTITY, bones()));
        a.step(240, Mat4::from_translation(Vec3::Y * 50.), bones());
        assert_eq!(a.corrections, [Mat4::IDENTITY; 2]);
        a.step(999999, Mat4::IDENTITY, bones());
        assert_eq!(a.corrections, [Mat4::IDENTITY; 2]);
        a.step(1000000, Mat4::NAN, bones());
        assert!(a.corrections.is_empty());
        a.reset();
        a.step(0, Mat4::IDENTITY, bones());
        assert_eq!(a.chains[0].points, a.chains[0].previous);
    }
    #[test]
    fn capsule_and_sphere_push_out_only_masked_nodes() {
        for extent in [0., 0.2] {
            let mut physics = fixture();
            let center = Vec3::new(0.2, 0.03, 0.);
            physics.bodies.push(Body {
                name: "leg".into(),
                start: (0, center - Vec3::Z * extent),
                end: (0, center + Vec3::Z * extent),
                radius: 0.04,
            });
            physics.chains[0].filters.push((1, 0));
            let mut ignored = physics.clone();
            ignored.chains[0].filters[0].0 = 2;
            for tick in 0..2 {
                physics.step(tick, Mat4::IDENTITY, bones());
                ignored.step(tick, Mat4::IDENTITY, bones());
            }
            assert!(physics.contacts > 0 && ignored.contacts == 0);
            assert!(physics.chains[0].points[1].distance(center) >= 0.05999);
            assert!(ignored.chains[0].points[1].distance(center) < 0.06);
        }
    }
}
