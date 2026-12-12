//! Secondary motion in world space. Skin corrections are kept separate from
//! the animation pose so the next sample cannot integrate its own output.
use super::actor::partial::PartialRig;
use crate::assets::{
    AsyncResource, ModelSkeleton,
    formats::phyb::{Chain, Phyb, Shape},
};
use anyhow::{Context, Result};
use glam::{Mat3, Mat4, Quat, Vec3};

#[derive(Default, Clone, Debug)]
pub(super) struct Physics {
    pub wind: Option<Vec3>,
    tick: Option<u64>,
    chains: Vec<Strand>,
    bodies: Vec<Body>,
    history: Vec<Geometry>,
    links: Vec<Link>,
    pub capsules: Vec<super::runtime::ActorCapsule>,
    pub corrections: Vec<Mat4>,
    pub contacts: usize,
}
#[derive(Clone, Debug)]
struct Body {
    name: String,
    start: (usize, Vec3),
    shape: Binding,
    radius: f32,
}
#[derive(Clone, Debug)]
enum Binding {
    Capsule(usize, Vec3),
    Sphere,
    Plane(Vec3),
    Ellipsoid([Vec3; 3]),
}
#[derive(Clone, Copy, Debug)]
enum Geometry {
    Round(Capsule),
    Plane(Vec3, Vec3),
    Ellipsoid(Vec3, Mat3, Mat3),
    Disabled,
}
impl Body {
    fn sample(&self, bones: &[Mat4], scale: f32) -> Geometry {
        let (i, offset) = self.start;
        let bone = bones[i];
        let center = bone.transform_point3(offset);
        let r = self.radius * scale;
        match self.shape {
            Binding::Capsule(j, q) => Geometry::Round(Capsule {
                a: center,
                b: bones[j].transform_point3(q),
                r,
            }),
            Binding::Sphere => Geometry::Round(Capsule {
                a: center,
                b: center,
                r,
            }),
            Binding::Plane(n) => {
                let normal = bone.inverse().transpose().transform_vector3(n);
                normal
                    .try_normalize()
                    .map_or(Geometry::Disabled, |n| Geometry::Plane(center + n * r, n))
            }
            Binding::Ellipsoid([x, y, z]) => {
                let axes = Mat3::from_mat4(bone) * Mat3::from_cols(x, y, z) * self.radius;
                let inverse = axes.inverse();
                if inverse.is_finite() {
                    Geometry::Ellipsoid(center, axes, inverse)
                } else {
                    Geometry::Disabled
                }
            }
        }
    }
}
impl Geometry {
    fn project(self, old: Self, start: Vec3, p: &mut Vec3, r: f32, continuous: bool) -> bool {
        let (surface, n) = match self {
            Self::Disabled => return false,
            Self::Round(c) => {
                let swept =
                    matches!(old, Self::Round(prev) if c.sweep(prev, start, p, r, continuous));
                return c.project(p, r) || swept;
            }
            Self::Plane(center, n) => (center, n),
            Self::Ellipsoid(center, axes, inv) => {
                // A separating tangent plane also handles finite node radii.
                let dir = (inv * (*p - center)).try_normalize().unwrap_or(Vec3::X);
                (center + axes * dir, (inv.transpose() * dir).normalize())
            }
        };
        let depth = r - (*p - surface).dot(n);
        if depth <= 0. {
            return false;
        }
        *p += n * depth;
        true
    }
    fn halfway(self, old: Self) -> Self {
        match (old, self) {
            (Self::Round(a), Self::Round(b)) => Self::Round(a.lerp(b, 0.5)),
            _ => self,
        }
    }
}
#[derive(Clone, Debug)]
struct Link {
    ends: [(usize, usize); 2],
    stretch: f32,
    compress: f32,
}
impl Link {
    fn project(&self, strands: &mut [Strand], targets: &[Vec<Vec3>]) {
        let [(a, i), (b, j)] = self.ends;
        let delta = strands[b].points[j] - strands[a].points[i];
        let rest = targets[a][i].distance(targets[b][j]);
        let error = delta.length() - rest;
        let k = if error > 0. {
            self.stretch
        } else {
            self.compress
        };
        let weights = (i != 0) as u8 + (j != 0) as u8;
        if weights == 0 {
            return;
        }
        let correction = delta.normalize_or_zero() * (error * k.clamp(0., 1.) / weights as f32);
        if i != 0 {
            strands[a].points[i] += correction
        }
        if j != 0 {
            strands[b].points[j] -= correction
        }
    }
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
    fn lerp(self, end: Self, t: f32) -> Self {
        Self {
            a: self.a.lerp(end.a, t),
            b: self.b.lerp(end.b, t),
            r: self.r + (end.r - self.r) * t,
        }
    }
    fn offset(self, p: Vec3) -> Vec3 {
        let axis = self.b - self.a;
        let u = ((p - self.a).dot(axis) / axis.length_squared().max(1e-12)).clamp(0., 1.);
        p - (self.a + axis * u)
    }
    // Conservative advancement in the node frame. The faster endpoint bounds
    // relative speed everywhere on the linearly deforming segment.
    fn sweep(self, old: Self, start: Vec3, p: &mut Vec3, r: f32, continuous: bool) -> bool {
        let motion = *p - start;
        let speed = (motion - (self.a - old.a))
            .length()
            .max((motion - (self.b - old.b)).length())
            + (self.r - old.r).abs();
        if speed <= 1e-7 || (!continuous && speed < r + self.r.min(old.r)) {
            return false;
        }
        let mut t = 0.;
        for _ in 0..32 {
            let capsule = old.lerp(self, t);
            let delta = capsule.offset(start.lerp(*p, t));
            let gap = delta.length() - capsule.r - r;
            if gap <= 1e-6 {
                if t == 0. && gap < -1e-5 {
                    return false;
                }
                let Some(n) = delta.try_normalize() else {
                    return false;
                };
                // Carry the contact plane to the end of the substep; keep sliding.
                let depth = self.a.dot(n).max(self.b.dot(n)) + self.r + r - p.dot(n);
                if depth <= 0. {
                    return false;
                }
                *p += depth * n;
                return true;
            }
            t += gap / speed;
            if t > 1. {
                return false;
            }
        }
        false
    }
    fn project(self, p: &mut Vec3, r: f32) -> bool {
        let axis = self.b - self.a;
        let d = self.offset(*p);
        let center = *p - d;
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
                let shape = match c.shape {
                    Shape::Capsule {
                        end_bone,
                        end_offset,
                    } => {
                        let Some(b) = joint(&end_bone) else { continue };
                        Binding::Capsule(b, end_offset)
                    }
                    Shape::Sphere => Binding::Sphere,
                    Shape::Plane { normal } => Binding::Plane(normal),
                    Shape::Ellipsoid { axes } => Binding::Ellipsoid(axes),
                    _ => continue,
                };
                physics.bodies.push(Body {
                    name: c.name,
                    start: (a, c.offset),
                    shape,
                    radius: c.radius,
                });
            }
            for sim in file.simulators {
                if sim.flags & 1 == 0 {
                    continue;
                }
                let mut indices = vec![None; sim.chains.len()];
                for (index, chain) in sim.chains.into_iter().enumerate() {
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
                    indices[index] = Some(physics.chains.len());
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
                for spring in sim.springs {
                    let [Some(a), Some(b)] = spring.chains.map(|i| indices[i as usize]) else {
                        continue;
                    };
                    let [i, j] = spring.nodes;
                    physics.links.push(Link {
                        ends: [(a, i as usize), (b, j as usize)],
                        stretch: spring.stretch,
                        compress: spring.compress,
                    });
                }
            }
        }
        Ok(physics)
    }
    /// Named joints only. Terminal particles have no skin correction.
    pub fn nodes(&self) -> impl Iterator<Item = (&str, Vec3, f32, f32)> {
        self.chains.iter().flat_map(move |strand| {
            strand
                .joints
                .iter()
                .enumerate()
                .filter_map(move |(i, &joint)| {
                    let correction = self.corrections.get(joint)?;
                    let node = &strand.chain.nodes[i];
                    let angle = correction
                        .to_scale_rotation_translation()
                        .1
                        .angle_between(Quat::IDENTITY);
                    Some((node.bone.as_str(), strand.points[i], node.radius, angle))
                })
        })
    }

    pub fn needs_step(&self, tick: u64) -> bool {
        self.wind.is_some()
            && self.tick != Some(tick)
            && (!self.chains.is_empty() || !self.bodies.is_empty())
    }

    pub fn reset(&mut self) {
        self.tick = None;
        self.corrections.clear();
        self.contacts = 0;
        self.history.clear();
        self.capsules.clear();
    }
    pub fn step(&mut self, tick: u64, world: Mat4, mut bones: Vec<Mat4>) -> bool {
        let Some(wind) = self.wind else { return false };
        if self.tick == Some(tick) {
            return false;
        }
        let reset = self.tick.is_none_or(|t| tick.checked_sub(t) != Some(1));
        let old = std::mem::take(&mut self.history);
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
        self.history = self
            .bodies
            .iter()
            .map(|b| b.sample(&bones, scale))
            .collect();
        self.corrections.resize(bones.len(), Mat4::IDENTITY);
        let targets: Vec<_> = self
            .chains
            .iter()
            .map(|strand| {
                let mut target: Vec<_> = strand
                    .joints
                    .iter()
                    .map(|&j| bones[j].w_axis.truncate())
                    .collect();
                target.push(point((*strand.joints.last().unwrap(), strand.chain.tip)));
                target
            })
            .collect();
        // A discontinuity invalidates both spring endpoints and sweep history.
        if reset
            || self
                .chains
                .iter()
                .zip(&targets)
                .any(|(s, t)| s.points[0].distance(t[0]) > 0.75 * scale)
        {
            for (s, t) in self.chains.iter_mut().zip(&targets) {
                s.seed(t)
            }
        } else {
            let mid: Vec<_> = self
                .history
                .iter()
                .zip(&old)
                .map(|(&new, &old)| new.halfway(old))
                .collect();
            for (before, after, alpha) in [(&old, &mid, 0.5), (&mid, &self.history, 1.)] {
                for (s, t) in self.chains.iter_mut().zip(&targets) {
                    s.integrate(t, wind, scale, alpha)
                }
                for _ in 0..6 {
                    for link in &self.links {
                        link.project(&mut self.chains, &targets)
                    }
                    for (s, t) in self.chains.iter_mut().zip(&targets) {
                        self.contacts += s.constrain(t, before, after, scale)
                    }
                }
            }
        }
        for (strand, target) in self.chains.iter_mut().zip(targets) {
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
        for (body, g) in self.bodies.iter().zip(&self.history) {
            if let (Binding::Capsule(j, _), Geometry::Round(c)) = (&body.shape, g) {
                let corrected =
                    |i: usize, p: Vec3| (world * self.corrections[i] * inverse).transform_point3(p);
                self.capsules.push(super::runtime::ActorCapsule {
                    start: corrected(body.start.0, c.a),
                    end: corrected(*j, c.b),
                    radius: c.r,
                });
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
    fn integrate(&mut self, target: &[Vec3], wind: Vec3, scale: f32, alpha: f32) {
        let dt = 1. / 120.;
        self.points[0] = self.points[0].lerp(target[0], alpha);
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
    }
    fn constrain(
        &mut self,
        target: &[Vec3],
        old: &[Geometry],
        bodies: &[Geometry],
        scale: f32,
    ) -> usize {
        let mut contacts = 0;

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
                if node.mask & mask != 0
                    && bodies[id].project(
                        old[id],
                        self.previous[i],
                        p,
                        node.radius * scale,
                        node.continuous & mask != 0,
                    )
                {
                    contacts += 1;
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
                shape: Binding::Capsule(0, center + Vec3::Z * extent),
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
    #[test]
    fn plane_and_ellipsoid_follow_rotated_joint() {
        let bone = Mat4::from_rotation_translation(
            Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            Vec3::Y,
        );
        let body = Body {
            name: String::new(),
            start: (0, Vec3::X),
            radius: 0.1,
            shape: Binding::Plane(2. * Vec3::X),
        };
        for (shape, distance) in [
            (Binding::Plane(2. * Vec3::X), 0.1),
            (Binding::Ellipsoid([2. * Vec3::X, Vec3::Y, Vec3::Z]), 0.2),
        ] {
            let g = Body {
                shape,
                ..body.clone()
            }
            .sample(&[bone], 1.);
            let mut p = bone.transform_point3(Vec3::X);
            assert!(g.project(g, p, &mut p, 0.03, false));
            assert!(p.distance(Vec3::Y * (2. + distance + 0.03)) < 1e-5);
            let mut outside = p + Vec3::Y;
            assert!(!g.project(g, outside, &mut outside, 0.03, false));
        }
    }
    #[test]
    fn swept_capsule_blocks_node_and_moving_arm() {
        let arm = |x| Capsule {
            a: Vec3::new(x, -1., 0.),
            b: Vec3::new(x, 1., 0.),
            r: 0.05,
        };
        let mut p = Vec3::X;
        assert!(arm(0.).sweep(arm(0.), -Vec3::X, &mut p, 0.01, false));
        assert!((p.x + 0.06).abs() < 1e-5);
        let mut p = Vec3::ZERO;
        assert!(arm(1.).sweep(arm(-1.), Vec3::ZERO, &mut p, 0.01, true));
        assert!((p.x - 1.06).abs() < 1e-5);
        let mut p = Vec3::X + Vec3::Z;
        assert!(!arm(0.).sweep(arm(0.), Vec3::Z - Vec3::X, &mut p, 0.01, true));
    }
    #[test]
    fn inter_chain_spring_respects_fixed_roots_and_asymmetry() {
        let mut physics = fixture();
        physics.chains.push(physics.chains[0].clone());
        let targets = [vec![Vec3::ZERO, Vec3::Y], vec![Vec3::X, Vec3::X + Vec3::Y]];
        for (s, t) in physics.chains.iter_mut().zip(&targets) {
            s.seed(t)
        }
        let mut link = Link {
            ends: [(0, 1), (1, 1)],
            stretch: 1.,
            compress: 0.5,
        };
        physics.chains[1].points[1] += Vec3::X;
        link.project(&mut physics.chains, &targets);
        assert_eq!(physics.chains[0].points[1], Vec3::Y + 0.5 * Vec3::X);
        assert_eq!(physics.chains[1].points[1], Vec3::Y + 1.5 * Vec3::X);
        link.ends[0] = (0, 0);
        physics.chains[1].points[1] = Vec3::X;
        link.project(&mut physics.chains, &targets);
        assert_eq!(physics.chains[0].points[0], Vec3::ZERO);
        assert!((physics.chains[1].points[1].x - (1. + 2f32.sqrt()) * 0.5).abs() < 1e-6);
    }
    #[test]
    fn coupled_verlet_reduces_separation_and_preserves_lengths() {
        let mut coupled = fixture();
        let mut second = coupled.chains[0].clone();
        second.joints = vec![2, 3];
        second.gravity = Vec3::Y * 9.8;
        coupled.chains.push(second);
        let mut free = coupled.clone();
        coupled.links.push(Link {
            ends: [(0, 2), (1, 2)],
            stretch: 0.4,
            compress: 0.1,
        });
        let mut pose = bones();
        pose.extend(
            bones()
                .into_iter()
                .map(|m| Mat4::from_translation(0.2 * Vec3::Y) * m),
        );
        for t in 0..120 {
            for model in [&mut free, &mut coupled] {
                model.step(t, Mat4::IDENTITY, pose.clone());
                for s in &model.chains {
                    for pair in s.points.windows(2) {
                        assert!((pair[0].distance(pair[1]) - 0.2).abs() < 1e-5);
                    }
                }
            }
        }
        let separation = |m: &Physics| m.chains[0].points[2].distance(m.chains[1].points[2]);
        assert!((separation(&coupled) - 0.2).abs() < 0.1 * (separation(&free) - 0.2).abs());
    }
}
