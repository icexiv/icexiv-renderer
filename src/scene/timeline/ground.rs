use crate::assets::{
    VfxGroundHit, VfxGroundRaycast,
    formats::pcb::Triangle,
    furniture::collision::{CollisionMesh, transform_faces},
};
use crate::scene::runtime::{ActorCapsule, InstanceId};
use anyhow::{Result, ensure};
use glam::{DVec3, Mat4, Vec3};
use std::sync::{Arc, RwLock};

/// Collision surfaces supplied in world coordinates. Height queries retain
/// sloped faces and select the nearest eligible layer below the ray origin.
#[derive(Clone, Debug, Default)]
pub(super) struct Ground {
    triangles: Vec<Triangle>,
    pub(super) scene: Option<Arc<dyn VfxGroundRaycast>>,
}

impl Ground {
    pub(super) fn new(triangles: Vec<[[f32; 3]; 3]>) -> Result<Self> {
        ensure!(
            triangles.iter().flatten().flatten().all(|x| x.is_finite()),
            "nonfinite ground collision triangle"
        );
        Ok(Self {
            triangles,
            scene: None,
        })
    }
}

/// The scene owns placement and visibility. Action Documents retain this same world across resets.
#[derive(Debug, Default)]
pub(in crate::scene) struct SceneGround {
    surfaces: RwLock<Surfaces>,
    territory: RwLock<Option<crate::scene::territory::Territory>>,
}

#[derive(Debug, Default)]
struct Surfaces {
    placed: Vec<Placed>,
    capsules: Vec<(InstanceId, ActorCapsule)>,
}

#[derive(Debug)]
struct ActionGround {
    world: Arc<SceneGround>,
    owner: InstanceId,
}

impl VfxGroundRaycast for ActionGround {
    fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<VfxGroundHit> {
        self.world.query(start, end, Some(self.owner))
    }
}

#[derive(Debug)]
struct Placed {
    mesh: CollisionMesh,
    matrix: Mat4,
    triangles: Vec<Triangle>,
    bounds: [Vec3; 2],
}

impl SceneGround {
    pub(in crate::scene) fn set_territory(
        &self,
        territory: Option<crate::scene::territory::Territory>,
    ) {
        *self.territory.write().unwrap() = territory;
    }

    #[cfg(test)]
    pub(in crate::scene) fn update<'a>(
        &self,
        sources: impl Iterator<Item = (&'a CollisionMesh, Mat4)>,
    ) {
        self.refresh(sources.map(|mesh| (Some(mesh), None)));
    }

    pub(in crate::scene) fn refresh<'a>(
        &self,
        sources: impl Iterator<
            Item = (
                Option<(&'a CollisionMesh, Mat4)>,
                Option<(InstanceId, &'a [ActorCapsule])>,
            ),
        >,
    ) {
        let mut surfaces = self.surfaces.write().unwrap();
        let Surfaces { placed, capsules } = &mut *surfaces;
        capsules.clear();
        let mut count = 0;
        for (placement, actor) in sources {
            if let Some((id, shapes)) = actor {
                capsules.extend(shapes.iter().map(|&shape| (id, shape)));
            }
            let Some((mesh, matrix)) = placement else {
                continue;
            };
            let index = count;
            count += 1;
            if placed
                .get(index)
                .is_some_and(|p| Arc::ptr_eq(mesh, &p.mesh) && matrix == p.matrix)
            {
                continue;
            }
            let triangles: Vec<_> = transform_faces(mesh, matrix).collect();
            let mut bounds = [Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)];
            for p in triangles.iter().flatten() {
                bounds[0] = bounds[0].min((*p).into());
                bounds[1] = bounds[1].max((*p).into());
            }
            let entry = Placed {
                mesh: mesh.clone(),
                matrix,
                triangles,
                bounds,
            };
            if let Some(p) = placed.get_mut(index) {
                *p = entry;
            } else {
                placed.push(entry);
            }
        }
        placed.truncate(count);
    }
}

impl VfxGroundRaycast for SceneGround {
    fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<VfxGroundHit> {
        self.query(start, end, None)
    }
}

impl SceneGround {
    pub(in crate::scene) fn excluding(
        self: &Arc<Self>,
        owner: InstanceId,
    ) -> Arc<dyn VfxGroundRaycast> {
        Arc::new(ActionGround {
            world: self.clone(),
            owner,
        })
    }

    fn query(
        &self,
        start: [f32; 3],
        end: [f32; 3],
        owner: Option<InstanceId>,
    ) -> Option<VfxGroundHit> {
        let [a, b] = [start, end].map(Vec3::from);
        let min = a.min(b);
        let max = a.max(b);
        let surfaces = self.surfaces.read().unwrap();
        surfaces
            .placed
            .iter()
            .filter(|p| p.bounds[0].cmple(max).all() && min.cmple(p.bounds[1]).all())
            .filter_map(|p| hit_triangles(&p.triangles, start, end, true))
            .chain(
                surfaces
                    .capsules
                    .iter()
                    .filter(|(id, _)| Some(*id) != owner)
                    .filter_map(|(_, capsule)| capsule.sweep(a, b, 0.)),
            )
            .chain(
                self.territory
                    .read()
                    .unwrap()
                    .as_ref()
                    .and_then(|t| t.hit_segment(start, end)),
            )
            .min_by(|a, b| a.fraction.total_cmp(&b.fraction))
    }
}

impl VfxGroundRaycast for Ground {
    fn hit_segment(&self, start: [f32; 3], end: [f32; 3]) -> Option<VfxGroundHit> {
        hit_triangles(&self.triangles, start, end, false)
            .into_iter()
            .chain(
                self.scene
                    .as_ref()
                    .and_then(|scene| scene.hit_segment(start, end)),
            )
            .min_by(|a, b| a.fraction.total_cmp(&b.fraction))
    }
}

pub(in crate::scene) fn hit_triangles(
    triangles: &[Triangle],
    start: [f32; 3],
    end: [f32; 3],
    front_only: bool,
) -> Option<VfxGroundHit> {
    let [start, end] = [start, end].map(|p| DVec3::from(p.map(f64::from)));
    let direction = end - start;
    let mut nearest = None;
    for face in triangles {
        let [a, b, c] = face.map(|p| DVec3::from(p.map(f64::from)));
        let ab = b - a;
        let ac = c - a;
        let p = direction.cross(ac);
        let det = ab.dot(p);
        if det == 0. || (front_only && det < 0.) {
            continue;
        }
        let relative = start - a;
        let u = relative.dot(p) / det;
        let q = relative.cross(ab);
        let v = direction.dot(q) / det;
        if u < 0. || v < 0. || u + v > 1. {
            continue;
        }
        let t = ac.dot(q) / det;
        if !(0.0..=1.0).contains(&t) || nearest.as_ref().is_some_and(|(last, _)| t >= *last) {
            continue;
        }
        nearest = Some((
            t,
            VfxGroundHit {
                position: (start + t * direction).as_vec3().to_array(),
                normal: ab.cross(ac).normalize().as_vec3().to_array(),
                fraction: t as f32,
            },
        ));
    }
    nearest.map(|(_, hit)| hit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagonal_particle_segment_hits_the_nearest_placed_face() {
        let ground = Ground::new(vec![
            [[-10., -1., 0.], [0., -1., 20.], [10., -1., 0.]],
            [[-10., 0.5, 0.], [0., 0.5, 20.], [10., 0.5, 0.]],
        ])
        .unwrap();
        let hit = ground.hit_segment([1., 1., 3.], [3., -1., 7.]).unwrap();
        assert_eq!(hit.fraction, 0.25);
        assert_eq!(hit.position, [1.5, 0.5, 4.]);
        assert_eq!(hit.normal, [0., 1., 0.]);
        assert!(ground.hit_segment([1., 1., 3.], [3., 2., 7.]).is_none());
    }

    #[test]
    fn moving_and_mirrored_placements_keep_the_physical_front_face() {
        let ground = SceneGround::default();
        let up: CollisionMesh = Arc::from([[[0., 0., 0.], [0., 0., 4.], [4., 4., 0.]]]);
        let down: CollisionMesh = Arc::from([[[0., 0., 0.], [4., 4., 0.], [0., 0., 4.]]]);
        ground.update([(&up, Mat4::IDENTITY)].into_iter());
        assert_eq!(ground.hit_y([1., 3., 1.], -8.), Some(1.));
        let mirror = Mat4::from_scale(glam::vec3(-1., 1., 1.));
        ground.update([(&up, mirror), (&down, Mat4::IDENTITY)].into_iter());
        assert_eq!(ground.hit_y([1., 3., 1.], -8.), None);
        assert_eq!(ground.hit_y([-1., 3., 1.], -8.), Some(1.));
        ground.update([].into_iter());
        assert_eq!(ground.hit_y([-1., 3., 1.], -8.), None);
    }

    #[test]
    fn nearest_slope_is_selected_only_inside_the_bounded_segment() {
        let ground = Ground::new(vec![
            [[0., 2., 0.], [4., 6., 0.], [0., 2., 4.]],
            [[0., -2., 4.], [4., -2., 0.], [0., -2., 0.]],
            [[0., 50., 0.], [4., 50., 0.], [0., 50., 4.]],
            [[0., 0., 0.], [0., 20., 0.], [0., 0., 4.]],
        ])
        .unwrap();
        assert_eq!(ground.hit_y([1., 6., 1.], -5.), Some(3.));
        assert_eq!(ground.hit_y([1., 0., 1.], -11.), Some(-2.));
        assert_eq!(ground.hit_y([1., 20., 1.], 9.), None);
        assert_eq!(ground.hit_y([4., 6., 4.], -5.), None);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod retail_particles;
